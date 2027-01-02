// Quitting (docs/architecture.md, "Quitting"): a running capture is stopped, kept and offered at
// the next start, and a firmware update that is being written is not cut off without asking.
import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { expect, test, type ElectronApplication } from '@playwright/test';
import { fixture, repo, start } from './helpers';

/** The virtual analyser on a free port, and what it says. */
async function analyser(): Promise<{ at: string; proc: ChildProcess; said: () => string }> {
  await promisify(execFile)('cargo', ['build', '-q', '-p', 'logica-vla'], { cwd: repo, timeout: 600_000 });
  const program = join(repo, 'target', 'debug', process.platform === 'win32' ? 'logica-vla.exe' : 'logica-vla');
  const proc = spawn(program, ['--listen', '127.0.0.1:0', '--seed', '5'], { cwd: repo });
  let out = '';
  proc.stderr?.on('data', (b: Buffer) => (out += String(b)));
  const at = await new Promise<string>((resolve, reject) => {
    proc.stdout?.on('data', (b: Buffer) => {
      out += String(b);
      const m = /Listening on (\S+)\./.exec(out);
      if (m?.[1]) resolve(m[1]);
    });
    proc.on('exit', (code) => reject(new Error(`logica-vla ended (${code}): ${out}`)));
  });
  return { at, proc, said: () => out };
}

const prompts = (app: ElectronApplication) => app.evaluate(() => (globalThis as unknown as { __prompts: { message: string; detail: string }[] }).__prompts);
const answer = (app: ElectronApplication, button: number) => app.evaluate((_, b) => ((globalThis as unknown as { __promptAnswer: number }).__promptAnswer = b), button);

test('quitting during a capture stops it and keeps it for the next start', async () => {
  test.setTimeout(300_000);
  const vla = await analyser();
  try {
    // saving is made slow, as with a long capture
    const { app, page, dataDir } = await start([], { env: { LOGICA_VLA: vla.at, LOGICA_TEST_SLOW_KEEP: '4000' } });
    await page.getByRole('button', { name: /^Capture/ }).click();
    const panel = page.getByRole('complementary', { name: 'Analyser' });
    await panel.getByText('Until I stop it').click();
    await panel.getByRole('button', { name: 'Capture', exact: true }).click();
    await expect(page.getByRole('group', { name: 'Live capture' })).toBeVisible();
    await expect.poll(async () => parseFloat((await page.locator('.live__time').textContent()) ?? '0'), { timeout: 15_000 }).toBeGreaterThan(0.2);

    // cancelled, the capture runs on
    await answer(app, 1);
    await app.evaluate(({ app }) => app.quit());
    await expect.poll(async () => (await prompts(app)).length).toBe(1);
    expect((await prompts(app))[0]?.detail).toContain('(capturing: it is stopped and kept)');
    await expect(page.getByRole('group', { name: 'Live capture' })).toBeVisible();

    await answer(app, 0);
    const began = Date.now();
    // twice: the second changes nothing
    await app.evaluate(({ app }) => {
      setTimeout(() => app.quit(), 0);
      setTimeout(() => app.quit(), 5);
    });
    // saving takes long: a window says so, and quitting once more does not give the capture up
    const saving = await app.waitForEvent('window');
    await expect(saving.getByRole('status')).toHaveText('Saving the capture…');
    await app.evaluate(({ app }) => app.quit());
    await app.waitForEvent('close');
    // past the 3 s the devices get, within what saving gets
    expect(Date.now() - began).toBeGreaterThan(4000);
    expect(Date.now() - began).toBeLessThan(15_000);
    expect(readdirSync(join(dataDir, 'captures', 'kept'))).toHaveLength(1);
    // the analyser was told to stop
    await expect.poll(vla.said).toContain('stopped after');
    expect(readdirSync(dataDir), 'the lock file goes with the engine').not.toContain('logica.lock');

    const next = await start([], { dataDir, env: { LOGICA_VLA: vla.at } });
    await next.page.getByRole('button', { name: /Live- Bench/ }).click();
    await expect(next.page.locator('#wave-description')).toContainText('Live- Bench');
    await next.app.close();
  } finally {
    vla.proc.kill();
  }
});

test('quitting while a file is saved waits for it, and the running capture is kept too', async () => {
  test.setTimeout(300_000);
  const vla = await analyser();
  try {
    // the save takes longer than the 3 s the engine otherwise gets
    const env = { LOGICA_VLA: vla.at, LOGICA_TEST_SLOW_SAVE: '5000' };
    const { app, page, dataDir } = await start([fixture('captures/mystery_C.demo')], { env });
    await expect(page.locator('#wave-description')).toContainText('mystery_C');
    await page.getByRole('button', { name: /^Analyser/ }).click();
    const panel = page.getByRole('complementary', { name: 'Analyser' });
    await panel.getByText('Until I stop it').click();
    await panel.getByRole('button', { name: 'Capture', exact: true }).click();
    await expect(page.getByRole('group', { name: 'Live capture' })).toBeVisible();
    await expect.poll(async () => parseFloat((await page.locator('.live__time').textContent()) ?? '0'), { timeout: 15_000 }).toBeGreaterThan(0.2);

    const target = join(dataDir, 'saved.lacap');
    await app.evaluate(({ dialog }, p) => {
      dialog.showSaveDialog = (() => Promise.resolve({ canceled: false, filePath: p })) as unknown as typeof dialog.showSaveDialog;
    }, target);
    await page.locator('.tabs').getByRole('button', { name: /mystery_C/ }).first().click();
    await page.keyboard.press('ControlOrMeta+Shift+S');
    await page.waitForTimeout(500);

    const began = Date.now();
    await app.evaluate(({ app }) => setTimeout(() => app.quit(), 0));
    const saving = await app.waitForEvent('window');
    await expect(saving.getByRole('status')).toHaveText('Saving the capture…');
    await app.waitForEvent('close');
    expect(Date.now() - began).toBeGreaterThan(3500);
    expect(readdirSync(join(dataDir, 'captures', 'kept'))).toHaveLength(1);
    const next = await start([target], { dataDir });
    await expect(next.page.locator('#wave-description')).toContainText('saved.lacap');
    await next.app.close();
  } finally {
    vla.proc.kill();
  }
});

test('working files go when the app quits, and those of a crash at the next start', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'logica-e2e-'));
  const captures = join(dataDir, 'captures');
  mkdirSync(captures);
  // the header of a .lacap and no save, as a crash leaves one, and a file that could be anything
  const begun = Buffer.concat([Buffer.from('LACAP\0\r\n'), Buffer.from([1, 0, 0, 0, 0, 0, 0, 0]), Buffer.alloc(5000, 7)]);
  writeFileSync(join(captures, 'c4.lacap'), begun);
  writeFileSync(join(captures, 'c5.lacap'), 'notes');
  const { app, page } = await start([fixture('captures/mystery_C.demo')], { dataDir });
  await expect(page.locator('#wave-description')).toContainText('mystery_C');
  // the imported capture works in a file of its own, under a number nobody has
  await expect.poll(() => readdirSync(captures).sort()).toEqual(['c5.lacap', 'c6.lacap']);

  await app.close();

  expect(readdirSync(captures)).toEqual(['c5.lacap']);
  const logs = join(dataDir, 'logs');
  const log = readdirSync(logs).map((f) => readFileSync(join(logs, f), 'utf8')).join('');
  expect(log).toContain('c4.lacap, which an earlier run left without a save in it, was removed.');
  expect(log).toContain('c5.lacap stays in the folder of working captures');
});

test('quitting while firmware is written asks first, and the update runs to its end', async () => {
  const { app, page } = await start([], { env: { LOGICA_TEST_FIRMWARE_DEVICE: '40' } });
  await page.locator('.device', { hasText: 'Pretend analyser' }).getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the Pretend analyser' });
  const path = join(mkdtempSync(join(tmpdir(), 'logica-e2e-fw-')), 'firmware.bin');
  writeFileSync(path, 'LOGICA-TEST-FIRMWARE 1');
  await app.evaluate(({ dialog }, p) => {
    dialog.showOpenDialog = (() => Promise.resolve({ canceled: false, filePaths: [p] })) as unknown as typeof dialog.showOpenDialog;
  }, path);
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await expect(dialog.getByRole('progressbar')).toBeVisible();

  // "Keep writing", the first button, is what the prompt answers here
  await app.evaluate(({ app }) => app.quit());
  await expect.poll(async () => (await prompts(app))[0]?.message).toBe('Firmware is being written.');
  await expect(dialog.getByRole('status')).toContainText('started the firmware.', { timeout: 30_000 });
  // and afterwards quitting asks nothing
  await app.close();
});

test('a kept capture that the app could not list before it ended is listed at the next start', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'logica-e2e-'));
  const kept = join(dataDir, 'captures', 'kept');
  mkdirSync(kept, { recursive: true });
  // as the engine leaves it: the capture, and the note that it is not listed yet
  writeFileSync(join(kept, 'Capture 1.lacap'), '');
  writeFileSync(join(kept, 'Capture 1.lacap.unlisted'), '');
  const { app, page } = await start([], { dataDir });
  await expect(page.getByRole('button', { name: /Capture 1\.lacap|^Capture 1/ })).toBeVisible();
  await app.close();
  expect(readdirSync(kept)).toEqual(['Capture 1.lacap']);
});

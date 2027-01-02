// Staying awake (docs/architecture.md, "Staying awake"): the computer is kept awake while a
// capture is under way and not otherwise. The real blocker is taken; the test only notes which.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type ElectronApplication } from '@playwright/test';
import { analyser, start } from './helpers';

const noteBlockers = (app: ElectronApplication) =>
  app.evaluate(({ powerSaveBlocker }) => {
    const g = globalThis as unknown as { __blockers: number[] };
    g.__blockers = [];
    const real = powerSaveBlocker.start.bind(powerSaveBlocker);
    powerSaveBlocker.start = (type) => {
      const id = real(type);
      g.__blockers.push(id);
      return id;
    };
  });

/** How many of the blockers taken are in force. */
const held = (app: ElectronApplication) =>
  app.evaluate(({ powerSaveBlocker }) => (globalThis as unknown as { __blockers: number[] }).__blockers.filter((id) => powerSaveBlocker.isStarted(id)).length);

test('the computer is kept awake while a capture runs, however it ends', async () => {
  test.setTimeout(400_000);
  const vla = await analyser();
  try {
    const { app, page, dataDir } = await start([], { env: { LOGICA_VLA: vla.at } });
    await noteBlockers(app);
    const said = page.getByRole('contentinfo').getByText('Keeping the computer awake');
    const live = page.getByRole('group', { name: 'Live capture' });
    const capture = async () => {
      const panel = page.getByRole('complementary', { name: 'Analyser' });
      // the start screen has the way in; afterwards the panel stays open
      if (!(await panel.isVisible())) await page.getByRole('button', { name: /^Capture/ }).click();
      // the switch keeps its place from one capture to the next
      if (!(await panel.getByRole('switch', { name: 'Until I stop it' }).isChecked())) await panel.getByText('Until I stop it').click();
      await panel.getByRole('button', { name: 'Capture', exact: true }).click();
      await expect(live).toBeVisible();
    };
    const released = async () => {
      await expect.poll(() => held(app)).toBe(0);
      await expect(said).toHaveCount(0);
    };
    expect(await held(app)).toBe(0);
    await expect(said).toHaveCount(0);

    // stopped by the person
    await capture();
    await expect.poll(() => held(app)).toBe(1);
    await expect(said).toBeVisible();
    await live.getByRole('button', { name: 'Stop capture' }).click();
    await released();

    // the engine's process gone under the capture
    await capture();
    await expect.poll(() => held(app)).toBe(1);
    await app.evaluate(({ app }) => {
      const engine = app.getAppMetrics().find((m) => m.name === 'Logica engine' || m.serviceName === 'Logica engine');
      process.kill(engine!.pid, 'SIGKILL');
    });
    await released();

    // the analyser gone, which fails the capture
    await expect(page.getByRole('contentinfo')).not.toContainText('starting again');
    await capture();
    await expect.poll(() => held(app)).toBe(1);
    vla.proc.kill();
    await released();

    await app.close();
    // one line for each time it was taken and released, and nothing left over
    const log = readFileSync(join(dataDir, 'logs', 'logica.log'), 'utf8');
    expect(log.match(/the computer is kept awake/g)).toHaveLength(3);
    expect(log.match(/the computer may sleep again/g)).toHaveLength(3);
  } finally {
    vla.proc.kill();
  }
});

test('quitting during a capture releases the computer', async () => {
  test.setTimeout(400_000);
  const vla = await analyser();
  try {
    const { app, page, dataDir } = await start([], { env: { LOGICA_VLA: vla.at } });
    await page.getByRole('button', { name: /^Capture/ }).click();
    const panel = page.getByRole('complementary', { name: 'Analyser' });
    await panel.getByText('Until I stop it').click();
    await panel.getByRole('button', { name: 'Capture', exact: true }).click();
    await expect(page.getByRole('contentinfo')).toContainText('Keeping the computer awake');
    // closing the window quits, once the prompt is answered
    const closed = app.waitForEvent('close');
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.close());
    await closed;
    expect(readFileSync(join(dataDir, 'logs', 'logica.log'), 'utf8')).toContain('the computer may sleep again');
  } finally {
    vla.proc.kill();
  }
});

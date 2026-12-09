// The firmware update dialog against the built app and the real engine, with the engine's pretend
// device that waits for firmware (LOGICA_TEST_FIRMWARE_DEVICE). No hardware is involved.
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type ElectronApplication, type Page } from '@playwright/test';
import { Agent, start } from './helpers';

// the value is how many milliseconds a hundredth of the pretend update takes
const env = { LOGICA_TEST_FIRMWARE_DEVICE: '1' };
// slow enough to look at the dialog while it runs, on a slow machine too
const slow = { LOGICA_TEST_FIRMWARE_DEVICE: '60' };

async function axe(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page }).setLegacyMode(true).analyze();
  const problems = r.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join('; ')})`);
  expect(problems, `axe on ${what}`).toEqual([]);
}

async function shot(page: Page, name: string): Promise<void> {
  if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/${name}.png` });
}

/** A file in a folder of its own. */
function file(name: string, content: string): string {
  const path = join(mkdtempSync(join(tmpdir(), 'logica-e2e-fw-')), name);
  writeFileSync(path, content);
  return path;
}

/** The native file dialog cannot be clicked in a test: it answers with `path`. */
async function chooses(app: ElectronApplication, path: string | null): Promise<void> {
  await app.evaluate(({ dialog }, p) => {
    dialog.showOpenDialog = (() => Promise.resolve({ canceled: p === null, filePaths: p === null ? [] : [p] })) as unknown as typeof dialog.showOpenDialog;
  }, path);
}

test('an analyser that waits for firmware is updated from the start screen, with its progress', async () => {
  const { app, page } = await start([], { env: slow });
  const row = page.locator('.device', { hasText: 'Pretend analyser' });
  await expect(row).toContainText('It waits in its bootloader and cannot capture');
  // it is not offered for capturing
  await expect(page.locator('.tile--primary')).toContainText('once one is connected');
  await row.getByRole('button', { name: 'Update firmware…' }).click();

  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the Pretend analyser' });
  await expect(dialog).toContainText('Choose the firmware file for this analyser');
  await axe(page, 'the firmware dialog before a file is chosen');

  // a file that is something else: the reason, and nothing happens
  await chooses(app, file('notes.bin', 'hello'));
  await dialog.getByRole('button', { name: 'Choose the firmware file…' }).click();
  await expect(dialog.getByRole('alert')).toContainText('This is not a firmware file');

  // a dialog that was cancelled changes nothing
  await chooses(app, null);
  await dialog.getByRole('button', { name: 'Choose the firmware file…' }).click();
  await expect(dialog.getByRole('alert')).toContainText('This is not a firmware file');

  // the firmware: what it holds and what would be written, before anything is
  await chooses(app, file('firmware.bin', 'LOGICA-TEST-FIRMWARE 1'));
  await dialog.getByRole('button', { name: 'Choose the firmware file…' }).click();
  await expect(dialog.getByRole('row', { name: /MCU application/ })).toContainText('Will be written');
  await expect(dialog.getByRole('row', { name: /FPGA image/ })).toContainText('Already in the analyser, not written again');
  await expect(dialog).toContainText('firmware.bin holds:');
  await expect(dialog).toContainText('Keep the analyser plugged in');
  await axe(page, 'the firmware dialog with a plan');
  await shot(page, 'firmware-plan');

  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  const bar = dialog.getByRole('progressbar', { name: 'Writing the MCU application' });
  await expect(bar).toBeVisible();
  // while it is written the dialog stays: Escape does not close it
  await page.keyboard.press('Escape');
  await expect(dialog).toBeVisible();
  await expect.poll(async () => Number(await bar.getAttribute('aria-valuenow', { timeout: 500 }).catch(() => '100'))).toBeGreaterThan(20);
  await shot(page, 'firmware-running');

  await expect(dialog.getByRole('status')).toContainText('Logica wrote the MCU application (APP_TEST.bin), started the firmware.');
  await axe(page, 'the firmware dialog at the end');
  await shot(page, 'firmware-done');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(dialog).toBeHidden();
  // it restarts with its firmware, so the one that waited is gone from the list
  await expect(page.locator('.device', { hasText: 'Pretend analyser' })).toHaveCount(0);
  await app.close();
});

test('an update that stops says why and can be run again; the analyser panel offers the update too', async () => {
  const { app, page } = await start([], { env });
  await page.locator('.tile--primary').click();
  const panel = page.locator('.panel', { hasText: 'Pretend analyser' });
  await expect(panel.getByRole('status')).toContainText('Waits for firmware');
  await panel.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the Pretend analyser' });

  await chooses(app, file('firmware.bin', 'LOGICA-TEST-FIRMWARE FAILS'));
  await dialog.getByRole('button', { name: 'Choose the firmware file…' }).click();
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await expect(dialog.getByRole('alert')).toContainText('The update stopped: The bootloader did not answer program (0xC2) in time.');
  await expect(dialog).toContainText('run the update again');
  await expect(dialog.getByRole('button', { name: 'Try again' })).toBeVisible();
  await shot(page, 'firmware-failed');
  await dialog.getByRole('button', { name: 'Close' }).click();
  // it still waits
  await expect(panel.getByRole('button', { name: 'Update firmware…' })).toBeVisible();
  await app.close();
});

test('an agent cannot read or write firmware', async () => {
  const { app, page, dataDir } = await start([], { env });
  await expect(page.locator('.device', { hasText: 'Pretend analyser' })).toBeVisible();
  const agent = await Agent.connect(dataDir, 'Tester');
  const path = file('firmware.bin', 'LOGICA-TEST-FIRMWARE 1');
  for (const command of ['firmware.inspect', 'firmware.update']) {
    await expect(agent.tool('run_command', { command, input: { device: 'synthetic/waiting', path } }), command).rejects.toThrow("is the person's alone");
  }
  // nothing was written: it still waits
  await expect(page.locator('.device', { hasText: 'Pretend analyser' })).toBeVisible();
  await app.close();
});

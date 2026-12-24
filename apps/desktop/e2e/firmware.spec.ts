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

test('an analyser whose FPGA design does not fit its firmware needs an update, and can get one', async () => {
  const { app, page } = await start([], { env: { LOGICA_TEST_DLA: 'no-design Logica 0.2.0' } });
  const row = page.locator('.device', { hasText: 'FNIRSI DLA-32 Plus' });
  await expect(row).toContainText('have to be updated together');
  await row.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog');
  await chooses(app, file('mine.fw', 'LOGICA-TEST-FIRMWARE ours 0.1.0'));
  await dialog.getByRole('button', { name: 'Choose the firmware file…' }).click();
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row.locator('.fwtag')).toHaveText('Firmware: Logica 0.1.0');
  await expect(row).toContainText('8 channels');
  await app.close();
});

test('an analyser that runs Logica\'s firmware carries a badge that says so, and no other does', async () => {
  const { page } = await start([], { env: { LOGICA_TEST_DLA: 'usb2 Logica 0.1.0', LOGICA_TEST_FIRMWARE_DEVICE: '1' } });
  // on the start screen, next to the model
  const row = page.locator('.device', { hasText: 'FNIRSI DLA-32 Plus' });
  const badge = row.locator('.fwtag');
  // the version as the analyser reports it is what shows; a screen reader hears first that it is the firmware's
  await expect(badge).toHaveText('Firmware: Logica 0.1.0');
  await expect(badge.locator('.lg-visually-hidden')).toHaveText('Firmware:');
  await expect(row).toMatchAriaSnapshot(`- listitem: /FNIRSI DLA-32 Plus Firmware\\W+Logica 0\\.1\\.0/`);
  await expect(badge).toHaveAttribute('title', /Logica's own firmware 0\.1\.0, not FNIRSI's/);
  // it says why it cannot capture, and firmware would not help; the one in its bootloader needs it
  await expect(row).toContainText('captures on USB 3 only');
  await expect(row).toContainText('Cannot capture yet');
  await expect(row.getByRole('button', { name: 'Update firmware…' })).toHaveCount(0);
  await expect(page.locator('.device', { hasText: 'Pretend analyser' }).getByRole('button', { name: 'Update firmware…' })).toBeVisible();
  // the analyser that waits in its bootloader, and has no firmware at all, has none
  await expect(page.locator('.device', { hasText: 'Pretend analyser' }).locator('.fwtag')).toHaveCount(0);
  await expect(page.locator('.fwtag')).toHaveCount(1);
  for (const theme of ['dark', 'light'] as const) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    await axe(page, `the start screen with the badge (${theme})`);
    await shot(page, `firmware-badge-start-${theme}`);
  }
  // in the analyser panel's header
  await page.getByRole('button', { name: /^Analyser/ }).click();
  const panel = page.getByRole('complementary', { name: 'Analyser' });
  await panel.locator('.lg-select').first().getByRole('button').click();
  // in the list of analysers it is named too, for a screen reader and where no badge fits
  await expect(page.getByRole('option', { name: 'FNIRSI DLA-32 Plus (Logica firmware)' })).toBeVisible();
  await expect(page.getByRole('option', { name: 'Pretend analyser', exact: true })).toBeVisible();
  await page.getByRole('option', { name: 'FNIRSI DLA-32 Plus (Logica firmware)' }).click();
  await expect(panel.locator('.panel__head .fwtag')).toHaveText('Firmware: Logica 0.1.0');
  // on USB 2 it says what to do, and does not claim that it waits for firmware
  await expect(panel).toContainText("Logica's own firmware captures on USB 3 only");
  await expect(panel).toContainText('Use a USB 3 port and cable');
  await expect(panel.getByRole('status')).toContainText('Cannot capture yet');
  for (const theme of ['dark', 'light'] as const) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    await axe(page, `the analyser panel with the badge (${theme})`);
    await shot(page, `firmware-badge-panel-${theme}`);
  }
});

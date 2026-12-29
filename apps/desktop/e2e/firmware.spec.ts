// The firmware update dialog against the built app and the real engine, with the engine's pretend
// device that waits for firmware (LOGICA_TEST_FIRMWARE_DEVICE). No hardware is involved.
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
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
  await expect(dialog).toContainText('Logica reads it first');
  await axe(page, 'the firmware dialog before a file is chosen');

  // a file that is something else: the reason, and nothing happens
  await chooses(app, file('notes.bin', 'hello'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(dialog.getByRole('alert')).toContainText('This is not a firmware file');

  // a dialog that was cancelled changes nothing
  await chooses(app, null);
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(dialog.getByRole('alert')).toContainText('This is not a firmware file');

  // the firmware: what it holds and what would be written, before anything is
  await chooses(app, file('firmware.bin', 'LOGICA-TEST-FIRMWARE 1'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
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
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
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

test('firmware that never ran on this model is installed only after the person has ticked that they know', async () => {
  const { app, page } = await start([], { env });
  const row = page.locator('.device', { hasText: 'Pretend analyser' });
  await row.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the Pretend analyser' });
  const tick = dialog.getByRole('checkbox', { name: 'I understand that this has never run on this model.' });
  const go = dialog.getByRole('button', { name: 'Update the firmware' });

  // the usual file asks for nothing
  await chooses(app, file('firmware.bin', 'LOGICA-TEST-FIRMWARE 1'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(go).toBeEnabled();
  await expect(tick).toHaveCount(0);

  await chooses(app, file('unproven.bin', 'LOGICA-TEST-FIRMWARE NEVER-RAN'));
  await dialog.getByRole('button', { name: 'Choose another file…' }).click();
  await expect(dialog).toContainText('Experimental: this firmware has never run on a Pretend analyser.');
  await expect(tick).not.toBeChecked();
  await expect(go).toBeDisabled();
  await themes(page, 'the firmware dialog that asks for a tick', 'firmware-never-ran');

  // with the keyboard, and taken back
  await tick.focus();
  await page.keyboard.press('Space');
  await expect(tick).toBeChecked();
  await expect(go).toBeEnabled();
  await page.keyboard.press('Space');
  await expect(go).toBeDisabled();

  // a file that is read again asks again
  await page.keyboard.press('Space');
  await expect(go).toBeEnabled();
  await dialog.getByRole('button', { name: 'Choose another file…' }).click();
  await expect(tick).not.toBeChecked();
  await expect(go).toBeDisabled();

  await tick.focus();
  await page.keyboard.press('Space');
  await go.click();
  await expect(dialog.getByRole('status')).toContainText('started the firmware.');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row).toHaveCount(0);
  await app.close();
});

test('an agent cannot read or write firmware', async () => {
  const { app, page, dataDir } = await start([], { env });
  await expect(page.locator('.device', { hasText: 'Pretend analyser' })).toBeVisible();
  const agent = await Agent.connect(dataDir, 'Tester');
  const path = file('firmware.bin', 'LOGICA-TEST-FIRMWARE 1');
  // nor tick for the person that a file has never run on this model
  const unproven = file('unproven.bin', 'LOGICA-TEST-FIRMWARE NEVER-RAN');
  for (const [command, input] of [
    ['firmware.inspect', { path }],
    ['firmware.update', { path }],
    ['firmware.update', { path: unproven, confirmed: true }],
  ] as const) {
    await expect(agent.tool('run_command', { command, input: { device: 'synthetic/waiting', ...input } }), command).rejects.toThrow("is the person's alone");
  }
  // nothing was written: it still waits
  await expect(page.locator('.device', { hasText: 'Pretend analyser' })).toBeVisible();
  await app.close();
});

/** A folder with a made-up firmware package for the app to carry; `content` is what the pretend DLA reads. */
function carries(version: string, content = `LOGICA-TEST-FIRMWARE ours ${version}`): Record<string, string> {
  return { LOGICA_FIRMWARE_DIR: dirname(file(`logica-dla32-${version}.fw`, content)) };
}
const noPackage = { LOGICA_FIRMWARE_DIR: join(tmpdir(), 'logica-e2e-no-firmware') };

const panelOf = async (page: Page) => {
  await page.getByRole('button', { name: /^Analyser/ }).click();
  return page.getByRole('complementary', { name: 'Analyser' });
};
const themes = async (page: Page, what: string, name: string) => {
  for (const theme of ['dark', 'light'] as const) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    await axe(page, `${what} (${theme})`);
    await shot(page, `${name}-${theme}`);
  }
};

test("the app offers its own firmware over FNIRSI's, says what is missing, and installs it only when told to", async () => {
  const { app, page } = await start([], { env: { ...carries('0.1.0'), LOGICA_TEST_DLA: 'runs 1.3' } });
  const panel = await panelOf(page);
  const firmware = panel.getByRole('group', { name: 'Firmware of this analyser' });
  await expect(firmware).toContainText("Logica 0.1.0, firmware for this analyser that can replace FNIRSI's. It is experimental.");
  await expect(firmware).toContainText('Logica cannot see from here whether it is there');
  await firmware.getByText("What installing Logica's bootloader means").click();
  await expect(firmware).toContainText("erases FNIRSI's bootloader for good");
  await firmware.scrollIntoViewIfNeeded();
  await themes(page, 'the offer in the panel', 'firmware-offer');

  await firmware.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the FNIRSI DLA-32 Plus' });
  await themes(page, 'the dialog with the offer', 'firmware-offer-dialog');
  await dialog.getByRole('button', { name: 'Install Logica 0.1.0…' }).click();
  await expect(dialog).toContainText('Logica 0.1.0, which comes with this app, holds:');
  await expect(dialog).toContainText("This replaces FNIRSI's firmware 1.3 with Logica 0.1.0.");
  for (const words of ['experimental', 'no Buffer mode', 'USB 3 only', 'The way back', 'Keep the analyser plugged in', 'has not been tried on any analyser yet']) {
    await expect(dialog).toContainText(words);
  }
  await expect(dialog, 'it is the app\'s own file').not.toContainText('cannot tell who made');
  await themes(page, "the plan from FNIRSI's to ours", 'firmware-to-ours');
  // in the smallest window the text scrolls and the buttons stay in reach
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setSize(960, 600));
  await expect(dialog.getByRole('button', { name: 'Update the firmware' })).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByRole('heading', { name: /^Update the firmware/ })).toBeInViewport({ ratio: 1 });
  await shot(page, 'firmware-to-ours-small');
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setSize(1440, 900));
  // the window does not know where the package is
  expect(await page.content()).not.toContain('logica-e2e-fw-');

  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await expect(dialog.getByRole('status')).toContainText('Logica wrote the MCU application (Logica 0.1.0), started the firmware.');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(firmware).toContainText('This analyser runs Logica 0.1.0, the version that comes with this app.');
  await expect(firmware.getByRole('button', { name: /again/ })).toHaveCount(0);
  await app.close();
});

test('the owner of a DLA-16 Plus is offered nothing, and can read what the bootloader means', async () => {
  const { app, page } = await start([], { env: { ...carries('0.1.0'), LOGICA_TEST_DLA: 'dla16 runs 1.3' } });
  const firmware = (await panelOf(page)).getByRole('group', { name: 'Firmware of this analyser' });
  await expect(firmware).toContainText('is for the DLA-32 Plus only, and this is a DLA-16 Plus. So it is not offered here.');
  await expect(firmware.getByRole('button', { name: /^Do not offer/ })).toHaveCount(0);
  await firmware.getByText("What installing Logica's bootloader means").click();
  await expect(firmware).toContainText("erases FNIRSI's bootloader for good");
  // a file can still be chosen
  await firmware.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the FNIRSI DLA-16 Plus' });
  await expect(dialog.getByRole('button', { name: 'Choose a file…' })).toBeEnabled();
  await expect(dialog.getByRole('button', { name: /^Install Logica/ })).toHaveCount(0);
  await app.close();
});

test('an offer that was dismissed stays quiet after a restart, and the dialog still has it', async () => {
  const env = { ...carries('0.1.0'), LOGICA_TEST_DLA: 'runs Logica 0.2.0' };
  const first = await start([], { env });
  let firmware = (await panelOf(first.page)).getByRole('group', { name: 'Firmware of this analyser' });
  await expect(firmware).toContainText('This app comes with Logica 0.1.0 for this analyser, which runs Logica 0.2.0.');
  await firmware.getByRole('button', { name: 'Do not offer 0.1.0 again' }).click();
  await expect(firmware).not.toContainText('This app comes with');
  await first.app.close();

  const { app, page } = await start([], { env, dataDir: first.dataDir });
  firmware = (await panelOf(page)).getByRole('group', { name: 'Firmware of this analyser' });
  await expect(firmware.getByRole('button', { name: 'Update firmware…' })).toBeVisible();
  await expect(firmware).not.toContainText('This app comes with');
  await firmware.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Install Logica 0.1.0…' }).click();
  await expect(dialog).toContainText("To go back to FNIRSI's firmware later");
  await expect(dialog, 'ours to ours').not.toContainText('Before you install');
  await themes(page, 'the plan from ours to ours', 'firmware-ours-to-ours');
  await app.close();
});

test('an analyser that needs firmware is offered it at once; a package the driver refuses writes nothing', async () => {
  const { app, page } = await start([], { env: { ...carries('0.1.0', 'made up'), LOGICA_TEST_DLA: 'no-design Logica 0.1.0' } });
  const row = page.locator('.device', { hasText: 'FNIRSI DLA-32 Plus' });
  await expect(row).toContainText('have to be updated together');
  await row.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Install Logica 0.1.0…' }).click();
  await expect(dialog.getByRole('alert')).toContainText('This is not a firmware file');
  await expect(dialog.getByRole('button', { name: 'Update the firmware' })).toHaveCount(0);
  // a file of the person's own goes the same way, and nobody vouches for it
  await chooses(app, file('mine.fw', 'LOGICA-TEST-FIRMWARE ours 0.3.0'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(dialog).toContainText('mine.fw holds:');
  await expect(dialog).toContainText('Logica cannot tell who made a file you choose yourself');
  await dialog.getByRole('button', { name: 'Not now' }).click();
  await expect(row).toContainText('Logica 0.1.0');
  await app.close();
});

test('an analyser that is left in its bootloader is updated from there, not under the id it had', async () => {
  const { app, page } = await start([], { env: { ...carries('0.1.0'), LOGICA_TEST_DLA: 'no-design Logica 0.2.0' } });
  const row = page.locator('.device', { hasText: 'FNIRSI DLA-32 Plus' });
  await row.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog');
  await chooses(app, file('stops.fw', 'LOGICA-TEST-FIRMWARE FAILS'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await expect(dialog.getByRole('alert')).toContainText('The update stopped');
  await expect(dialog).toContainText('It is not listed as it was before');
  await expect(dialog.getByRole('button', { name: 'Try again' })).toBeDisabled();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row).toContainText('It waits in its bootloader');
  await row.getByRole('button', { name: 'Update firmware…' }).click();
  await dialog.getByRole('button', { name: 'Install Logica 0.1.0…' }).click();
  // what it had before is not known here, so everything is said
  await expect(dialog).toContainText("Before you install Logica's firmware");
  await expect(dialog).toContainText('The threshold can be chosen on a DLA-32 Plus only, from -5.1 V to +5.1 V.');
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row.locator('.fwtag')).toHaveText('Firmware: Logica 0.1.0');
  await app.close();
});

test('a build without a package offers nothing and says so', async () => {
  const { app, page } = await start([], { env: { ...noPackage, LOGICA_TEST_DLA: 'waits' } });
  const panel = await panelOf(page);
  await expect(panel.getByRole('status')).toContainText('Waits for firmware');
  await expect(panel).toContainText('This build of Logica comes without firmware of its own');
  await themes(page, 'the panel without a package', 'firmware-no-package');
  await panel.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('This build of Logica comes without firmware of its own');
  await expect(dialog.getByRole('button', { name: /^Install/ })).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'Choose a file…' })).toBeVisible();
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

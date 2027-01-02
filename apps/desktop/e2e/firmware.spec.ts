// The firmware update dialog against the built app and the real engine, with the engine's pretend
// device that waits for firmware (LOGICA_TEST_FIRMWARE_DEVICE). No hardware is involved.
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type ElectronApplication, type Page } from '@playwright/test';
import { github } from './github';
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
  await expect(dialog).toContainText('This firmware has never run on a Pretend analyser.');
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

/** A made-up GitHub with these firmware releases, closed when the test ends. */
let hub: Awaited<ReturnType<typeof github>> | null = null;
test.afterEach(() => {
  hub?.close();
  hub = null;
});
async function published(...versions: string[]): Promise<Record<string, string>> {
  hub = await github();
  for (const version of versions) hub.publish(version);
  return hub.env;
}
/** A made-up firmware of ours for the dialog's file chooser; the pretend DLA reads it. */
const ours = (version: string) => file(`logica-dla32-${version}.fw`, `LOGICA-TEST-FIRMWARE ours ${version}`);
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

test('a newer firmware release is told for an older one of ours, and can be read and dismissed', async () => {
  const releases = await published('0.1.0', '0.1.1');
  const first = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'runs Logica 0.1.0' } });
  const notice = first.page.getByRole('status', { name: 'New firmware' });
  await expect(notice).toContainText('Firmware 0.1.1 is available for this DLA-32 Plus. It has 0.1.0.');
  await themes(first.page, 'the notice', 'firmware-notice');
  await notice.getByRole('button', { name: 'What is new' }).click();
  const news = first.page.getByRole('dialog', { name: 'DLA firmware 0.1.1' });
  await expect(news).toContainText('What is new in 0.1.1.');
  await expect(news.getByRole('link', { name: 'Open the release page' })).toHaveAttribute('href', /dla-firmware-v0\.1\.1$/);
  await themes(first.page, 'what is new', 'firmware-news');
  await news.getByRole('button', { name: 'Close' }).click();
  // asked once, as `Logica`, with nothing about the computer or the analyser
  expect(hub!.asked.map((r) => r.path)).toEqual(['releases', 'dla-firmware-v0.1.1/logica-dla-0.1.1.json', 'dla-firmware-v0.1.1/logica-dla-0.1.1.json.sig']);
  for (const { headers } of hub!.asked) {
    expect(headers['user-agent']).toBe('Logica');
    expect(headers['accept-language']).toBe('*');
    expect(headers.cookie).toBeUndefined();
  }
  await notice.getByRole('button', { name: 'Not this version' }).click();
  await expect(notice).toHaveCount(0);
  await first.app.close();

  const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'runs Logica 0.1.0' }, dataDir: first.dataDir });
  const firmware = (await panelOf(page)).getByRole('group', { name: 'Firmware of this analyser' });
  await expect(firmware.getByRole('button', { name: 'Update firmware…' })).toBeVisible();
  await expect(firmware.getByRole('button', { name: 'Not this version' })).toHaveCount(0);
  await expect(page.getByRole('status', { name: 'New firmware' })).toHaveCount(0);
  // the same day it is not asked again
  expect(hub!.asked).toHaveLength(3);
  await app.close();
});

test('what is new reads as headings and a list, and scrolls by keyboard', async () => {
  const releases = await published();
  const news = readFileSync(join(__dirname, '../test/fixtures/dla-firmware-0.1.0-news.md'), 'utf8');
  hub!.publish('0.1.0', (d) => ({ ...d, news: `${news}\n\n### Fixed\n\n- <img src=x onerror=alert(1)> stays **text**, as \`this\` does.` }));
  const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'runs Logica 0.0.9' } });
  await page.getByRole('status', { name: 'New firmware' }).getByRole('button', { name: 'What is new' }).click();
  const dialog = page.getByRole('dialog', { name: 'DLA firmware 0.1.0' });
  await expect(dialog.getByRole('heading', { level: 2, name: 'DLA firmware 0.1.0' })).toBeVisible();
  await expect(dialog.getByRole('heading', { level: 3 })).toHaveText(['Added', 'Fixed']);
  await expect(dialog.getByRole('listitem').first()).toContainText('A capture is sent to the computer while it runs');
  await expect(dialog.getByRole('listitem').last()).toHaveText('<img src=x onerror=alert(1)> stays text, as this does.');
  await expect(dialog.locator('img')).toHaveCount(0);
  await expect(dialog).not.toContainText('###');
  await themes(page, "0.1.0's notes", 'release-notes');
  const body = dialog.locator('.lg-dialog__body');
  await body.focus();
  await page.keyboard.press('End');
  await expect(dialog.getByRole('listitem').last()).toBeInViewport({ ratio: 1 });
  await shot(page, 'release-notes-end');
  await app.close();
});

test('both models are told; the same or a newer firmware and FNIRSI\'s are not', async () => {
  const releases = await published('0.1.0');
  for (const [dla, told] of [['dla16 runs Logica 0.0.9', true], ['runs Logica 0.1.0', false], ['runs Logica 0.2.0', false], ['runs 1.3', false]] as const) {
    const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: dla } });
    const firmware = (await panelOf(page)).getByRole('group', { name: 'Firmware of this analyser' });
    const said = {
      'dla16 runs Logica 0.0.9': 'Firmware 0.1.0 is available for this DLA-16 Plus. It has 0.0.9.',
      'runs Logica 0.1.0': 'This analyser runs firmware 0.1.0, the newest release.',
      'runs Logica 0.2.0': 'This analyser has firmware 0.2.0, newer than the newest release, 0.1.0.',
      'runs 1.3': "Logica's firmware 0.1.0 can replace FNIRSI's on this analyser.",
    }[dla];
    await expect(firmware).toContainText(said);
    await expect(page.getByRole('status', { name: 'New firmware' })).toHaveCount(told ? 1 : 0);
    await app.close();
  }
});

test('switched off, GitHub is not asked; "Check now" says what came of it', async () => {
  const releases = await published('0.1.1');
  const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'runs Logica 0.1.0' } });
  await expect(page.getByRole('status', { name: 'New firmware' })).toBeVisible();
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.webContents.send('logica:menu', 'settings'));
  const settings = page.getByRole('dialog', { name: 'Settings' });
  await expect(settings).toContainText('The newest DLA firmware is 0.1.1.');
  await themes(page, 'the settings', 'firmware-settings');
  await settings.getByText('Check for updates').click();
  await expect(settings.getByRole('button', { name: 'Check now' })).toBeDisabled();
  await expect(page.getByRole('status', { name: 'New firmware' })).toHaveCount(0);
  expect(hub!.asked).toHaveLength(3);
  await settings.getByText('Check for updates').click();
  hub!.publish('0.1.2', (d) => ({ ...d, tag: 'dla-firmware-v9.9.9' }));
  await settings.getByRole('button', { name: 'Check now' }).click();
  await expect(settings).toContainText('not for the release dla-firmware-v0.1.2');
  await app.close();
});

test('a file of the person\'s own installs over FNIRSI\'s and says what is missing', async () => {
  const { app, page } = await start([], { env: { LOGICA_TEST_DLA: 'runs 1.3' } });
  const firmware = (await panelOf(page)).getByRole('group', { name: 'Firmware of this analyser' });
  await expect(firmware).toContainText('Logica knows of no firmware release to offer.');
  await expect(firmware).toContainText('Logica cannot see from here whether it is there');
  await firmware.getByText("What installing Logica's bootloader means").click();
  await expect(firmware).toContainText("erases FNIRSI's bootloader for good");
  await firmware.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the FNIRSI DLA-32 Plus' });
  await chooses(app, ours('0.1.0'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(dialog).toContainText('logica-dla32-0.1.0.fw holds:');
  await expect(dialog).toContainText("This replaces FNIRSI's firmware 1.3 with Logica's firmware 0.1.0.");
  for (const words of ['one DLA-32 Plus only', 'no Buffer mode', 'USB 3 only', 'The way back', 'Keep the analyser plugged in', 'the longest part of the update', 'cannot tell who made']) {
    await expect(dialog).toContainText(words);
  }
  await themes(page, "the plan from FNIRSI's to ours", 'firmware-to-ours');
  // in the smallest window the text scrolls and the buttons stay in reach
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setSize(960, 600));
  await expect(dialog.getByRole('button', { name: 'Update the firmware' })).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByRole('heading', { name: /^Update the firmware/ })).toBeInViewport({ ratio: 1 });
  await shot(page, 'firmware-to-ours-small');
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setSize(1440, 900));
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await expect(dialog.getByRole('status')).toContainText('Logica wrote the MCU application (Logica 0.1.0), started the firmware.');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await app.close();
});

test('an analyser that needs firmware is told at once; a file the driver refuses writes nothing', async () => {
  const releases = await published('0.1.0');
  const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'no-design Logica 0.1.0' } });
  const notice = page.getByRole('status', { name: 'New firmware' });
  await expect(notice).toContainText('This analyser cannot capture without firmware.');
  await expect(notice.getByRole('button', { name: 'Not this version' })).toHaveCount(0);
  const row = page.locator('.device', { hasText: 'FNIRSI DLA-32 Plus' });
  await expect(row).toContainText('have to be updated together');
  await row.getByRole('button', { name: 'Update firmware…' }).click();
  const dialog = page.getByRole('dialog');
  await chooses(app, file('bad.fw', 'made up'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(dialog.getByRole('alert')).toContainText('This is not a firmware file');
  await expect(dialog.getByRole('button', { name: 'Update the firmware' })).toHaveCount(0);
  // a file of the person's own goes the same way, and nobody vouches for it
  await chooses(app, ours('0.3.0'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  await expect(dialog).toContainText('logica-dla32-0.3.0.fw holds:');
  await expect(dialog).toContainText('Logica cannot tell who made a file you choose yourself');
  await dialog.getByRole('button', { name: 'Not now' }).click();
  await app.close();
});

test('an analyser that is left in its bootloader is updated from there, not under the id it had', async () => {
  const { app, page } = await start([], { env: { LOGICA_TEST_DLA: 'no-design Logica 0.2.0' } });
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
  await chooses(app, ours('0.1.0'));
  await dialog.getByRole('button', { name: 'Choose a file…' }).click();
  // what it had before is not known here, so everything is said
  await expect(dialog).toContainText("Before you install Logica's firmware");
  await expect(dialog).toContainText('The threshold can be chosen, from -5.1 V to +5.1 V.');
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(row.locator('.fwtag')).toHaveText('Firmware: Logica 0.1.0');
  await app.close();
});

test('without a release the panel and the dialog say so', async () => {
  const { app, page } = await start([], { env: { LOGICA_TEST_DLA: 'waits' } });
  const panel = await panelOf(page);
  await expect(panel.getByRole('status')).toContainText('Waits for firmware');
  await expect(panel).toContainText('Logica knows of no firmware release to offer.');
  await themes(page, 'the panel without a release', 'firmware-no-release');
  await panel.getByRole('button', { name: 'Update firmware…' }).click();
  await expect(page.getByRole('dialog').getByRole('button', { name: 'Choose a file…' })).toBeVisible();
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

test('"Download…" fetches the signed package and installs it only when told to', async () => {
  const releases = await published('0.1.1');
  const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'runs Logica 0.1.0' } });
  const notice = page.getByRole('status', { name: 'New firmware' });
  await expect(notice).toBeVisible();
  // nothing of the package is asked for before the person asks
  expect(hub!.asked.map((r) => r.path)).not.toContain('dla-firmware-v0.1.1/logica-dla32-0.1.1.fw');
  await notice.getByRole('button', { name: 'Download…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Update the firmware of the FNIRSI DLA-32 Plus' });
  await expect(dialog).toContainText('logica-dla32-0.1.1.fw, downloaded from GitHub and signed by the maintainer, holds:');
  await expect(dialog, 'the file is signed').not.toContainText('cannot tell who made');
  await expect(dialog).toContainText("The update installs Logica's firmware 0.1.1.");
  await themes(page, 'the plan of a downloaded release', 'firmware-downloaded');
  // the window does not know where the file is
  expect(await page.content()).not.toContain('logica-e2e-');
  // nothing was written yet
  await dialog.getByRole('button', { name: 'Not now' }).click();
  await expect(page.locator('.device', { hasText: 'FNIRSI DLA-32 Plus' }).locator('.fwtag')).toHaveText('Firmware: Logica 0.1.0');
  await (await panelOf(page)).getByRole('button', { name: 'Update firmware…' }).click();
  await themes(page, 'the dialog with a release', 'firmware-download-offer');
  await dialog.getByRole('button', { name: 'Download firmware 0.1.1' }).click();
  await dialog.getByRole('button', { name: 'Update the firmware' }).click();
  await expect(dialog.getByRole('status')).toContainText('Logica wrote');
  await app.close();
});

test('a download that does not fit is refused with the reason, and nothing is offered to write', async () => {
  const releases = await published('0.1.1');
  const { app, page } = await start([], { env: { ...releases, LOGICA_TEST_DLA: 'runs Logica 0.1.0' } });
  const notice = page.getByRole('status', { name: 'New firmware' });
  await expect(notice).toBeVisible();
  const files = hub!.files('0.1.1');
  const bytes = files.get('logica-dla32-0.1.1.fw')!;
  files.set('logica-dla32-0.1.1.fw', Buffer.alloc(bytes.length));
  await notice.getByRole('button', { name: 'Download…' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('alert')).toContainText('its SHA-256 differs');
  await expect(dialog.getByRole('button', { name: 'Update the firmware' })).toHaveCount(0);
  files.set('logica-dla32-0.1.1.fw', bytes.subarray(0, 4));
  await dialog.getByRole('button', { name: 'Download firmware 0.1.1' }).click();
  await expect(dialog.getByRole('alert')).toContainText('not complete');
  await expect(dialog.getByRole('button', { name: 'Choose a file…' })).toBeEnabled();
  await app.close();
});

test('where Logica does not update itself, a newer one is told with the way to the download page', async () => {
  test.skip(process.platform === 'win32', 'Windows updates itself');
  const releases = await published();
  hub!.publishLogica('99.0.0');
  const { app, page } = await start([], { env: releases });
  const notice = page.getByRole('status', { name: 'New Logica' });
  await expect(notice).toContainText('Logica 99.0.0 is available. This is ');
  await expect(notice.getByRole('link', { name: 'Open the download page' })).toHaveAttribute('href', 'https://github.com/x/v99.0.0');
  await themes(page, 'the notice of a newer Logica', 'logica-notice');
  await notice.getByRole('button', { name: 'Not this version' }).click();
  await expect(notice).toHaveCount(0);
  await app.close();
});

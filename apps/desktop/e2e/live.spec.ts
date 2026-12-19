// Live capture from the virtual analyser (`logica-vla`, a separate program on a loopback port),
// through the analyser panel: the settings are checked while choosing, the capture appears as a
// tab at once, the view follows the newest data, and stopping ends it with what arrived.
import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { join } from 'node:path';
import { promisify } from 'node:util';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { repo, start } from './helpers';

async function shot(page: Page, name: string): Promise<void> {
  if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/${name}.png` });
}

async function axe(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page }).setLegacyMode(true).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join('; ')})`), `axe on ${what}`).toEqual([]);
}

// built once, then started directly: `cargo run` on Windows runs the program as its own child,
// which killing cargo leaves running (still listening), so a test could not make it go away
let built: Promise<string> | null = null;
function program(): Promise<string> {
  built ??= promisify(execFile)('cargo', ['build', '-q', '-p', 'logica-vla'], { cwd: repo, timeout: 600_000 }).then(() =>
    join(repo, 'target', 'debug', process.platform === 'win32' ? 'logica-vla.exe' : 'logica-vla'),
  );
  return built;
}

/** Starts the virtual analyser on a free port (built by cargo first); resolves with its address. */
async function analyser(extra: string[] = []): Promise<{ at: string; proc: ChildProcess }> {
  const proc = spawn(await program(), ['--listen', '127.0.0.1:0', '--seed', '5', ...extra], { cwd: repo });
  return new Promise((resolve, reject) => {
    let out = '';
    const timer = setTimeout(() => reject(new Error(`logica-vla did not start within 3 minutes: ${out}`)), 180_000);
    proc.stdout?.on('data', (b: Buffer) => {
      out += String(b);
      const m = /Listening on (\S+)\./.exec(out);
      if (m?.[1]) {
        clearTimeout(timer);
        resolve({ at: m[1], proc });
      }
    });
    proc.stderr?.on('data', (b: Buffer) => (out += String(b)));
    proc.on('exit', (code) => reject(new Error(`logica-vla ended (${code}): ${out}`)));
  });
}

const captured = async (page: Page): Promise<string> => (await page.locator('.live__time').textContent()) ?? '';

test('the analyser panel checks the settings, captures live, follows the newest data and stops', async () => {
  test.setTimeout(300_000);
  const vla = await analyser();
  try {
    const { app, page } = await start([], { env: { LOGICA_VLA: vla.at } });
    // the start screen finds the analyser by itself and offers to capture from it
    await expect(page.getByText('Virtual analyser: Bench').first()).toBeVisible({ timeout: 15_000 });
    await page.getByRole('button', { name: /^Capture/ }).click();
    const panel = page.getByRole('complementary', { name: 'Analyser' });
    await expect(panel.getByRole('heading', { name: 'Virtual analyser: Bench' })).toBeVisible();
    await expect(panel.getByRole('status')).toHaveText('Found');
    await expect(panel).toContainText('22 of 22');
    // this analyser has no threshold, trigger or outputs: the panel shows only what it has
    await expect(panel.getByRole('heading', { name: 'Trigger' })).toHaveCount(0);
    await expect(panel.getByRole('heading', { name: 'Outputs' })).toHaveCount(0);

    // what the analyser says about itself, and what it can do when asked
    const about = panel.getByRole('region', { name: 'About this analyser' });
    const facts = about.locator('dl[aria-label="This analyser"]');
    await expect(facts).toContainText('Virtual analyser: Bench');
    await expect(facts.locator('.facts__group', { hasText: 'Firmware' }).locator('dd')).toHaveText(/\S/);
    await expect(facts).toContainText('Virtual analyser (network)');
    await about.locator('summary').click();
    const can = about.locator('dl[aria-label="What it can do"]');
    await expect(can.locator('.facts__group', { hasText: 'Channels' }).locator('dd')).toHaveText('22');
    await expect(can.locator('.facts__group', { hasText: 'Trigger' }).locator('dd')).toHaveText('None');
    await expect(can.locator('.facts__group', { hasText: 'Outputs' }).locator('dd')).toHaveText('None');
    await shot(page, 'analyser-about');
    // the window offers nothing below 50 MS/s: the virtual analyser's 1, 4, 10 and 25 MS/s are not in the list
    await expect(can.locator('.facts__group', { hasText: 'Sample rate' }).locator('dd')).toHaveText('100 MS/s to 1 GS/s');
    await panel.locator('.lg-select').filter({ hasText: 'Sample rate' }).getByRole('button').click();
    const offered = await page.getByRole('option').allTextContents();
    expect(offered.map((o) => o.replace(/ \(fewer channels\)$/, ''))).toEqual(['100 MS/s', '250 MS/s', '500 MS/s', '1 GS/s']);
    await shot(page, 'analyser-rates');
    await page.keyboard.press('Escape');

    // a setting that cannot work is said at once, and the capture cannot start
    const go = panel.getByRole('button', { name: 'Capture', exact: true });
    await panel.getByRole('button', { name: 'CH0 TX' }).click();
    await expect(panel).toContainText('21 of 22');
    const pressed = panel.locator('.chips button[aria-pressed="true"]');
    while ((await pressed.count()) > 0) await pressed.first().click();
    await expect(panel.getByRole('list', { name: 'What stands in the way' })).toContainText('Choose at least one channel.');
    await expect(go).toBeDisabled();
    await panel.getByRole('button', { name: 'First 8' }).click();
    await expect(panel).toContainText('8 of 22');
    await expect(go).toBeEnabled();
    for (const theme of ['dark', 'light'] as const) {
      await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
      await axe(page, `the analyser panel (${theme})`);
      await shot(page, `analyser-${theme}`);
    }

    // until stopped, so the test decides when it ends
    await panel.getByText('Until I stop it').click();
    await expect(panel.getByRole('switch', { name: 'Until I stop it' })).toBeChecked();
    await go.click();
    const bar = page.getByRole('group', { name: 'Live capture' });
    await expect(bar).toBeVisible();
    await expect(bar).toContainText('Following the newest data.');
    await expect(page.locator('.tabs').getByRole('button', { name: /^Live: Bench/ })).toBeVisible();
    await expect(page.locator('.wave__tag')).toHaveCount(8);
    await expect(panel.getByRole('status')).toHaveText('Capturing');
    const first = await captured(page);
    await expect.poll(() => captured(page), { timeout: 10_000 }).not.toBe(first);
    // the minimap is there from the start of a capture and grows with it
    const map = page.getByRole('slider', { name: 'Position in the capture' });
    await expect(map).toHaveAttribute('aria-valuetext', / of /);
    expect((await map.locator('canvas').boundingBox())!.width).toBeGreaterThan(400);
    await shot(page, 'live-following');

    // looking back stops following; "Follow" goes back to the newest data. The view is half a
    // second wide, so there is something to look back at once more than that has arrived
    await expect.poll(async () => parseFloat(await captured(page)), { timeout: 15_000 }).toBeGreaterThan(1.5);
    await page.locator('.wave__canvas').focus();
    await page.keyboard.press('Home');
    await expect(bar).toContainText('You are looking back');
    await bar.getByRole('button', { name: 'Follow' }).click();
    await expect(bar).toContainText('Following the newest data.');
    // a click at the start of the minimap looks back as well, and End in it follows again
    const strip = (await map.boundingBox())!;
    await page.mouse.click(strip.x + 20, strip.y + 14);
    await expect(bar).toContainText('You are looking back');
    await expect.poll(async () => Number(await map.getAttribute('aria-valuenow'))).toBeLessThan(50);
    await map.press('End');
    await expect(bar).toContainText('Following the newest data.');
    await axe(page, 'a live capture');

    // stopping ends the capture with what arrived: the live bar goes, the data stays
    await bar.getByRole('button', { name: 'Stop capture' }).click();
    await expect(bar).toHaveCount(0);
    await expect(panel.getByRole('status')).toHaveText('Ready');
    await expect(page.locator('#wave-description')).toContainText('Live: Bench');
    await expect(page.getByText('Not saved')).toBeVisible();

    // the settings are remembered for this kind of analyser
    await page.getByRole('button', { name: /^Analyser/ }).click();
    await page.getByRole('button', { name: /^Analyser/ }).click();
    await expect(panel).toContainText('8 of 22');
    await shot(page, 'live-stopped');

    // a second capture gets a tab of its own, as the setting "A new capture" is at first
    const tabs = page.locator('.tab');
    await expect(tabs).toHaveCount(2);
    await go.click();
    await expect(bar).toBeVisible();
    await expect(tabs).toHaveCount(3);
    await bar.getByRole('button', { name: 'Stop capture' }).click();
    await expect(bar).toHaveCount(0);
    // set to replace, the next capture takes the place of the one in front, which was not saved
    await page.keyboard.press('Control+,');
    const settings = page.getByRole('dialog', { name: 'Settings' });
    await settings.getByRole('radio', { name: 'Replaces the one in front' }).click({ force: true });
    await expect(settings).toContainText('without asking');
    await settings.getByRole('button', { name: 'Close' }).click();
    await go.click();
    await expect(bar).toBeVisible();
    await expect(tabs).toHaveCount(3);
    await expect(page.locator('.tab[data-active]')).toContainText('Live: Bench');
    await bar.getByRole('button', { name: 'Stop capture' }).click();
    await expect(bar).toHaveCount(0);
    // the start screen in front: nothing is replaced
    await page.getByRole('button', { name: 'Start', exact: true }).click();
    await go.click();
    await expect(bar).toBeVisible();
    await expect(tabs).toHaveCount(4);
    await bar.getByRole('button', { name: 'Stop capture' }).click();
    await app.close();
  } finally {
    vla.proc.kill();
  }
});

test('two analysers capture into one capture, lined up by a signal they share', async () => {
  test.setTimeout(300_000);
  const first = await analyser();
  const second = await analyser(['--name', 'Second']);
  try {
    const { app, page } = await start([], { env: { LOGICA_VLA: `${first.at},${second.at}` } });
    await expect(page.getByText('Virtual analyser: Second').first()).toBeVisible({ timeout: 15_000 });
    await page.getByRole('button', { name: /^Analyser/ }).click();
    const panel = page.getByRole('complementary', { name: 'Analyser' });
    const choose = async (label: string | RegExp, option: string | RegExp) => {
      await panel.locator('.lg-select').filter({ hasText: label }).getByRole('button').click();
      await page.getByRole('option', { name: option }).click();
    };
    await panel.locator('.lg-select').first().getByRole('button').click();
    await page.getByRole('option', { name: 'Virtual analyser: Bench' }).click();
    await expect(panel).toContainText('22 of 22');

    // the other analyser comes along; lined up by the signal both see, found by its name
    await expect(panel.getByRole('heading', { name: 'Other analysers' })).toBeVisible();
    await expect(panel.getByText('Line up by a shared signal')).toHaveCount(0);
    await panel.getByText('Also capture from Virtual analyser: Second').click();
    await panel.getByText('Line up by a shared signal').click();
    const onBench = panel.locator('.lg-select').filter({ hasText: 'Shared signal on Virtual analyser: Bench' });
    await expect(onBench).toContainText('CH10 SYNC');
    await expect(panel.locator('.lg-select').filter({ hasText: 'Shared signal on Virtual analyser: Second' })).toContainText('CH10 SYNC');

    // a capture too short to be lined up is said before the start, with the reason
    const go = panel.getByRole('button', { name: 'Capture', exact: true });
    const wrong = panel.getByRole('list', { name: 'What stands in the way' });
    await expect(wrong).toContainText('Lining up by a shared signal needs a capture of at least 250 ms');
    await expect(go).toBeDisabled();
    const duration = panel.getByLabel('Duration', { exact: true });
    await duration.fill('300');
    await duration.press('Enter');
    await expect(wrong).toHaveCount(0);

    // a shared signal on a channel that is not captured is said as well
    await panel.locator('.chips').getByRole('button', { name: 'CH10 SYNC' }).click();
    await expect(panel.getByRole('list', { name: 'What stands in the way' })).toContainText('this analyser does not capture channel 10, where the shared signal is');
    await expect(go).toBeDisabled();
    await panel.locator('.chips').getByRole('button', { name: 'CH10 SYNC' }).click();
    await expect(go).toBeEnabled();
    // another channel can be chosen for it, and the first one again
    await choose('Shared signal on Virtual analyser: Bench', 'CH0 TX');
    await expect(onBench).toContainText('CH0 TX');
    await choose('Shared signal on Virtual analyser: Bench', 'CH10 SYNC');
    for (const theme of ['dark', 'light'] as const) {
      await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
      await axe(page, `two analysers (${theme})`);
      await shot(page, `together-${theme}`);
    }

    // one capture with the channels of both, the second analyser's named by it
    await go.click();
    await expect(page.locator('.wave__tag')).toHaveCount(44, { timeout: 30_000 });
    await expect(page.locator('.wave__tag').filter({ hasText: 'Second' })).toHaveCount(22);
    await expect(panel.getByRole('status')).toHaveText('Ready', { timeout: 30_000 });
    await shot(page, 'together-captured');
    await app.close();
  } finally {
    first.proc.kill();
    second.proc.kill();
  }
});

test('a capture until stopped can keep only its newest part, and the guard warns before memory runs out', async () => {
  test.setTimeout(300_000);
  const vla = await analyser();
  try {
    // a guard that warns at once and never ends the capture
    const { app, page } = await start([], { env: { LOGICA_VLA: vla.at, LOGICA_GUARD: 'memory-warn=1,memory-end=1000000000000000000' } });
    await expect(page.getByText('Virtual analyser: Bench').first()).toBeVisible({ timeout: 15_000 });
    await page.getByRole('button', { name: /^Capture/ }).click();
    const panel = page.getByRole('complementary', { name: 'Analyser' });
    // keeping the newest part is offered only for a capture until stopped
    await expect(panel.getByRole('switch', { name: 'Keep only the newest part' })).toHaveCount(0);
    await panel.getByText('Until I stop it').click();
    await panel.getByText('Keep only the newest part').click();
    await expect(panel.getByRole('switch', { name: 'Keep only the newest part' })).toBeChecked();
    const keep = panel.getByLabel('Seconds to keep', { exact: true });
    await keep.fill('1');
    await keep.press('Enter');
    await expect(panel).toContainText('only the newest 1 s');
    await axe(page, 'the analyser panel with a ring capture');
    await shot(page, 'analyser-ring');

    await panel.getByRole('button', { name: 'Capture', exact: true }).click();
    const bar = page.getByRole('group', { name: 'Live capture' });
    await expect(bar).toBeVisible();
    // the guard's warning is said with its reason and what to do
    await expect(page.locator('.notices')).toContainText('Capture data takes', { timeout: 30_000 });
    await shot(page, 'capture-limit-warning');
    // once more than a second and a chunk arrived, the oldest part is dropped while it runs
    const first = (): Promise<number> =>
      page.evaluate(async () => {
        const s = (await (window as unknown as { logica: { call: (c: string, i: unknown) => Promise<{ captures: { firstSample?: number }[] }> } }).logica.call('session.get', {}));
        return s.captures[0]?.firstSample ?? 0;
      });
    await expect.poll(first, { timeout: 60_000 }).toBeGreaterThan(0);
    await bar.getByRole('button', { name: 'Stop capture' }).click();
    await expect(bar).toHaveCount(0);
    await app.close();
  } finally {
    vla.proc.kill();
  }
});

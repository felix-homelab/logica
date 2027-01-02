// A held input's channel button (#449). No analyser without hardware holds an input, so a stand-in
// engine behind a port of its own repeats what the real one said of the virtual analyser, with as
// many channels as a test needs and some of them held.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type ElectronApplication, type Page } from '@playwright/test';
import { analyser, fixture, start } from './helpers';

async function standIn(app: ElectronApplication, page: Page, channels: number, held: number[]): Promise<void> {
  const said = await page.evaluate(async () => {
    const { call } = (window as unknown as { logica: { call(c: string, i: unknown): Promise<unknown> } }).logica;
    return { session: await call('session.get', {}), devices: await call('device.list', {}) };
  });
  await app.evaluate(
    ({ BrowserWindow, MessageChannelMain }, { said, channels, held }) => {
      const devices = structuredClone(said.devices) as { devices: { heldInputs: number[]; connected: boolean; capabilities: { channels: number[]; channelNames: string[] } }[] };
      const device = devices.devices[0]!;
      device.connected = true;
      device.heldInputs = held;
      device.capabilities.channels = Array.from({ length: channels }, (_, i) => i);
      device.capabilities.channelNames = device.capabilities.channels.map((i) => `CH${i}`);
      const { port1, port2 } = new MessageChannelMain();
      port1.on('message', (e) => {
        const { id, command } = e.data as { id: number; command: string };
        const output = command === 'device.list' ? devices : command === 'session.get' ? { ...(said.session as object), ...devices } : {};
        port1.postMessage({ id, response: JSON.stringify({ ok: true, output }) });
      });
      port1.start();
      BrowserWindow.getAllWindows()[0]!.webContents.postMessage('logica:engine-port', { launchedAt: Date.now() }, [port2]);
      port1.postMessage({ event: { event: 'state.changed' } });
    },
    { said, channels, held },
  );
}

/** What of each channel button is wider or higher than the button, and the buttons' sizes. */
const measure = (page: Page) =>
  page.locator('.chips .lg-chip').evaluateAll((chips) =>
    chips.map((chip) => {
      const box = chip.getBoundingClientRect();
      const parts: DOMRect[] = [...chip.querySelectorAll('*')].map((e) => e.getBoundingClientRect());
      const walk = document.createTreeWalker(chip, NodeFilter.SHOW_TEXT);
      for (let text = walk.nextNode(); text; text = walk.nextNode()) {
        const range = document.createRange();
        range.selectNodeContents(text);
        parts.push(...range.getClientRects());
      }
      const outside = parts.some((p) => p.left < box.left - 0.5 || p.right > box.right + 0.5 || p.top < box.top - 0.5 || p.bottom > box.bottom + 0.5);
      return { name: chip.getAttribute('aria-label'), outside, size: `${Math.round(box.width)}x${Math.round(box.height)}` };
    }),
  );

for (const [channels, held] of [
  [16, [0, 8, 13]],
  [32, [0, 8, 13, 18, 31]],
] as const) {
  test(`a held input's mark stays inside its channel button, ${channels} channels`, async () => {
    test.setTimeout(300_000);
    const vla = await analyser();
    try {
      const { app, page } = await start([fixture('captures/3_I2C_bus.demo')], { env: { LOGICA_VLA: vla.at } });
      try {
        await expect(page.locator('.minimap')).toBeVisible();
        await page.getByRole('button', { name: 'Analyser: capture from a device' }).click();
        const panel = page.getByRole('complementary', { name: 'Analyser' });
        await expect(panel.getByRole('heading', { name: 'Virtual analyser: Bench' })).toBeVisible({ timeout: 15_000 });
        await standIn(app, page, channels, [...held]);
        await expect(page.locator('.chips .lg-chip')).toHaveCount(channels);
        await expect(panel.getByRole('region', { name: 'Held HIGH' })).toContainText('CH8');
        await panel.getByRole('button', { name: 'All', exact: true }).click();
        // one held and one free input unselected, beside selected ones of both kinds
        for (const ch of [13, 14]) await panel.getByRole('button', { name: new RegExp(`^${ch} CH${ch}`) }).click();
        await expect(panel.getByRole('button', { name: '13 CH13, held HIGH' })).toHaveAttribute('aria-pressed', 'false');
        await expect(panel.getByRole('button', { name: '8 CH8, held HIGH' })).toHaveAttribute('aria-pressed', 'true');

        // at the side panel's usual width and at its narrowest
        for (const narrow of [false, true]) {
          if (narrow) await page.getByRole('separator', { name: 'Size of the analyser panel' }).press('Home');
          const chips = await measure(page);
          expect(chips.filter((c) => c.outside).map((c) => c.name)).toEqual([]);
          expect(new Set(chips.map((c) => c.size)).size, 'one size for every button').toBeLessThanOrEqual(2);
          for (const theme of ['dark', 'light'] as const) {
            await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
            // the pointer and the focus away, so that no tooltip covers the buttons
            await page.mouse.move(700, 5);
            const r = await new AxeBuilder({ page }).setLegacyMode(true).analyze();
            expect(r.violations.map((v) => `${v.id}: ${v.help}`), `axe, ${theme}`).toEqual([]);
            if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/held-${channels}-${narrow ? 'narrow-' : ''}${theme}.png` });
          }
        }
        await panel.getByRole('button', { name: '8 CH8, held HIGH' }).hover();
        await expect(page.getByRole('tooltip')).toHaveText('CH8 held HIGH');
        if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/held-${channels}-tooltip.png` });
      } finally {
        await app.close();
      }
    } finally {
      vla.proc.kill();
    }
  });
}

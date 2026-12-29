// The threshold's field in the analyser panel. No analyser of the tests has a threshold, so the
// engine here is a stand-in behind a port of its own (as in slow-engine.spec.ts) with one that has.
import { expect, test, type ElectronApplication, type Page } from '@playwright/test';
import type { DeviceEntry } from '@logica/api';
import { fixture, start } from './helpers';

/** An analyser that offers -5.1 V to +5.1 V, as the DLA-32 Plus with Logica's firmware. */
const analyser: DeviceEntry = {
  info: { id: 'test/threshold', driver: 'test', model: 'Test analyser', channels: 2 },
  capabilities: {
    channels: [0, 1],
    channelNames: [],
    ratesHz: [1e6],
    limits: [{ maxChannels: 2, maxRateHz: 1e6 }],
    modes: ['stream'],
    outputs: 0,
    threshold: [-5.1, 5.1, 0.01],
    triggerLevels: 0,
  },
  capturing: false,
  connected: true,
  outputs: [],
};

/** Puts the stand-in in the engine's place; it keeps the configurations it is asked for. */
async function standIn(app: ElectronApplication, page: Page): Promise<void> {
  const session = await page.evaluate(() =>
    (window as unknown as { logica: { call(c: string, i: unknown): Promise<Record<string, unknown>> } }).logica.call('session.get', {}),
  );
  await app.evaluate(
    ({ BrowserWindow, MessageChannelMain }, { session, device }) => {
      const configs: unknown[] = [];
      (globalThis as unknown as { __configs: unknown[] }).__configs = configs;
      const { port1, port2 } = new MessageChannelMain();
      port1.on('message', (e) => {
        const { id, command, input } = e.data as { id: number; command: string; input: { config?: unknown } };
        if (command === 'device.configure') configs.push(input.config);
        const output = command === 'session.get' ? { ...session, devices: [device] } : command === 'device.list' ? { devices: [device] } : {};
        port1.postMessage({ id, response: JSON.stringify({ ok: true, output }) });
      });
      port1.start();
      BrowserWindow.getAllWindows()[0]!.webContents.postMessage('logica:engine-port', { launchedAt: Date.now() }, [port2]);
      port1.postMessage({ event: { event: 'state.changed' } });
    },
    { session, device: analyser },
  );
}

const asked = (app: ElectronApplication): Promise<(number | undefined)[]> =>
  app.evaluate(() => (globalThis as unknown as { __configs: { thresholdVolts?: number }[] }).__configs.map((c) => c.thresholdVolts));

test('the threshold takes negative voltages and both ends of the range, and says what suits which logic', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  try {
    await expect(page.locator('.minimap')).toBeVisible();
    await page.getByRole('button', { name: 'Analyser: capture from a device' }).click();
    await standIn(app, page);
    const field = page.getByLabel('Threshold (V)', { exact: true });
    await expect(field).toHaveValue('1.6');
    await expect(page.getByText('0.9 V for 1.8 V logic, 1.6 V for 3.3 V, 2.5 V for 5 V')).toBeVisible();

    const capture = page.getByRole('button', { name: 'Capture', exact: true });
    const volts = [-2.55, -5.1, 5.1];
    for (const [n, v] of volts.entries()) {
      await field.fill(String(v));
      await field.press('Enter');
      await expect(field).toHaveValue(String(v));
      await capture.click();
      await expect.poll(() => asked(app)).toEqual(volts.slice(0, n + 1));
    }
  } finally {
    await app.close();
  }
});

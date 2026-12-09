// The window against the built app and the real engine (docs/development/testing.md): the start
// screen, a capture with its decoders as groups, cursors, the decoded table, undo, an agent's
// work arriving live, and the accessibility of each view in both themes.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { Agent, findAndAdd, fixture, start } from './helpers';

async function axe(page: Page, what: string): Promise<void> {
  // legacy mode runs inside the page; Electron cannot open the helper page the default needs
  const r = await new AxeBuilder({ page }).setLegacyMode(true).analyze();
  const problems = r.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join('; ')})`);
  expect(problems, `axe on ${what}`).toEqual([]);
}

/** Keeps a picture for checking by eye when LOGICA_SHOTS names a folder. */
async function shot(page: Page, name: string): Promise<void> {
  if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/${name}.png` });
}

const setTheme = (page: Page, theme: 'dark' | 'light') => page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);

test('the start screen offers a file to open and says how an agent connects', async () => {
  const { app, page } = await start();
  await expect(page.getByRole('heading', { name: 'Logica' })).toBeVisible();
  await expect(page.locator('.tiles').getByRole('button', { name: /Open a file/ })).toBeVisible();
  await expect(page.getByText('None found. Plug in an FNIRSI DLA')).toBeVisible();
  await expect(page.getByText('claude mcp add logica -- logica mcp')).toBeVisible();
  await expect(page.getByText('No analyser connected')).toBeVisible();
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the start screen (${theme})`);
    await shot(page, `start-${theme}`);
  }
  await app.close();
});

test('a capture opens in a tab; found protocols become groups with their data, and the table leads to a frame', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.getByRole('button', { name: '3_I2C_bus.demo', exact: false }).first()).toBeVisible();
  const description = page.locator('#wave-description');
  // the file names its channels; the tags show them with their numbers
  await expect(description).toContainText('Channels CH1: SCL, CH2: SDA');
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA']);
  await expect(page.locator('.wave__group')).toHaveCount(0);

  // the panel opens with what a look found and decodes nothing; the find is added from the list
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  const found = page.getByRole('complementary', { name: 'Inspector' }).getByRole('list', { name: 'Protocols found' });
  await expect(found.locator(':scope > li')).toHaveCount(1);
  await expect(found).toContainText('SCL (clock) on CH1, SDA (data) on CH2');
  await expect(page.locator('.wave__group')).toHaveCount(0);
  await expect(page.getByText('Not saved')).toHaveCount(0);
  await found.getByRole('button', { name: 'Add I2C on CH1 and CH2' }).click();
  // the decoder's channels are one group under its name
  await expect(page.locator('.wave__group')).toContainText('I2C');
  await expect(page.locator('.wave__group')).toContainText('SCL on 1, SDA on 2');
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA']);
  await expect(description).toContainText('Decoders I2C (80 frames)');
  await expect(page.getByText('Not saved')).toBeVisible();

  // asking again adds nothing: the find opens its decoder instead
  await page.getByRole('complementary', { name: 'Inspector' }).getByRole('button', { name: 'Find protocols' }).click();
  await expect(found.getByRole('button', { name: 'Open I2C, decoded already' })).toBeVisible();
  await expect(page.locator('.wave__group')).toHaveCount(1);

  // the table is closed to one line until asked for
  await expect(page.getByRole('table')).toHaveCount(0);
  await page.getByRole('button', { name: 'Show the table' }).click();
  const rows = page.getByRole('table').locator('tbody tr');
  await expect(rows.first()).toContainText('Start: data fell while the clock was high.');
  await expect(rows.nth(2)).toContainText('Not acknowledged');
  // a row's time brings the frame into view and selects it
  await rows.nth(1).getByRole('button').click();
  await expect(description).toContainText('99.83 ms to 100.3 ms');
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `a capture with its table (${theme})`);
    await shot(page, `capture-${theme}`);
  }

  // undo takes the decoder away again, from the activity panel
  await page.getByRole('button', { name: /^Activity/ }).click();
  await expect(page.locator('.feed__item')).toContainText(['added an I2C decoder on CH1 and CH2', 'opened 3_I2C_bus.demo']);
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page.locator('.wave__group')).toHaveCount(0);
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA']);
  await axe(page, 'the activity panel');
  await app.close();
});

test('the Start tab returns to the start screen while the captures stay open', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await page.getByRole('button', { name: 'Start' }).click();
  await expect(page.getByRole('heading', { name: 'Logica' })).toBeVisible();
  await expect(page.locator('.tabs').getByRole('button', { name: '3_I2C_bus.demo', exact: true })).toBeVisible();
  await page.locator('.tabs').getByRole('button', { name: '3_I2C_bus.demo', exact: true }).click();
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await app.close();
});

test('a settings switch is named by its label, not by its explanation', async () => {
  const { app, page } = await start();
  // the settings are a dialog in the window, not a window of their own
  await page.locator('.rail').getByRole('button', { name: 'Settings' }).click();
  const win = page.getByRole('dialog', { name: 'Settings' });
  await expect(win).toBeVisible();
  expect(app.windows()).toHaveLength(1);
  await expect(win.getByRole('switch', { name: 'Show the minimap', exact: true })).toHaveCount(1);
  await expect(win.getByRole('switch', { name: /The whole capture/ })).toHaveCount(0);
  // a change is saved at once and shows behind the dialog
  await win.getByRole('radio', { name: 'Light' }).click({ force: true });
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the settings (${theme})`);
    await shot(page, `settings-${theme}`);
  }
  await win.getByRole('button', { name: 'Close' }).click();
  await expect(win).toHaveCount(0);
  // and the key opens them
  await page.keyboard.press('Control+,');
  await expect(win).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(win).toHaveCount(0);
  await app.close();
});

test('the decoded controls stay reachable at the smallest window', async () => {
  const { app, page } = await start([fixture('captures/mystery_D.demo')]);
  await findAndAdd(page);
  await page.getByRole('button', { name: 'Show the table' }).click();
  await page.keyboard.press('Control+b');
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setSize(960, 600));
  const close = page.locator('.decoded__head > .lg-button');
  await expect(close).toBeVisible();
  const box = (await close.boundingBox())!;
  const panel = (await page.locator('.decoded').boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(panel.x);
  expect(box.x + box.width).toBeLessThanOrEqual(panel.x + panel.width + 1);
  await close.click();
  await expect(page.getByRole('table')).toHaveCount(0);
  await app.close();
});

test('measuring is switched on first; then two clicks snap to edges and the stretch is measured', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  const canvas = page.locator('.wave__canvas');
  const readout = page.locator('.readout');
  const hint = page.getByText('"Measure a stretch" times the signal between two edges.');
  await expect(hint).toBeVisible();
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  const box = (await canvas.boundingBox())!;
  // where the two channels are: the tool measures on the one it is placed on
  const scl = { y: (await page.locator('.wave__tag').first().boundingBox())!.y + 30 };
  const sample = async (cursor: 'A' | 'B') => Number((/sample ([\d,]+)/.exec((await page.locator('#wave-description').innerText()).split(`Cursor ${cursor} at `)[1] ?? '') ?? [])[1]?.replaceAll(',', ''));

  // without the tool a click places nothing
  await page.mouse.click(box.x + box.width * 0.25, scl.y);
  await expect(hint).toBeVisible();
  await expect(page.locator('.wave__overlay')).toHaveCount(0);

  // the tool is switched on; the first click places A, the second B, and it goes off by itself
  const tool = page.getByRole('toolbar', { name: 'Waveform' }).getByRole('button', { name: 'Measure a stretch' });
  await tool.click();
  await expect(tool).toHaveAttribute('aria-pressed', 'true');
  await expect(readout).toContainText('Click where the stretch starts');
  await page.mouse.move(box.x + box.width * 0.25, scl.y);
  await expect(page.locator('.wave__overlay')).toBeVisible();
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the measuring tool (${theme})`);
    await shot(page, `measure-tool-${theme}`);
  }
  await page.mouse.click(box.x + box.width * 0.25, scl.y);
  await expect(readout).toContainText('Click where the stretch starts');
  await expect(page.locator('#wave-description')).toContainText('Cursor A at');
  await page.mouse.click(box.x + box.width * 0.75, scl.y);
  await expect(tool).toHaveAttribute('aria-pressed', 'false');
  await expect(readout).toContainText('B − A');
  await expect(page.locator('#wave-description')).toContainText('Cursor B at');

  // both ends are within reach (12 pixels) of where the clicks were, and the Measurements panel
  // opened on the channel they were placed on, over the stretch between them
  const [a, b] = [await sample('A'), await sample('B')];
  const perPixel = 10_000_008 / box.width;
  expect(Math.abs(a - 10_000_008 * 0.25)).toBeLessThanOrEqual(13 * perPixel);
  expect(Math.abs(b - 10_000_008 * 0.75)).toBeLessThanOrEqual(13 * perPixel);
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByRole('heading', { name: 'Measurements' })).toBeVisible();
  await expect(insp.getByText(/^Over the selection/)).toBeVisible();
  await expect(insp.locator('.lg-select')).toContainText('CH1');
  await expect(insp.locator('.facts').first()).toContainText(`${(b - a).toLocaleString('en-US')} samples`);

  // Escape clears them
  await canvas.press('Escape');
  await expect(hint).toBeVisible();

  // Escape while measuring only stops the tool, and keeps the end that was placed
  await page.keyboard.press('Control+Shift+M');
  await expect(tool).toHaveAttribute('aria-pressed', 'true');
  const now = (await canvas.boundingBox())!;
  await page.mouse.click(now.x + now.width * 0.5, scl.y);
  await page.keyboard.press('Escape');
  await expect(tool).toHaveAttribute('aria-pressed', 'false');
  await expect(readout).toContainText(/^A /);
  await app.close();
});

test('zoomed in, the measuring tool places its ends exactly on the edges', async () => {
  const { app, page, dataDir } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  // the engine says where the edges are; an agent's connection asks it
  const agent = await Agent.connect(dataDir, 'edge-check');
  type Session = { captures: { id: string; sampleCount: number; channels: { index: number }[] }[] };
  const capture = (await agent.command<Session>('session.get', {})).captures[0]!;
  const channel = capture.channels[0]!.index;
  const first = await agent.command<{ edges: { sample: number }[] }>('measure.edges', { capture: capture.id, channels: [channel], limit: 400 });
  const edges = first.edges.map((e) => e.sample);
  // two edges after one another, each far enough from its other neighbour to be pointed at alone
  const i = edges.findIndex((e, k) => k > 0 && k + 2 < edges.length && e >= 200 && e - edges[k - 1]! >= 40 && edges[k + 1]! - e >= 40 && edges[k + 1]! - e <= 100 && edges[k + 2]! - edges[k + 1]! >= 40);
  expect(i, 'the capture has two such edges near its start').toBeGreaterThan(0);
  const [e1, e2] = [edges[i]!, edges[i + 1]!];

  // 256 samples in view, the first edge in the middle: a pixel is a fraction of a sample
  await agent.command('view.set', { capture: capture.id, from: e1 - 128, to: e1 + 128 });
  await expect(page.getByText('edge-check moved your view.')).toBeVisible();
  // the window has the new view once its description says so
  await expect(page.locator('#wave-description')).toContainText(/\.demo: (?!0 s to 1 s)\S+ \S+ to \S+ \S+\. Channels/);
  const canvas = page.locator('.wave__canvas');
  const box = (await canvas.boundingBox())!;
  const y = (await page.locator('.wave__tag').first().boundingBox())!.y + 30;
  const x = (sample: number) => box.x + (box.width * (sample - (e1 - 128))) / 256;
  expect(9 * (256 / box.width), 'nine pixels are more than a sample').toBeGreaterThan(1);

  // nine pixels beside each edge: without snapping the cursors would be a sample or two off
  await page.getByRole('toolbar', { name: 'Waveform' }).getByRole('button', { name: 'Measure a stretch' }).click();
  await page.mouse.move(x(e1) + 9, y);
  await page.mouse.click(x(e1) + 9, y);
  await expect(page.locator('#wave-description')).toContainText(`Cursor A at`);
  await page.mouse.click(x(e2) - 9, y);
  const description = page.locator('#wave-description');
  await expect(description).toContainText(`(sample ${e1.toLocaleString('en-US')}). Cursor B at`);
  await expect(description).toContainText(new RegExp(`\\(sample ${e2.toLocaleString('en-US')}\\)\\.$`));
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.locator('.facts').first()).toContainText(`(${e2 - e1} samples)`);

  // away from every edge the cursor stays where the click was
  await page.getByRole('toolbar', { name: 'Waveform' }).getByRole('button', { name: 'Measure a stretch' }).click();
  const now = (await canvas.boundingBox())!;
  const quiet = Math.round((e1 + e2) / 2);
  await page.mouse.click(now.x + (now.width * (quiet - (e1 - 128))) / 256, y);
  await page.keyboard.press('Escape');
  const cursorA = async () => Number((/Cursor A at [^(]*\(sample ([\d,]+)\)/.exec(await description.innerText()) ?? [])[1]?.replaceAll(',', ''));
  await expect.poll(async () => Math.abs((await cursorA()) - quiet)).toBeLessThanOrEqual(2);
  await app.close();
});

test('what an agent does appears live, marked as the agent’s, and can be stopped', async () => {
  const { app, page, dataDir } = await start([fixture('captures/mystery_C.demo')]);
  await expect(page.locator('.wave__tag').first()).toBeVisible();
  const agent = await Agent.connect(dataDir, 'claude-code');
  const said = await agent.tool('show_user', { capture: 'c1', at: 6_600_000, label: 'calibration date', moveView: true });
  expect(said).toContain('The person now sees marker');

  await expect(page.getByText('claude-code moved your view.')).toBeVisible();
  await expect(page.locator('#wave-description')).toContainText('1 marker in view');
  await expect(page.locator('.state--agent')).toContainText('claude-code');
  await page.getByRole('button', { name: /^Activity/ }).click();
  await expect(page.locator('.feed__item[data-agent]').first()).toContainText('claude-code');
  await page.getByRole('button', { name: 'Stop agent actions' }).click();
  await expect(page.getByText('Agents cannot capture or switch outputs')).toBeVisible();
  await expect(page.locator('.state--agent')).toContainText('stopped');
  await page.getByRole('button', { name: 'Let agents continue' }).click();
  await expect(page.getByText('Agents work in this session.')).toBeVisible();
  await shot(page, 'agent');
  await app.close();
});

test('the minimap shows where the view is in the capture and moves it by keys, click and drag', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  const map = page.getByRole('slider', { name: 'Position in the capture' });
  const description = page.locator('#wave-description');
  // the whole capture at first: the window fills the strip
  await expect(map).toHaveAttribute('aria-valuenow', '50');
  await expect(map).toHaveAttribute('aria-valuetext', /of 1 s$/);

  // a quarter of the capture in view, in the middle
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await expect(description).toContainText('375 ms to 625 ms');
  await expect(map).toHaveAttribute('aria-valuetext', '375 ms to 625 ms of 1 s');

  // the keys: the ends, a tenth of the view, a whole view
  await map.focus();
  await map.press('End');
  await expect(description).toContainText('750 ms to 1 s');
  await map.press('Home');
  await expect(description).toContainText('to 250 ms');
  await expect(map).toHaveAttribute('aria-valuenow', '13');
  await map.press('PageDown');
  await expect(description).toContainText('250 ms to 500 ms');
  await map.press('ArrowRight');
  await expect(description).toContainText('275 ms to 525 ms');

  // a click outside the window centres the view there; dragging the window carries it along
  const box = (await map.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.75, box.y + 14);
  await expect(description).toContainText('625 ms to 875 ms');
  await page.mouse.move(box.x + box.width * 0.75, box.y + 14);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.5, box.y + 14, { steps: 5 });
  await page.mouse.up();
  await expect(description).toContainText('375 ms to 625 ms');
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the minimap (${theme})`);
    await shot(page, `minimap-${theme}`);
  }

  // a double click shows everything again
  await map.dblclick();
  await expect(map).toHaveAttribute('aria-valuetext', /of 1 s$/);
  await expect(map).toHaveAttribute('aria-valuenow', '50');

  // switched off in the settings it is gone, and the waveform has the room
  const canvas = page.locator('.wave__canvas');
  await canvas.press('Escape');
  const top = (await page.locator('.wave__scale').boundingBox())!.y;
  const set = (minimap: boolean) =>
    page.evaluate(async (on) => {
      const api = (window as unknown as { logica: { getSettings(): Promise<object>; setSettings(s: object): Promise<unknown> } }).logica;
      await api.setSettings({ ...(await api.getSettings()), minimap: on });
    }, minimap);
  await set(false);
  await expect(map).toHaveCount(0);
  expect((await page.locator('.wave__scale').boundingBox())!.y).toBe(top - 28);
  await set(true);
  await expect(map).toBeVisible();
  await app.close();
});

test('the decoded table reads on as it is scrolled, and is narrowed by a text or to problems', async () => {
  // this capture has a PWM signal: 999 periods, each a frame
  const { app, page } = await start([fixture('captures/mystery_D.demo')]);
  await findAndAdd(page);
  await page.getByRole('button', { name: 'Show the table' }).click();
  const table = page.getByRole('region', { name: 'Decoded data' });
  await table.getByRole('button', { name: /PWM/ }).click();
  const rows = table.locator('tbody tr');
  const total = 999;

  // a page at first, the next when the end is scrolled to, until all are there
  await expect(rows).toHaveCount(200);
  await expect(table.getByRole('status')).toContainText(`200 of ${total.toLocaleString('en-US')} frames so far`);
  await table.locator('.decoded__body').evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await expect(rows).toHaveCount(400);
  // the button is at the end of the list, where scrolling reads on too: on a slow machine both
  // read a page, so it is at least one page more
  await table.getByRole('button', { name: 'Show more' }).click();
  await expect.poll(() => rows.count()).toBeGreaterThanOrEqual(600);
  await axe(page, 'the decoded table with more to read');

  // a text narrows it; what matches nothing says so
  const filter = table.getByRole('searchbox', { name: 'Only frames containing' });
  await filter.fill('no frame has this text');
  await expect(table.getByRole('status')).toHaveText('No frame matches the filter.');
  await filter.fill('');
  await expect(rows).toHaveCount(200);
  const first = ((await rows.first().locator('td').nth(3).textContent()) ?? '').trim();
  await filter.fill(first);
  await expect(rows.first()).toContainText(first);
  await expect(table.getByRole('status')).toContainText('matching frame');
  await filter.fill('');

  // only the frames with a problem
  await table.getByRole('button', { name: 'Only frames with a problem' }).click();
  await expect(table.getByRole('button', { name: 'Only frames with a problem' })).toHaveAttribute('aria-pressed', 'true');
  await expect(table.getByRole('status')).toContainText(/No frame matches the filter\.|matching frame/);
  await axe(page, 'the decoded table narrowed to problems');
  await shot(page, 'decoded-filter');
  await app.close();
});

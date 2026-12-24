// Search and measurements against the built app and the real engine.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { findAndAdd, fixture, start } from './helpers';

async function axe(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page }).setLegacyMode(true).analyze();
  const problems = r.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join('; ')})`);
  expect(problems, `axe on ${what}`).toEqual([]);
}

async function shot(page: Page, name: string): Promise<void> {
  if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/${name}.png` });
}

const setTheme = (page: Page, theme: 'dark' | 'light') => page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);

async function choose(page: Page, select: Locator, option: string | RegExp): Promise<void> {
  await select.getByRole('button').click();
  await page.getByRole('option', { name: option }).click();
}

test('search finds edges, refuses a time without a unit, and walks through decoded frames', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await page.keyboard.press('Control+f');
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByRole('heading', { name: 'Search' })).toBeVisible();
  const field = (label: string) => insp.locator('.lg-select').filter({ has: page.locator('.lg-label', { hasText: new RegExp(`^${label}$`) }) });

  // without a decoder the search starts with edges
  await expect(field('Find')).toContainText('Edges');
  await insp.getByRole('button', { name: 'Search' }).click();
  const status = insp.getByRole('status');
  await expect(status).toContainText(/found\.|The first 500 matches/);
  await expect(insp.locator('.hits .rows__item').first()).toContainText('rising edge on CH1');
  // every hit after the first says how long after the one before it comes
  await expect(insp.locator('.hits .rows__item').first().locator('.hits__gap')).toHaveCount(0);
  await expect(insp.locator('.hits .rows__item').nth(1).locator('.hits__gap')).toHaveText(/^\+[\d.]+ (s|ms|µs|ns)$/);
  // the first hit is brought into view
  await expect(page.locator('#wave-description')).not.toContainText('0 s to 1 s');

  // a time needs its unit, and the message says so
  await choose(page, field('Find'), 'Pulses');
  await insp.getByRole('textbox', { name: 'Longer than' }).fill('5');
  await insp.getByRole('textbox', { name: 'Longer than' }).press('Enter');
  await expect(insp.getByRole('alert')).toContainText('"5" has no unit');
  await insp.getByRole('textbox', { name: 'Longer than' }).fill('1 ms');
  await insp.getByRole('textbox', { name: 'Longer than' }).press('Enter');
  await expect(insp.getByRole('alert')).toHaveCount(0);
  await expect(status).toContainText(/found\.|Nothing found\.|The first 500 matches/);

  // decoded content: the frames that were not acknowledged
  await findAndAdd(page);
  await expect(page.locator('.wave__group')).toContainText('80 frames');
  // the decoder gets its packet line: whole transactions under the bytes
  await page.getByRole('button', { name: 'I2C: channels and settings' }).click();
  const packets = insp.getByRole('switch', { name: 'Show a packet line' });
  await expect(packets).not.toBeChecked();
  await insp.getByText('Show a packet line').click();
  await expect(packets).toBeChecked();
  await expect(page.locator('#wave-description')).toContainText('I2C (80 frames, with a packet line)');
  await page.keyboard.press('Control+f');
  await choose(page, field('Find'), 'Decoded content');
  await expect(field('In')).toContainText('I2C');
  await insp.getByRole('textbox', { name: 'Containing' }).fill('not acknowledged');
  await insp.getByRole('textbox', { name: 'Containing' }).press('Enter');
  await expect(status).toContainText(/^\d+ found\.$/);
  const hits = insp.locator('.hits .rows__main');
  await expect(hits.first()).toHaveAttribute('aria-current', 'true');
  if ((await hits.count()) > 1) {
    await insp.getByRole('button', { name: 'Next hit' }).click();
    await expect(hits.nth(1)).toHaveAttribute('aria-current', 'true');
    await insp.getByRole('button', { name: 'Previous hit' }).click();
    await expect(hits.first()).toHaveAttribute('aria-current', 'true');
  }
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `search (${theme})`);
    await shot(page, `search-${theme}`);
  }

  // nothing matches: it says so
  await insp.getByRole('textbox', { name: 'Containing' }).fill('no such thing');
  await insp.getByRole('textbox', { name: 'Containing' }).press('Enter');
  await expect(status).toHaveText('Nothing found.');
  await app.close();
});

test('measurements follow the view and the selection', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await page.keyboard.press('Control+m');
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByRole('heading', { name: 'Measurements' })).toBeVisible();
  await expect(insp.getByText('Over what is in view: 0 s to 1 s.')).toBeVisible();
  const facts = insp.locator('.facts');
  await expect(facts).toContainText('1 s (10,000,008 samples)');
  await expect(facts).toContainText('Edges');
  const whole = await facts.innerText();

  // a selection (Shift and drag) is measured instead of the view. The inspector took room from the
  // waveform, which draws at its new width a frame later: a box read before then is too wide
  const canvas = page.locator('.wave__canvas');
  await expect.poll(() => canvas.evaluate((el) => el.clientWidth === el.closest('.wave__rows')!.clientWidth)).toBe(true);
  const box = (await canvas.boundingBox())!;
  await page.keyboard.down('Shift');
  await page.mouse.move(box.x + box.width * 0.25, box.y + 60);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.5, box.y + 60, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up('Shift');
  await expect(insp.getByText(/Over the selection: 250 ms to 500 ms\./)).toBeVisible();
  await expect(facts).toContainText(/250 ms \(2,5\d\d,\d{3} samples\)/);
  expect(await facts.innerText()).not.toEqual(whole);
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `measurements (${theme})`);
    await shot(page, `measure-${theme}`);
  }

  // another channel is measured over the same stretch
  await insp.locator('.lg-select').getByRole('button').click();
  await page.getByRole('option', { name: /SDA/ }).click();
  await expect(facts).toContainText(/250 ms \(2,5\d\d,\d{3} samples\)/);
  await app.close();
});

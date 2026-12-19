// A virtual analog channel against the built app and the real engine: added from the channel
// list, drawn as a row, changed through its tag, and removed.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { fixture, setCursorA, settledBox, start } from './helpers';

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

test('a virtual analog channel is added, drawn, changed and removed', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await page.getByRole('button', { name: 'Channels' }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByRole('heading', { name: 'Virtual analog channels' })).toBeVisible();
  // nothing to export before there is a channel
  await expect(insp.getByRole('button', { name: 'Export the values as CSV' })).toHaveCount(0);
  await insp.getByRole('button', { name: 'Add a virtual analog channel' }).click();
  await expect(insp.getByRole('heading', { name: 'Add a virtual analog channel' })).toBeVisible();
  const field = (label: string) => insp.locator('.lg-select').filter({ has: page.locator('.lg-label', { hasText: new RegExp(`^${label}`) }) });
  const add = insp.getByRole('button', { name: 'Add channel' });
  await expect(add).toBeDisabled();

  // a PWM level read from the clock line
  await choose(page, field('Source'), /PWM/);
  const todo = insp.getByRole('list', { name: 'Still to do' });
  await expect(todo).toContainText('Choose a channel for');
  await choose(page, insp.locator('.lg-select').filter({ hasText: 'Choose a channel' }).first(), /SCL/);
  await expect(todo).toHaveCount(0);

  // a number that is not one is said before anything is sent
  const high = insp.getByRole('textbox', { name: 'Highest value' });
  await high.fill('');
  await expect(todo).toContainText('Fill in every number of the scaling.');
  await expect(add).toBeDisabled();
  await high.fill('100');
  await insp.getByRole('textbox', { name: 'Unit' }).fill('%');
  await insp.getByRole('textbox', { name: 'Name' }).fill('Clock duty');
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `adding a virtual analog channel (${theme})`);
  }
  await add.click();

  // it is a row of its own, and the inspector shows the new channel
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA', 'Clock duty']);
  await expect(page.locator('#wave-description')).toContainText('Virtual analog channels Clock duty');
  await expect(insp.getByRole('heading', { name: 'Clock duty' })).toBeVisible();
  await expect(insp.getByRole('button', { name: 'Apply' })).toBeEnabled();
  await shot(page, 'analog');

  // changed through its tag
  await insp.getByRole('button', { name: 'Close the inspector' }).click();
  await page.getByRole('button', { name: 'Clock duty: settings' }).click();
  await expect(insp.getByRole('textbox', { name: 'Highest value' })).toHaveValue('100');
  await insp.getByRole('textbox', { name: 'Name' }).fill('SCL duty');
  await insp.getByRole('button', { name: 'Apply' }).click();
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA', 'SCL duty']);
  await expect(insp.getByRole('heading', { name: 'SCL duty' })).toBeVisible();

  // its row is made taller at its lower edge, with the pointer or the keys; undo takes it back
  const edge = page.getByRole('separator', { name: 'Height of SCL duty' });
  await expect(edge).toHaveAttribute('aria-valuenow', '160');
  // the drag starts from where the edge is once the rows and the inspector have been laid out
  // (the waveform has been read again after the rename), and from the height it has there
  await expect(page.getByRole('status').filter({ hasText: 'Reading the waveform' })).toHaveCount(0);
  const at = await settledBox(edge);
  await expect(edge).toHaveAttribute('aria-valuenow', '160');
  await page.mouse.move(at.x + 300, at.y + 3);
  await page.mouse.down();
  await page.mouse.move(at.x + 300, at.y + 3 + 60, { steps: 5 });
  await page.mouse.up();
  await expect(edge).toHaveAttribute('aria-valuenow', '220');
  await expect(insp.getByRole('textbox', { name: 'Row height' })).toHaveValue('220');
  await edge.focus();
  await edge.press('ArrowUp');
  await expect(insp.getByRole('textbox', { name: 'Row height' })).toHaveValue('212');
  await edge.press('Home');
  await expect(edge).toHaveAttribute('aria-valuenow', '40');
  await page.keyboard.press('Control+z');
  await expect(edge).toHaveAttribute('aria-valuenow', '212');
  await axe(page, 'a virtual analog channel');

  // it is measured like a channel, and read at the cursors
  await page.keyboard.press('Control+m');
  await expect(insp.getByRole('heading', { name: 'Measurements' })).toBeVisible();
  await expect(insp.getByText('value there is shown here')).toBeVisible();
  await choose(page, insp.locator('.lg-select'), /SCL duty \(virtual analog\)/);
  const facts = insp.locator('.facts').first();
  await expect(facts).toContainText('Mean');
  await expect(facts).toContainText('Peak to peak');
  await expect(facts).toContainText('%');
  const box = (await page.locator('.wave__canvas').boundingBox())!;
  await setCursorA(page, box.x + box.width * 0.4, box.y + 40);
  await expect(insp.locator('.facts__group')).toContainText('SCL duty');
  await expect(insp.locator('.facts__group')).toContainText(/A \d/);
  await axe(page, 'measurements of a virtual analog channel');
  await shot(page, 'analog-measure');

  // and searched: where the duty crosses a level
  await page.keyboard.press('Control+f');
  await choose(page, field('Find'), 'Virtual analog values');
  const level = insp.getByRole('textbox', { name: 'Level (%)' });
  await level.press('Enter');
  await expect(insp.getByRole('alert')).toContainText('Fill in the value to look for.');
  await level.fill('75');
  await level.press('Enter');
  await expect(insp.getByRole('alert')).toHaveCount(0);
  await expect(insp.getByRole('status')).toContainText(/\d+ found\.|The first 500 matches/);
  await axe(page, 'search in a virtual analog channel');
  await page.getByRole('button', { name: 'SCL duty: settings' }).click();

  // the list of channels has it, and it can be exported now
  await insp.getByRole('button', { name: 'Remove this channel' }).click();
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA']);
  await expect(insp.getByRole('heading', { name: 'Channels', exact: true })).toBeVisible();

  // undo brings it back, with its settings
  await page.keyboard.press('Control+z');
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA', 'SCL duty']);
  await expect(insp.locator('.rows__item').filter({ hasText: 'SCL duty' })).toBeVisible();
  await expect(insp.getByRole('button', { name: 'Export the values as CSV' })).toBeVisible();
  await app.close();
});

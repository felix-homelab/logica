// A virtual analog channel against the built app and the real engine: added from the channel
// list, drawn as a row, changed through its tag, and removed.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { fixture, start } from './helpers';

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
  await expect(page.locator('.wave__tag')).toHaveText(['1 · SCL', '2 · SDA', 'Clock duty']);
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
  await expect(page.locator('.wave__tag')).toHaveText(['1 · SCL', '2 · SDA', 'SCL duty']);
  await expect(insp.getByRole('heading', { name: 'SCL duty' })).toBeVisible();
  await axe(page, 'a virtual analog channel');

  // the list of channels has it, and it can be exported now
  await insp.getByRole('button', { name: 'Remove this channel' }).click();
  await expect(page.locator('.wave__tag')).toHaveText(['1 · SCL', '2 · SDA']);
  await expect(insp.getByRole('heading', { name: 'Channels', exact: true })).toBeVisible();

  // undo brings it back, with its settings
  await page.keyboard.press('Control+z');
  await expect(page.locator('.wave__tag')).toHaveText(['1 · SCL', '2 · SDA', 'SCL duty']);
  await expect(insp.locator('.rows__item').filter({ hasText: 'SCL duty' })).toBeVisible();
  await expect(insp.getByRole('button', { name: 'Export the values as CSV' })).toBeVisible();
  await app.close();
});

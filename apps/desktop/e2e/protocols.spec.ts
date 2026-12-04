// Protocols and decoders against the built app and the real engine: looking for protocols on
// chosen channels and on all of them, what a find says before it becomes a decoder, and the
// list of decoders.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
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

test('protocols are looked for on chosen channels and on all, and a find says why before it is added', async () => {
  // a PWM signal on channel 0, SPI on 2, 3, 5 and 6, UART on 4
  const { app, page } = await start([fixture('captures/mystery_D.demo')]);
  await expect(page.locator('.wave__tag').first()).toBeVisible();
  const toolbar = page.getByRole('button', { name: 'Decoders', exact: true });
  await toolbar.click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByRole('heading', { name: 'Decoders', exact: true })).toBeVisible();
  await expect(toolbar).toHaveAttribute('aria-pressed', 'true');
  const groups = page.locator('.wave__group');
  const status = insp.getByRole('status');
  // opened for the first time, it has looked at every channel already, and decoded nothing
  await expect(status).toContainText('3 protocols found, on 6 of 6 channels.');
  await expect(groups).toHaveCount(0);

  // one channel: looked at as if it were alone
  await insp.getByText('Chosen', { exact: true }).click();
  const look = insp.getByRole('button', { name: /^Find / });
  await expect(look).toBeDisabled();
  await expect(insp.getByText('Choose the channels that belong to one bus.')).toBeVisible();
  await insp.getByRole('group', { name: 'Channels to look at' }).getByRole('button', { name: /^CH4\b/ }).click();
  await expect(look).toHaveText('Find on CH4');
  await look.click();
  await expect(status).toContainText('1 protocol found, on 1 of 1 channel.');
  const finds = insp.getByRole('list', { name: 'Protocols found' });
  const uart = finds.locator(':scope > li').filter({ hasText: 'UART' }).first();
  await expect(uart).toContainText(/Very likely|Likely|Possible/);
  await expect(uart).toContainText('on CH4');
  // the reasons are a click away
  await expect(uart.getByText('For:').first()).toBeHidden();
  await uart.locator('summary').click();
  await expect(uart.getByText('For:').first()).toBeVisible();
  // nothing is decoded until asked for
  await expect(groups).toHaveCount(0);
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `a protocol found on one channel (${theme})`);
    await shot(page, `protocols-one-${theme}`);
  }
  await uart.getByRole('button', { name: 'Add UART on CH4' }).click();
  await expect(groups).toHaveCount(1);
  await expect(uart.getByRole('button', { name: /^Open .*decoded already$/ })).toBeVisible();
  await expect(insp.locator('.rows__item')).toHaveCount(1);

  // every channel: the UART is known, the others are offered together
  await insp.getByText('All', { exact: true }).click();
  await expect(look).toHaveText('Find protocols');
  await look.click();
  await expect(status).toContainText('3 protocols found');
  await expect(finds.locator(':scope > li')).toHaveCount(3);
  await insp.getByRole('button', { name: 'Add all 2' }).click();
  await expect(groups).toHaveCount(3);
  await expect(insp.locator('.rows__item')).toHaveCount(3);
  await expect(insp.getByRole('button', { name: /^Add all/ })).toHaveCount(0);
  for (const summary of await insp.locator('details > summary').all()) await summary.click();
  // with everything open nothing is wider than the panel
  expect(await insp.locator('.panel__scroll').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  await axe(page, 'everything detection found');
  await shot(page, 'protocols-all');

  // the list of decoders opens and removes them
  await insp.getByRole('button', { name: /^Remove UART/ }).click();
  await expect(groups).toHaveCount(2);
  await expect(finds.getByRole('button', { name: 'Add UART on CH4' })).toBeVisible();

  // from a channel: its tag, then a look at that channel alone
  await page.locator('.wave__tag', { hasText: /^CH0/ }).click();
  await insp.getByRole('button', { name: 'Look for a protocol on this channel' }).click();
  await expect(insp.getByRole('heading', { name: 'Decoders', exact: true })).toBeVisible();
  await expect(status).toContainText('1 protocol found, on 1 of 1 channel.');
  await expect(insp.getByRole('group', { name: 'Channels to look at' }).getByRole('button', { name: /^CH0\b/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(finds.getByRole('button', { name: /^Open .*decoded already$/ })).toBeVisible();
  await app.close();
});

test('"Decoders" lists what a look found and decodes only what is added', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  // another panel is open: the finds take its place, since they are what was asked for
  await page.keyboard.press('Control+f');
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByRole('heading', { name: 'Decoders', exact: true })).toBeVisible();
  await expect(insp.getByRole('status')).toContainText('1 protocol found, on 2 of 2 channels.');
  const find = insp.getByRole('list', { name: 'Protocols found' }).locator(':scope > li').first();
  await expect(find).toContainText('SCL (clock) on CH1, SDA (data) on CH2');
  await expect(find).toContainText(/(Very likely|Likely|Possible)\d+ %/);
  await expect(page.locator('.wave__group')).toHaveCount(0);
  await find.getByRole('button', { name: 'Add I2C on CH1 and CH2' }).click();
  await expect(page.locator('.wave__group')).toContainText('I2C');
  // its decoder opens from the find
  await find.getByRole('button', { name: /^Open .*decoded already$/ }).click();
  await expect(insp.getByRole('textbox', { name: 'Name' })).toHaveValue('I2C');
  await app.close();
});

// The command palette and the keyboard map against the built app and the real engine.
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
/** The modifier the window shows for this platform (bridge.ts `mod`). */
const mod = process.platform === 'darwin' ? '⌘' : 'Ctrl';

test('without a capture the palette opens files and says why capture commands cannot run', async () => {
  const { app, page } = await start();
  await page.getByRole('button', { name: /Search commands/ }).click();
  const box = page.getByRole('combobox', { name: 'Search commands' });
  await expect(box).toBeFocused();
  await box.fill('measure');
  const option = page.getByRole('option', { name: /Measurements/ });
  await expect(option).toContainText('No capture is open');
  await expect(option).toHaveAttribute('aria-disabled', 'true');
  // Enter on it does nothing, and the palette stays
  await box.press('Enter');
  await expect(box).toBeVisible();
  await box.fill('zzzz');
  await expect(page.getByRole('status').filter({ hasText: 'Nothing by that name' })).toBeVisible();
  await axe(page, 'the palette with nothing found');
  await box.press('Escape');
  await expect(box).toHaveCount(0);
  await app.close();
});

test('the palette runs commands, goes to what the capture holds, and shows each key', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  const box = page.getByRole('combobox', { name: 'Search commands' });
  const insp = page.getByRole('complementary', { name: 'Inspector' });

  // a command by a word of its name, run with Enter
  await page.keyboard.press('Control+k');
  await box.fill('find prot');
  await expect(page.getByRole('option').first()).toContainText('Find protocols');
  await box.press('Enter');
  await expect(box).toHaveCount(0);
  // the command lists what it found; adding it is a step of its own
  await page.getByRole('list', { name: 'Protocols found' }).getByRole('button', { name: /^Add I2C/ }).click();
  await expect(page.locator('.wave__group')).toContainText('80 frames');

  // the keys are shown next to their commands
  await page.keyboard.press('Control+k');
  await box.fill('search the');
  await expect(page.getByRole('option', { name: /Search the capture/ })).toContainText(mod + ' F');
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the palette (${theme})`);
    await shot(page, `palette-${theme}`);
  }

  // what the capture holds: a decoder, chosen with the arrow keys
  await box.fill('i2c');
  await expect(page.getByRole('option').first()).toHaveAttribute('aria-selected', 'true');
  const decoder = page.getByRole('option').filter({ hasText: '80 frames' });
  await expect(decoder).toBeVisible();
  const index = await page.getByRole('option').evaluateAll((all) => all.findIndex((o) => o.textContent?.includes('80 frames')));
  for (let i = 0; i < index; i++) await box.press('ArrowDown');
  await expect(decoder).toHaveAttribute('aria-selected', 'true');
  await box.press('Enter');
  await expect(insp.getByRole('heading', { name: 'I2C' })).toBeVisible();

  // a channel by its name, chosen with the pointer
  await page.keyboard.press('Control+k');
  await box.fill('sda');
  await page.getByRole('option', { name: /CH2 SDA/ }).click();
  await expect(insp.getByRole('heading', { name: 'CH2 SDA' })).toBeVisible();

  // a marker made from the palette is found there by its name
  await page.keyboard.press('Control+k');
  await box.fill('add a marker');
  await box.press('Enter');
  await expect(insp.getByRole('heading', { name: 'Marker M1' })).toBeVisible();
  await insp.getByRole('button', { name: 'Close the inspector' }).click();
  await page.keyboard.press('Control+k');
  await box.fill('M1');
  await page.getByRole('option', { name: /M1/ }).click();
  await expect(insp.getByRole('heading', { name: 'Marker M1' })).toBeVisible();
  await app.close();
});

test('F1 lists the keys, and each listed key is one the window acts on', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await page.keyboard.press('F1');
  const map = page.getByRole('dialog', { name: 'Keyboard shortcuts' });
  await expect(map).toBeVisible();
  await expect(map.getByText('Save as')).toBeVisible();
  await expect(map.getByText(mod + ' Shift S')).toBeVisible();
  await expect(map.getByText('Cursor A, cursor B', { exact: true })).toBeVisible();
  // the whole map is read at once: nothing in it scrolls, in either direction
  const body = map.locator('.lg-dialog__body');
  expect(await body.evaluate((el) => [el.scrollHeight - el.clientHeight, el.scrollWidth - el.clientWidth])).toEqual([0, 0]);
  await expect(map.getByText('Select a stretch')).toBeInViewport();
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the keyboard map (${theme})`);
    await shot(page, `keys-${theme}`);
  }
  // while the map is open the window's keys stay out of what is behind it: nothing is closed or opened
  await page.keyboard.press('Control+w');
  await page.keyboard.press('Control+m');
  await expect(map).toBeVisible();
  await expect(page.locator('.tab')).toHaveCount(2);
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toHaveCount(0);
  await map.getByRole('button', { name: 'Close' }).click();
  await expect(map).toHaveCount(0);
  // one of the listed keys, tried
  await page.keyboard.press('Control+m');
  await expect(page.getByRole('complementary', { name: 'Inspector' }).getByRole('heading', { name: 'Measurements' })).toBeVisible();
  await app.close();
});

test('the bracket keys set the cursors when typed with AltGr too, and the middle button closes a tab', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  const description = page.locator('#wave-description');
  await page.locator('.wave__canvas').focus();
  await page.keyboard.press('[');
  await expect(description).toContainText('Cursor A at');
  await page.keyboard.press('Escape');
  await expect(description).not.toContainText('Cursor A at');
  // on a German or French keyboard "[" and "]" are typed with AltGr, which Windows reports as
  // Ctrl and Alt together
  await page.keyboard.press('Control+Alt+[');
  await expect(description).toContainText('Cursor A at');
  await page.keyboard.press('Control+Alt+]');
  await expect(description).toContainText('Cursor B at');
  // Ctrl alone is not AltGr: it leaves the cursors alone
  await page.keyboard.press('Escape');
  // the cleared view has to be drawn first: the next key starts from the view it sees
  await expect(description).not.toContainText('Cursor B at');
  await page.keyboard.press('Control+[');
  await page.keyboard.press(']');
  await expect(description).toContainText('Cursor B at');
  await expect(description).not.toContainText('Cursor A at');

  await expect(page.locator('.tab')).toHaveCount(2);
  await page.locator('.tab').nth(1).click({ button: 'middle' });
  await expect(page.locator('.tab')).toHaveCount(1);
  await expect(page.getByRole('heading', { name: 'Logica' })).toBeVisible();
  await app.close();
});

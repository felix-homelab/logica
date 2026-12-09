// The inspector against the built app and the real engine: a decoder added and changed by hand,
// a channel's name, colour and hiding, and a marker set, named and removed.
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { findAndAdd, fixture, setCursorA, start } from './helpers';

async function axe(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page }).setLegacyMode(true).analyze();
  const problems = r.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join('; ')})`);
  expect(problems, `axe on ${what}`).toEqual([]);
}

async function shot(page: Page, name: string): Promise<void> {
  if (process.env.LOGICA_SHOTS) await page.screenshot({ path: `${process.env.LOGICA_SHOTS}/${name}.png` });
}

const setTheme = (page: Page, theme: 'dark' | 'light') => page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);

/** Chooses an option in one of the inspector's lists. */
async function choose(page: Page, select: Locator, option: string | RegExp): Promise<void> {
  await select.getByRole('button').click();
  // a name is the whole name: I2C is not I2C EEPROM
  await page.getByRole('option', { name: option, exact: true }).click();
}

test('a decoder is added by hand, renamed, shown as hex and removed', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  // adding by hand is in the same panel as finding
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await insp.getByRole('button', { name: 'By hand' }).click();
  await expect(insp.getByRole('heading', { name: 'Add a decoder' })).toBeVisible();

  const selects = insp.locator('.lg-select');
  await choose(page, selects.first(), 'I2C');
  // the protocol's signals appear, and it says what is still missing
  await expect(selects).toHaveCount(3);
  await expect(insp.getByText('Still to choose:')).toBeVisible();
  await expect(insp.getByRole('button', { name: 'Add I2C' })).toBeDisabled();
  await choose(page, selects.nth(1), /SCL/);
  await choose(page, selects.nth(2), /SDA/);
  await expect(insp.getByText('Still to choose:')).toHaveCount(0);
  await insp.getByRole('button', { name: 'Add I2C' }).click();

  // the new decoder is a group, and the inspector shows it
  await expect(page.locator('.wave__group')).toContainText('80 frames');
  await expect(insp.getByRole('heading', { name: 'I2C' })).toBeVisible();
  await expect(insp.getByText('80 frames')).toBeVisible();

  const name = insp.getByRole('textbox', { name: 'Name' });
  await name.fill('EEPROM bus');
  await name.press('Enter');
  await expect(page.locator('.wave__group')).toContainText('EEPROM bus');
  await expect(insp.getByRole('heading', { name: 'EEPROM bus' })).toBeVisible();
  // a required name does not become blank while the decoder keeps the old one
  await name.fill('');
  await name.press('Enter');
  await expect(name).toHaveValue('EEPROM bus');

  await choose(page, insp.locator('.lg-select').filter({ hasText: 'Show data as' }), 'Hex');
  await expect(insp.locator('.lg-select').filter({ hasText: 'Show data as' })).toContainText('Hex');
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `the inspector with a decoder (${theme})`);
    await shot(page, `inspector-decoder-${theme}`);
  }

  // the group's name opens the same decoder again
  await insp.getByRole('button', { name: 'Close the inspector' }).click();
  await expect(insp).toHaveCount(0);
  await page.getByRole('button', { name: 'EEPROM bus: channels and settings' }).click();
  await insp.getByRole('button', { name: 'Remove this decoder' }).click();
  await expect(page.locator('.wave__group')).toHaveCount(0);
  await expect(insp).toHaveCount(0);
  await app.close();
});

test('a decoder that reads another decoder is found in that decoder and added from it', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await insp.getByRole('button', { name: 'By hand' }).click();

  // the protocol is found by typing; by hand there are only protocols that read channels
  const protocol = insp.getByRole('combobox', { name: 'Protocol' });
  await protocol.fill('eeprom');
  await expect(page.getByText('No protocol with that name reads channels.')).toBeVisible();
  await expect(page.getByRole('option', { name: /EEPROM/ })).toHaveCount(0);
  await protocol.fill('i2');
  await expect(page.getByRole('option', { name: 'I2C', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: /EEPROM/ })).toHaveCount(0);
  await shot(page, 'protocol-search');
  await page.getByRole('option', { name: 'I2C', exact: true }).click();
  await expect(protocol).toHaveValue('I2C');
  const selects = insp.locator('.lg-select');
  await choose(page, selects.nth(1), /SCL/);
  await choose(page, selects.nth(2), /SDA/);
  await insp.getByRole('button', { name: 'Add I2C' }).click();
  await expect(page.locator('.wave__group')).toContainText('80 frames');

  // the I2C decoder says what its data reads as, with the reason, and offers to add it
  await expect(insp.getByRole('heading', { name: 'Decoders on this one' })).toBeVisible();
  const add = insp.getByRole('combobox', { name: 'Add' });
  await expect(add).toHaveValue('I2C EEPROM');
  await expect(insp.getByText(/Found: 0x50 answered 2 writes and 1 read; 0x50 to 0x57 is where 24-series EEPROMs answer\./)).toBeVisible();
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `a decoder with a decoder found in it (${theme})`);
    await shot(page, `inspector-stacked-found-${theme}`);
  }
  // the Decoders panel names it too
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  await expect(insp.getByRole('heading', { name: 'Found in what is decoded' })).toBeVisible();
  await shot(page, 'decoders-found-inside');
  await insp.getByRole('button', { name: 'Add I2C EEPROM on I2C' }).click();

  // one group for both, added with the memory size read off the data; it says what it reads
  await expect(insp.getByRole('heading', { name: 'I2C EEPROM', exact: true })).toBeVisible();
  await expect(page.locator('.wave__group')).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'I2C + I2C EEPROM: channels and settings' })).toBeVisible();
  await expect(insp.getByRole('heading', { name: 'Reads' })).toBeVisible();
  await expect(insp.getByRole('heading', { name: 'Channels' })).toHaveCount(0);
  await expect(insp.getByText('1 write (11 bytes) and 1 read (11 bytes) at 0x50.')).toBeVisible();
  await shot(page, 'inspector-stacked');

  // nothing is offered twice: the panel has no find left, and the I2C decoder names its reader
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  await expect(insp.getByRole('heading', { name: 'Found in what is decoded' })).toHaveCount(0);
  await insp.getByRole('button', { name: /^I2C\s*80 frames/ }).click();
  await expect(insp.getByRole('heading', { name: 'I2C', exact: true })).toBeVisible();
  await expect(insp.getByRole('combobox', { name: 'Add' })).toHaveCount(0);
  await expect(insp.getByRole('button', { name: 'Remove this decoder' })).toBeDisabled();
  await expect(insp.getByText(/Read by I2C EEPROM, which has nothing to read without it/)).toBeVisible();

  // removed, it is offered again from the decoder
  await insp.getByRole('button', { name: 'I2C EEPROM', exact: true }).first().click();
  await insp.getByRole('button', { name: 'Remove this decoder' }).click();
  await page.getByRole('button', { name: 'I2C: channels and settings' }).click();
  await insp.getByRole('button', { name: 'Add I2C EEPROM' }).click();
  await expect(page.getByRole('button', { name: 'I2C + I2C EEPROM: channels and settings' })).toBeVisible();
  await app.close();
});

test('a channel is renamed, coloured, hidden and shown again', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await page.getByRole('button', { name: 'CH1: SCL: name and colour' }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  const name = insp.getByRole('textbox', { name: 'Name' });
  await expect(name).toHaveValue('SCL');
  await name.fill('CLOCK');
  await name.press('Enter');
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: CLOCK', 'CH2: SDA']);

  await insp.getByRole('button', { name: 'Colour #26ad34' }).click();
  await expect(insp.getByRole('button', { name: 'Colour #26ad34' })).toHaveAttribute('aria-pressed', 'true');

  // any other colour: written as hex, short or long, or chosen in the system's picker
  const hex = insp.getByRole('textbox', { name: 'Own colour, as hex' });
  const picker = insp.getByLabel('Pick any colour');
  await expect(hex).toHaveValue('#26ad34');
  await expect(picker).toHaveValue('#26ad34');
  await hex.fill('3AF');
  await hex.press('Enter');
  await expect(hex).toHaveValue('#33aaff');
  await expect(picker).toHaveValue('#33aaff');
  await expect(insp.getByRole('button', { name: 'Colour #26ad34' })).toHaveAttribute('aria-pressed', 'false');
  await hex.fill('teal');
  await hex.press('Enter');
  await expect(insp.getByText('"teal" is not a colour. Write it as three or six hex digits, such as #26ad34.')).toBeVisible();
  await picker.fill('#123456');
  await expect(hex).toHaveValue('#123456');
  await expect(insp.getByText(/is not a colour/)).toHaveCount(0);
  await axe(page, 'the inspector with a channel');
  await shot(page, 'inspector-channel');

  // hidden, it takes no room; the list of channels still has it
  await insp.getByText('Show in the waveform').click();
  await expect(page.locator('.wave__tag')).toHaveText(['CH2: SDA']);
  await insp.getByRole('button', { name: 'All channels' }).click();
  await expect(insp.getByText('1 of 2 channels are hidden.')).toBeVisible();
  await axe(page, 'the list of channels');
  await insp.getByRole('button', { name: /^Show .*CLOCK/ }).click();
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: CLOCK', 'CH2: SDA']);
  await expect(insp.getByText('All 2 channels are shown.')).toBeVisible();
  await app.close();
});

test('a marker is set at cursor A, named and removed', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  const canvas = page.locator('.wave__canvas');
  // the capture is drawn before the place of the click is worked out from the canvas
  await expect(page.locator('.wave__tag')).toHaveCount(2);
  // on Linux the window can still be growing to its size here, which moves what is under a
  // place worked out a moment ago: the cursor is placed again until it is on the edge at 250 ms
  await expect(async () => {
    const box = (await canvas.boundingBox())!;
    await setCursorA(page, box.x + box.width * 0.25, box.y + 150);
    await expect(page.locator('.readout')).toContainText('A 250', { timeout: 1000 });
  }).toPass({ timeout: 15_000 });

  await page.getByRole('button', { name: 'Markers' }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  await expect(insp.getByText('No markers yet.')).toBeVisible();
  await expect(insp.getByText('It is set at cursor A.')).toBeVisible();
  await insp.getByRole('button', { name: 'Add a marker' }).click();
  await expect(insp.getByRole('heading', { name: 'Marker M1' })).toBeVisible();
  await expect(insp.getByText('At 250')).toBeVisible();
  await expect(page.locator('#wave-description')).toContainText('1 marker in view');

  const label = insp.getByRole('textbox', { name: 'Label' });
  await label.fill('reset');
  await label.press('Enter');
  await expect(insp.getByRole('heading', { name: 'Marker reset' })).toBeVisible();
  const note = insp.getByRole('textbox', { name: 'Note' });
  await note.fill('the bus goes quiet here');
  await note.press('Enter');
  await axe(page, 'the inspector with a marker');
  await shot(page, 'inspector-marker');

  // moved to where cursor A is now, then stretched over a selection
  const move = insp.getByRole('button', { name: 'To cursor A' });
  // the inspector took room from the waveform: its canvas is narrower than at the start
  const now = (await canvas.boundingBox())!;
  await expect(move).toBeDisabled();
  await setCursorA(page, now.x + now.width * 0.5, now.y + 150);
  await move.click();
  await expect(insp.getByText('At 500')).toBeVisible();
  await expect(insp.getByRole('button', { name: 'Over the selection' })).toBeDisabled();
  await page.keyboard.down('Shift');
  await page.mouse.move(now.x + now.width * 0.2, now.y + 150);
  await page.mouse.down();
  await page.mouse.move(now.x + now.width * 0.3, now.y + 150, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up('Shift');
  await insp.getByRole('button', { name: 'Over the selection' }).click();
  await expect(insp.getByText(/At 200 ms .*, to 300 ms/)).toBeVisible();
  await expect(insp.getByText('It marks a stretch now.')).toBeVisible();
  // back to a single place, at the quarter the rest of the test expects
  await setCursorA(page, now.x + now.width * 0.25, now.y + 150);
  await move.click();
  await expect(insp.getByText(/^At 250 ms \(sample [\d,]+\)\. Set by you\.$/)).toBeVisible();

  // its flag on the time scale opens it again
  await insp.getByRole('button', { name: 'All markers' }).click();
  await expect(insp.locator('.rows__item')).toContainText(['reset']);
  const scale = (await page.locator('.wave__scale').boundingBox())!;
  await page.mouse.click(scale.x + scale.width * 0.25 + 4, scale.y + scale.height - 8);
  await expect(insp.getByRole('textbox', { name: 'Note' })).toHaveValue('the bus goes quiet here');

  // dragging the flag moves the marker, as one change that undo takes back
  const flagX = scale.x + scale.width * 0.25 + 4;
  const flagY = scale.y + scale.height - 8;
  await page.mouse.move(flagX, flagY);
  await page.mouse.down();
  await page.mouse.move(flagX + scale.width * 0.5, flagY, { steps: 6 });
  await page.mouse.up();
  await expect(insp.getByText(/^At 750 ms \(sample [\d,]+\)\. Set by you\.$/)).toBeVisible();
  await page.keyboard.press('Control+z');
  await expect(insp.getByText(/^At 250 ms \(sample [\d,]+\)\. Set by you\.$/)).toBeVisible();

  await insp.getByRole('button', { name: 'Remove this marker' }).click();
  await expect(page.locator('#wave-description')).toContainText('0 markers in view');
  await expect(insp).toHaveCount(0);
  await app.close();
});

test('the panels are resized by dragging an edge or with the keys, within their limits', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  await page.getByRole('button', { name: 'Channels' }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  const width = async (l: Locator) => Math.round((await l.boundingBox())!.width);
  expect(await width(insp)).toBe(300);

  // the keys: an arrow moves the edge, Home and End go to the limits, Enter back to the usual size
  const edge = page.getByRole('separator', { name: 'Size of the inspector' });
  await edge.focus();
  await edge.press('ArrowLeft');
  await expect(edge).toHaveAttribute('aria-valuenow', '316');
  expect(await width(insp)).toBe(316);
  await edge.press('Home');
  expect(await width(insp)).toBe(260);
  await edge.press('End');
  expect(await width(insp)).toBe(560);
  await edge.press('Enter');
  expect(await width(insp)).toBe(300);

  // the pointer: dragging the edge to the left makes the inspector wider, and the waveform narrower
  const canvas = page.locator('.wave__canvas');
  // the canvas takes its width from a ResizeObserver on its rows; wait for it to catch up with the
  // keys above. The rows are the measure, not a number: a window's frame takes a different share
  // of its size on each system
  const rows = page.locator('.wave__rows');
  await expect.poll(async () => (await width(canvas)) - (await rows.evaluate((el) => Math.floor(el.clientWidth)))).toBe(0);
  const before = await width(canvas);
  const box = (await edge.boundingBox())!;
  await page.mouse.move(box.x + 3, box.y + 200);
  await page.mouse.down();
  await page.mouse.move(box.x + 3 - 100, box.y + 200, { steps: 5 });
  await page.mouse.up();
  expect(await width(insp)).toBe(400);
  await expect.poll(() => width(canvas)).toBe(before - 100);
  await axe(page, 'a resized inspector');
  await edge.dblclick();
  expect(await width(insp)).toBe(300);

  // the side panel and the decoded data have an edge too; the side panel takes the inspector's
  // place next to the rail, and the inspector takes it back
  await page.keyboard.press('Control+b');
  await expect(insp).toHaveCount(0);
  const side = page.getByRole('separator', { name: 'Size of the activity panel' });
  await side.focus();
  await side.press('Shift+ArrowLeft');
  expect(await width(page.getByRole('complementary', { name: 'Activity' }))).toBe(384);
  await findAndAdd(page);
  await expect(page.getByRole('complementary', { name: 'Activity' })).toHaveCount(0);
  await expect(insp).toBeVisible();
  await page.getByRole('button', { name: 'Show the table' }).click();
  const bottom = page.getByRole('separator', { name: 'Size of the decoded data' });
  await bottom.focus();
  await bottom.press('ArrowUp');
  expect(Math.round((await page.getByRole('region', { name: 'Decoded data' }).boundingBox())!.height)).toBe(256);
  await axe(page, 'the inspector and the decoded data open');
  await shot(page, 'panels');
  await app.close();
});

test('channels are grouped by hand under a name, and taken out again', async () => {
  const { app, page } = await start([fixture('captures/3_I2C_bus.demo')]);
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  const group = insp.getByRole('textbox', { name: 'Group' });
  const header = page.locator('.wave__group');
  await page.getByRole('button', { name: 'CH1: SCL: name and colour' }).click();
  await group.fill('Bus');
  await group.press('Enter');
  await expect(header).toHaveCount(1);
  await expect(header).toContainText('Bus');
  await expect(header).toContainText('1 channel');

  await page.getByRole('button', { name: 'CH2: SDA: name and colour' }).click();
  await expect(group).toHaveValue('');
  await group.fill('Bus');
  await group.press('Enter');
  await expect(header).toContainText('2 channels');
  await expect(page.locator('.wave__tag')).toHaveText(['CH1: SCL', 'CH2: SDA']);
  for (const theme of ['dark', 'light'] as const) {
    await setTheme(page, theme);
    await axe(page, `channels grouped by hand (${theme})`);
    await shot(page, `group-${theme}`);
  }

  // out of the group again; undo puts it back, and the last one out removes the group
  await group.fill('');
  await group.press('Enter');
  await expect(header).toContainText('1 channel');
  // from the waveform: in a text field Ctrl+Z belongs to the text
  await page.locator('.wave__canvas').press('Control+z');
  await expect(header).toContainText('2 channels');
  await expect(group).toHaveValue('Bus');
  await group.fill('');
  await group.press('Enter');
  await expect(header).toContainText('1 channel');
  await page.getByRole('button', { name: 'CH1: SCL: name and colour' }).click();
  await expect(group).toHaveValue('Bus');
  await group.fill('');
  await group.press('Enter');
  await expect(header).toHaveCount(0);
  await app.close();
});

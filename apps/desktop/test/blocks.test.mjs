// The waveform's blocks: separate channels, a decoder's channels as one group with its data inside.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { layoutBlocks, blocksHeight, fitChannel, tagOf, rolesNote, SIZES, CHANNEL_MIN, CHANNEL_MAX } from '../src/renderer/src/blocks.ts';

const ch = (index, extra = {}) => ({ index, name: `CH${index}`, hidden: false, ...extra });
const channels = [0, 1, 2, 3, 4].map((i) => ch(i));
const i2c = { id: 'i2c-1', config: { name: 'I2C', roles: { scl: 0, sda: 1 } }, lanes: [1], channels: [0, 1] };
const uart = { id: 'uart-1', config: { name: 'UART', roles: { rx: 3, tx: 2 } }, lanes: [2, 3], channels: [2, 3] };
const shape = (blocks) => blocks.map((b) => `${b.kind}${b.title ? ` ${b.title}` : ''}: ${b.lines.map((l) => `${l.kind} ${l.label}`).join(' | ')}`);

test('channels without a decoder are separate blocks with a gap between them', () => {
  const blocks = layoutBlocks(channels.slice(0, 2), []);
  assert.deepEqual(shape(blocks), ['solo: channel CH0', 'solo: channel CH1']);
  assert.equal(blocks[0].y, SIZES.gap);
  assert.equal(blocks[0].h, SIZES.channel);
  assert.equal(blocks[1].y, blocks[0].y + blocks[0].h + SIZES.gap);
  assert.equal(blocksHeight(blocks), 2 * SIZES.channel + 3 * SIZES.gap);
});

test("a decoder's channels form one group with its data under the channel it is on", () => {
  const blocks = layoutBlocks(channels, [i2c, uart]);
  assert.deepEqual(shape(blocks), [
    'group I2C: channel CH0: SCL | channel CH1: SDA | band SDA',
    'group UART: channel CH2: TX | band TX | channel CH3: RX | band RX',
    'solo: channel CH4',
  ]);
  const [g] = blocks;
  assert.equal(g.note, 'SCL on 0, SDA on 1');
  // the header comes first, then the lines without gaps, and the block ends with its last line
  assert.equal(g.lines[0].y, g.y + SIZES.header);
  assert.equal(g.lines[1].y, g.lines[0].y + SIZES.channel);
  assert.equal(g.lines[2].h, SIZES.band);
  assert.equal(g.y + g.h, g.lines[2].y + g.lines[2].h);
});

test('lines never overlap and blocks are in order', () => {
  const blocks = layoutBlocks(channels, [i2c, uart], [{ id: 'a1', config: { name: 'Duty' } }]);
  let y = 0;
  for (const b of blocks) {
    assert.ok(b.y >= y + SIZES.gap, `${b.key} starts after a gap`);
    let ly = b.y;
    for (const l of b.lines) {
      assert.ok(l.y >= ly, `${l.key} follows the line before it`);
      ly = l.y + l.h;
    }
    assert.equal(ly, b.y + b.h);
    y = b.y + b.h;
  }
});

test('a hidden channel takes no room; what a decoder read stays when its channels are hidden', () => {
  const hidden = channels.map((c) => (c.index < 2 ? { ...c, hidden: true } : c));
  assert.deepEqual(shape(layoutBlocks(hidden, [i2c])), ['group I2C: band I2C', 'solo: channel CH2', 'solo: channel CH3', 'solo: channel CH4']);
  const one = channels.map((c) => (c.index === 1 ? { ...c, hidden: true } : c));
  // the data channel is hidden: the decoded band stays, at the end of the group
  assert.deepEqual(shape(layoutBlocks(one, [i2c]))[0], 'group I2C: channel CH0: SCL | band I2C');
});

test('a second decoder on the same wires joins the group and names its band', () => {
  const eeprom = { id: 'ee-1', config: { name: 'EEPROM', roles: { scl: 0, sda: 1 } }, lanes: [1], channels: [0, 1] };
  const [g] = layoutBlocks(channels, [i2c, eeprom]);
  assert.equal(g.title, 'I2C + EEPROM');
  assert.deepEqual(g.lines.map((l) => l.label), ['CH0: SCL', 'CH1: SDA', 'SDA', 'EEPROM']);
});

test('a decoder that reads another one shares its group, with its band under the same channels', () => {
  const eeprom = { id: 'ee-1', config: { name: 'I2C EEPROM', roles: {}, input: 'i2c-1' }, lanes: [1], channels: [0, 1] };
  const [g, ...rest] = layoutBlocks(channels.slice(0, 2), [eeprom, i2c]);
  assert.equal(g.title, 'I2C + I2C EEPROM');
  assert.equal(g.note, 'SCL on 0, SDA on 1');
  assert.deepEqual(g.lines.map((l) => l.label), ['CH0: SCL', 'CH1: SDA', 'I2C EEPROM', 'SDA']);
  assert.deepEqual(rest, []);
  // with the data channel hidden its band stays in the group
  const hidden = [ch(0), ch(1, { hidden: true })];
  assert.deepEqual(shape(layoutBlocks(hidden, [i2c, eeprom])), ['group I2C + I2C EEPROM: channel CH0: SCL | band I2C | band I2C EEPROM']);
});

test('virtual analog channels come last, with their own height when they have one', () => {
  const blocks = layoutBlocks(channels.slice(0, 1), [], [{ id: 'a1', config: { name: 'Duty' } }, { id: 'a2', config: { name: 'Speed', height: 200 } }]);
  assert.deepEqual(shape(blocks), ['solo: channel CH0', 'solo: analog Duty', 'solo: analog Speed']);
  assert.equal(blocks[1].h, SIZES.analog);
  assert.equal(blocks[2].h, 200);
});

test('a tag shows the number with the name or role; the palette repeats after eight', () => {
  assert.equal(tagOf(ch(3), null), 'CH3');
  assert.equal(tagOf(ch(3), 'MOSI'), 'CH3: MOSI');
  assert.equal(tagOf(ch(3, { name: 'reset' }), 'MOSI'), 'CH3: reset');
  const many = [0, 8, 9].map((i) => ch(i));
  assert.deepEqual(layoutBlocks(many, []).map((b) => b.colourIndex), [0, 0, 1]);
  assert.equal(rolesNote({ id: 's', config: { name: 'SPI', roles: { mosi: 6, clk: 3, cs: null } }, lanes: [], channels: [3, 6] }), 'CLK on 3, MOSI on 6');
});

test('channels grow to fill the room, within their limits', () => {
  const two = channels.slice(0, 2);
  assert.equal(fitChannel(two, [], [], 100), CHANNEL_MIN);
  assert.equal(fitChannel(two, [], [], 5000), CHANNEL_MAX);
  // 2 channels and 3 gaps in 161 px: 70 px each
  assert.equal(fitChannel(two, [], [], 2 * 70 + 3 * SIZES.gap), 70);
  assert.equal(fitChannel([], [], [], 500), CHANNEL_MIN);
});

test('SPI: the data sits under MOSI and MISO, each band knows its channel and has its colour', () => {
  const spi = { id: 'spi-1', config: { name: 'SPI', roles: { clk: 3, miso: 4, cs: 5, mosi: 6 } }, lanes: [4, 6], channels: [3, 5, 6, 4] };
  const wires = [0, 3, 4, 5, 6].map((i) => ch(i, i === 4 ? { colour: '#ff0000' } : {}));
  const blocks = layoutBlocks(wires, [spi]);
  assert.deepEqual(shape(blocks), ['group SPI: channel CH3: CLK | channel CH5: CS | channel CH6: MOSI | band MOSI | channel CH4: MISO | band MISO', 'solo: channel CH0']);
  const miso = blocks[0].lines.at(-1);
  assert.equal(miso.lane, 4);
  assert.equal(miso.colour, '#ff0000');
  // the group takes the colour of its first channel
  assert.equal(blocks[0].colourIndex, 3);
});

test('a decoder on no channel of the capture comes after the channels; a hidden data channel leaves all frames in one band', () => {
  const gone = { id: 'x', config: { name: 'Elsewhere', roles: { data: 42 } }, lanes: [42] };
  assert.deepEqual(shape(layoutBlocks(channels.slice(0, 1), [gone])), ['solo: channel CH0', 'solo: band Elsewhere']);
  const named = channels.map((c) => (c.index === 0 ? { ...c, name: 'clock' } : c.index === 1 ? { ...c, hidden: true } : c));
  const [g] = layoutBlocks(named, [i2c]);
  assert.deepEqual(g.lines.map((l) => l.label), ['CH0: clock', 'I2C']);
  assert.equal(g.lines[1].lane, null);
});

test('a decoder without data channels (PWM) has one band, at the end of its group', () => {
  const pwm = { id: 'p', config: { name: 'PWM', roles: { signal: 0 } }, lanes: [] };
  assert.deepEqual(shape(layoutBlocks(channels.slice(0, 1), [pwm])), ['group PWM: channel CH0: SIGNAL | band PWM']);
});

test('a virtual analog row keeps a height within the limits, by pointer or by key', async () => {
  const { ANALOG_MAX, ANALOG_MIN, analogHeight, analogHeightForKey } = await import('../src/renderer/src/blocks.ts');
  assert.equal(analogHeight(10), ANALOG_MIN);
  assert.equal(analogHeight(123.6), 124);
  assert.equal(analogHeight(5000), ANALOG_MAX);
  assert.equal(analogHeightForKey(160, 'ArrowDown', false), 168);
  assert.equal(analogHeightForKey(160, 'ArrowUp', true), 128);
  assert.equal(analogHeightForKey(44, 'ArrowUp', false), ANALOG_MIN);
  assert.equal(analogHeightForKey(160, 'Home', false), ANALOG_MIN);
  assert.equal(analogHeightForKey(160, 'End', false), ANALOG_MAX);
  assert.equal(analogHeightForKey(160, 'a', false), null);
});

test('channels grouped by hand sit together under the name, where the first of them is', () => {
  const grouped = [ch(0), ch(1, { group: 'Address' }), ch(2), ch(3, { group: 'Address' }), ch(4, { group: 'Address', hidden: true })];
  const blocks = layoutBlocks(grouped, []);
  assert.deepEqual(shape(blocks), ['solo: channel CH0', 'group Address: channel CH1 | channel CH3', 'solo: channel CH2']);
  assert.equal(blocks[1].note, '3 channels, 1 hidden');
  assert.equal(blocks[1].h, SIZES.header + 2 * SIZES.channel);
  // a group with every channel hidden takes no room
  assert.deepEqual(shape(layoutBlocks([ch(0), ch(1, { group: 'G', hidden: true })], [])), ['solo: channel CH0']);
});

test('a channel a decoder reads stays with the decoder, whatever group it was given', () => {
  const grouped = [ch(0, { group: 'Mine' }), ch(1), ch(2, { group: 'Mine' }), ch(3), ch(4)];
  const blocks = layoutBlocks(grouped, [i2c]);
  assert.deepEqual(shape(blocks).slice(0, 2), ['group I2C: channel CH0: SCL | channel CH1: SDA | band SDA', 'group Mine: channel CH2']);
  assert.equal(blocks[1].note, '1 channel');
});

test('a decoder with a packet line gets it once, under the last of its data lines', () => {
  const spi = { id: 'spi-1', config: { name: 'SPI', roles: { clk: 3, miso: 4, cs: 5, mosi: 6 }, packetLine: true }, lanes: [4, 6], channels: [3, 5, 6, 4] };
  const blocks = layoutBlocks([3, 4, 5, 6].map((i) => ch(i)), [spi]);
  assert.deepEqual(shape(blocks), ['group SPI: channel CH3: CLK | channel CH5: CS | channel CH6: MOSI | band MOSI | channel CH4: MISO | band MISO | band Packets']);
  const line = blocks[0].lines.at(-1);
  assert.equal(line.packets, true);
  assert.equal(line.lane, null);
  assert.equal(line.h, SIZES.band);
  // with its data channel hidden the one line at the end of the group is followed by it
  const hidden = layoutBlocks([ch(0), ch(1, { hidden: true })], [{ ...i2c, config: { ...i2c.config, packetLine: true } }]);
  assert.deepEqual(shape(hidden), ['group I2C: channel CH0: SCL | band I2C | band I2C packets']);
  // a second decoder on the same wires names its packet line
  const flash = { id: 'f', config: { name: 'Flash', roles: { sda: 1 }, packetLine: true }, lanes: [1], channels: [1] };
  assert.deepEqual(shape(layoutBlocks(channels.slice(0, 2), [i2c, flash])), ['group I2C + Flash: channel CH0: SCL | channel CH1: SDA | band SDA | band Flash | band Flash packets']);
});

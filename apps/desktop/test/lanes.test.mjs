// Channels grouped by decoder, and a packet's data frames as one string.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { groupChannels, runs, joinRun, roleOf } from '../src/renderer/src/lanes.ts';

const ch = (index, extra = {}) => ({ index, name: `CH${index}`, hidden: false, ...extra });
const channels = [0, 1, 2, 3, 4, 5, 6].map((i) => ch(i));
const spi = { id: 'spi-1', config: { name: 'SPI mode 1', roles: { clk: 3, miso: 4, cs: 5, mosi: 6 }, dataFormat: 'hex' }, lanes: [4, 6], channels: [3, 5, 6, 4] };
const i2c = { id: 'i2c-1', config: { name: 'I2C', roles: { scl: 1, sda: 2 } }, lanes: [2] };

test("a decoder's channels are grouped together, in the capture's channel order", () => {
  const g = groupChannels(channels, [spi, i2c]);
  assert.deepEqual(
    g.groups.map((x) => [x.decoder.id, x.channels.map((c) => c.index)]),
    [
      ['i2c-1', [1, 2]],
      ['spi-1', [3, 5, 6, 4]],
    ],
  );
  assert.deepEqual(
    g.other.map((c) => c.index),
    [0],
  );
  assert.deepEqual(g.loose, []);
});

test('a second decoder on the same wires joins the first one’s group; one on no channel is loose', () => {
  const uart9600 = { id: 'u1', config: { name: 'UART 9600', roles: { data: 0 } }, lanes: [0] };
  const uart115 = { id: 'u2', config: { name: 'UART 115200', roles: { data: 0 } }, lanes: [0] };
  const gone = { id: 'x', config: { name: 'Elsewhere', roles: { data: 42, unused: null } }, lanes: [42] };
  const g = groupChannels(channels, [uart9600, uart115, gone]);
  assert.equal(g.groups.length, 1);
  assert.deepEqual(
    g.groups[0].extra.map((d) => d.id),
    ['u2'],
  );
  assert.deepEqual(
    g.loose.map((d) => d.id),
    ['x'],
  );
});

test('a decoder that reads another decoder is in that decoder’s group, whatever the order', () => {
  const flash = { id: 'flash-1', config: { name: 'SPI flash', roles: {}, input: 'spi-1' }, lanes: [4, 6], channels: [3, 5, 6, 4] };
  const onFlash = { id: 'top-1', config: { name: 'Top', roles: {}, input: 'flash-1' }, lanes: [] };
  const eeprom = { id: 'ee-1', config: { name: 'EEPROM', roles: {}, input: 'i2c-1' }, lanes: [2] };
  const g = groupChannels(channels, [onFlash, flash, eeprom, spi, i2c]);
  assert.deepEqual(
    g.groups.map((x) => [x.decoder.id, x.extra.map((d) => d.id)]),
    [
      ['i2c-1', ['ee-1']],
      ['spi-1', ['flash-1', 'top-1']],
    ],
  );
  assert.deepEqual(g.loose, []);
});

test('a decoder that reads one on no channel, or one that is not there, is loose', () => {
  const gone = { id: 'x', config: { name: 'Elsewhere', roles: { data: 42 } }, lanes: [42] };
  const onGone = { id: 'y', config: { name: 'On elsewhere', roles: {}, input: 'x' }, lanes: [] };
  const orphan = { id: 'z', config: { name: 'Orphan', roles: {}, input: 'nothing' }, lanes: [] };
  const g = groupChannels(channels, [gone, onGone, orphan, i2c]);
  assert.deepEqual(
    g.loose.map((d) => d.id),
    ['x', 'y', 'z'],
  );
  assert.deepEqual(g.groups[0].extra, []);
});

test('roles are written as on the wire', () => {
  assert.equal(roleOf(spi, 6), 'MOSI');
  assert.equal(roleOf(spi, 0), null);
});

test('data frames next to each other in one packet on one channel form one run', () => {
  const f = (start, packet, lane, text = 'x') => ({ start, end: start + 10, packet, lane, text });
  const r = runs([f(20, 1, 6), f(0, 1, 6), f(10, 1, 6), f(40, 2, 6), f(0, 1, 4), f(50, 2, 6, null)]);
  assert.deepEqual(
    r.map((run) => run.map((x) => `${x.lane}@${x.start}`)),
    [['4@0'], ['6@0', '6@10', '6@20'], ['6@40']],
  );
  assert.deepEqual(runs([]), []);
});

test('a run is one string: ASCII together, the other formats spaced', () => {
  assert.equal(joinRun(['O', 'K', '\\r', '\\n'], 'ascii'), 'OK\\r\\n');
  assert.equal(joinRun(['4F', '4B'], 'hex'), '4F 4B');
  assert.equal(joinRun(['79'], 'decimal'), '79');
});

test("a group follows the protocol's role order, whatever wires the signals are on", () => {
  // wired MISO, CS, CLK, MOSI on CH0 to CH3: shown CLK, CS, MOSI, MISO
  const wired = { id: 's', config: { name: 'SPI', roles: { miso: 0, cs: 1, clk: 2, mosi: 3 } }, lanes: [0, 3], channels: [2, 1, 3, 0] };
  const g = groupChannels(channels.slice(0, 4), [wired]);
  assert.deepEqual(
    g.groups[0].channels.map((c) => roleOf(wired, c.index)),
    ['CLK', 'CS', 'MOSI', 'MISO'],
  );
  // an engine that does not say (older) keeps the capture's order
  const unordered = { ...wired, channels: undefined };
  assert.deepEqual(
    groupChannels(channels.slice(0, 4), [unordered]).groups[0].channels.map((c) => c.index),
    [0, 1, 2, 3],
  );
  // groups are still placed by where their channels are in the capture
  const uart = { id: 'u', config: { name: 'UART', roles: { data: 5 } }, lanes: [5], channels: [5] };
  const late = { ...wired, config: { ...wired.config, roles: { miso: 6, cs: 1, clk: 2, mosi: 3 } }, channels: [2, 1, 3, 6] };
  assert.deepEqual(
    groupChannels(channels, [uart, late]).groups.map((x) => x.decoder.id),
    ['s', 'u'],
  );
});

test('a channel is put into a group, moved to another and taken out again', async () => {
  const { regroup } = await import('../src/renderer/src/lanes.ts');
  const c = (index, group) => ({ index, name: `CH${index}`, hidden: false, group });
  const channels = [c(0, 'A'), c(1, 'A'), c(2, null), c(3, 'B')];
  // into a new group, and into one that exists: the group is given with all its channels
  assert.deepEqual(regroup(channels, 2, ' Data '), { group: 'Data', channels: [2] });
  assert.deepEqual(regroup(channels, 2, 'A'), { group: 'A', channels: [0, 1, 2] });
  assert.deepEqual(regroup(channels, 3, 'A'), { group: 'A', channels: [0, 1, 3] });
  // out of its group; the last one out removes the group
  assert.deepEqual(regroup(channels, 0, ''), { group: 'A', channels: [1] });
  assert.deepEqual(regroup(channels, 3, ''), { group: 'B', channels: [] });
  // nothing changes
  assert.equal(regroup(channels, 0, 'A'), null);
  assert.equal(regroup(channels, 2, '  '), null);
  assert.equal(regroup(channels, 9, 'A'), null);
});

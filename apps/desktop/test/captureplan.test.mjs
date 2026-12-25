// Planning a capture from one or several devices (the "Capture live" dialog): shared rates, first
// choices, sample counts, and problems explained before anything starts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { offeredRates, offeredCaps, withOfferedRate, MIN_OFFERED_RATE_HZ, captureToReplace, untilStoppedLimit, untilStoppedText, MOST_SAMPLES, longTime, mostSamples, mostChannels, rateNote, lengthFor, UNTIL_STOPPED_SECONDS, channelLabel, commonRates, configFor, defaultChoice, guessShared, problems, samplesFor, titleFor, togetherIssues, togetherProblems, captureSteps, currentStep, shortModel, togetherTitle } from '../src/renderer/src/captureplan.ts';
import { rate } from '../src/renderer/src/format.ts';

const vla = {
  channels: [0, 1, 2],
  channelNames: ['TX', 'CH1', 'SCL'],
  ratesHz: [4e6, 10e6, 25e6],
  limits: [],
  maxSamples: null,
  modes: ['stream'],
  threshold: null,
};
const dla = {
  channels: [0, 1, 2, 3, 4, 5, 6, 7],
  channelNames: [],
  ratesHz: [1e6, 10e6, 25e6, 100e6],
  limits: [
    { maxChannels: 4, maxRateHz: 100e6 },
    { maxChannels: 8, maxRateHz: 25e6 },
  ],
  maxSamples: 1_000_000,
  modes: ['buffer', 'stream'],
  threshold: [-5, 5, 0.1],
  triggerLevels: 16,
};
const seconds = (s) => ({ untilStopped: false, seconds: s });

test('devices share the rates each of them offers', () => {
  assert.deepEqual(commonRates([vla, dla]), [10e6, 25e6]);
  assert.deepEqual(commonRates([vla]), [4e6, 10e6, 25e6]);
  assert.deepEqual(commonRates([vla, { ...dla, ratesHz: [1e6] }]), [], 'no rate in common');
  assert.deepEqual(commonRates([]), []);
});

test('channels show the names their device gives them', () => {
  assert.equal(channelLabel(vla, 0), 'CH0 TX');
  assert.equal(channelLabel(vla, 1), 'CH1', 'a name that only repeats the number is left out');
  assert.equal(channelLabel(dla, 5), 'CH5', 'a device that names none');
});

test('a first choice takes every channel, a streaming device its lowest rate, a buffer its fastest allowed', () => {
  const v = defaultChoice(vla, 'Virtual analyser: Bench');
  assert.deepEqual([v.channels, v.rateHz, v.mode, v.title], [[0, 1, 2], 4e6, 'stream', 'Live: Bench']);
  const b = defaultChoice({ ...dla, modes: ['buffer'] }, 'DLA-16 Plus');
  assert.deepEqual([b.channels.length, b.rateHz, b.mode, b.title], [8, 25e6, 'buffer', 'Live: DLA-16 Plus']);
  assert.equal(titleFor('Virtual analyser: Second bench'), 'Live: Second bench');
});

test('the length comes to samples per channel; until stopped is what the device holds or the engine ceiling', () => {
  assert.equal(samplesFor(vla, 4e6, seconds(2.5)), 10_000_000);
  assert.equal(samplesFor(vla, 4e6, seconds(1e-9)), 1, 'never zero');
  assert.equal(samplesFor(vla, 4e6, { untilStopped: true, seconds: 0 }), MOST_SAMPLES, 'no device limit: the engine\'s ceiling, not a day');
  assert.equal(samplesFor(dla, 1e6, { untilStopped: true, seconds: 0 }), 1_000_000);
});

test('a good choice has no problems and becomes the configuration the engine takes', () => {
  const c = { ...defaultChoice(vla, 'Virtual analyser: Bench'), channels: [2, 0] };
  assert.deepEqual(problems(vla, c, seconds(1), rate), []);
  assert.deepEqual(configFor(vla, c, seconds(1)), { channels: [0, 2], sampleRateHz: 4e6, samples: 4e6, mode: 'stream' });
  const t = { ...defaultChoice(dla, 'DLA'), channels: [0], rateHz: 1e6, thresholdVolts: 1.6 };
  assert.equal(configFor(dla, t, seconds(0.5)).thresholdVolts, 1.6);
});

test('a trigger becomes its levels, and a Buffer trigger its position', () => {
  const level = { conditions: [{ channel: 1, kind: 'falling' }], count: 2, continuous: true };
  const choice = { channels: [0, 1], rateHz: 10e6, mode: 'stream', thresholdVolts: null, trigger: { levels: [level], positionPercent: 30 }, title: 'Live: x' };
  assert.deepEqual(configFor(dla, choice, seconds(1)).trigger, { levels: [level] }, 'a stream starts at its trigger');
  assert.deepEqual(configFor(dla, { ...choice, mode: 'buffer' }, seconds(1)).trigger, { levels: [level], positionPercent: 30 });
  assert.equal(configFor(dla, { ...choice, trigger: null }, seconds(1)).trigger, undefined);
});

test('a rate limit applies to its mode', () => {
  const both = {
    ...vla,
    channels: Array.from({ length: 32 }, (_, i) => i),
    ratesHz: [1e6, 10e6, 50e6, 100e6, 250e6],
    modes: ['buffer', 'stream'],
    limits: [
      { maxChannels: 32, maxRateHz: 250e6, modes: ['buffer'] },
      { maxChannels: 32, maxRateHz: 50e6, modes: ['stream'] },
    ],
  };
  const choice = (mode) => ({ channels: both.channels, rateHz: 100e6, mode, thresholdVolts: null, title: 'x' });
  assert.deepEqual(problems(both, choice('buffer'), seconds(0.01), rate), []);
  const stream = problems(both, choice('stream'), seconds(1), rate);
  assert.equal(stream.length, 1);
  assert.match(stream[0], /not available with 32 channels/);
});

test('problems are explained, one sentence each', () => {
  const base = { channels: [0, 1], rateHz: 10e6, mode: 'stream', thresholdVolts: null, title: 'Live: x' };
  const say = (caps, c, len = seconds(1)) => problems(caps, { ...base, ...c }, len, rate);
  assert.deepEqual(say(vla, { channels: [] }), ['Choose at least one channel.']);
  assert.deepEqual(say(vla, { title: '  ' }), ['Give the capture a name.']);
  assert.deepEqual(say(vla, {}, seconds(0)), ['Choose a length above zero seconds.']);
  assert.match(say(vla, { rateHz: 1e6 })[0], /^1 MS\/s is not a rate this device offers; it offers 4 MS\/s, 10 MS\/s, 25 MS\/s\.$/);
  assert.match(say(dla, { channels: [0, 1, 2, 3, 4], rateHz: 100e6 }, seconds(0.001))[0], /100 MS\/s is not available with 5 channels; the most is 25 MS\/s/);
  assert.deepEqual(say(dla, { channels: [0, 1, 2, 3], rateHz: 100e6, mode: 'buffer' }, seconds(0.001)), [], 'four channels may go faster');
  assert.match(say(dla, { rateHz: 1e6 }, seconds(2))[0], /holds at most 1,000,000 samples per channel, 1 s at this rate/);
  assert.deepEqual(say(dla, { rateHz: 1e6 }, { untilStopped: true, seconds: 0 }), [], 'until stopped fills the device');
  assert.deepEqual(say(vla, { mode: 'buffer' }), ['This device cannot capture in that mode.']);
  assert.deepEqual(say(vla, { thresholdVolts: 1 }), ['This device has no adjustable threshold.']);
  assert.deepEqual(say(dla, { thresholdVolts: 9, rateHz: 1e6, mode: 'buffer' }, seconds(0.5)), ['The threshold must be between -5 V and 5 V.']);
});

test('devices in one capture: a shared line is found by name, and what is missing is explained', () => {
  const a = { ...vla, channels: [0, 1, 10], channelNames: ['TX', 'CLK', 'SYNC'] };
  const b = { ...vla, channels: [0, 1, 7], channelNames: ['RX', 'CLK', 'SYNC'] };
  assert.deepEqual(guessShared([a, b]), [10, 7], 'a sync line before another clock');
  assert.deepEqual(guessShared([a, { ...b, channelNames: ['RX', 'CLK', 'X'] }]), [1, 1]);
  assert.equal(guessShared([a, dla]), null, 'nothing named alike');
  assert.equal(guessShared([a]), null, 'one device needs no lining up');
  assert.equal(togetherTitle(['Virtual analyser: Bench', 'Virtual analyser: Second']), 'Live: Bench + Second');

  const choice = (caps, channels) => ({ ...defaultChoice(caps, 'x'), channels });
  const both = [
    { model: 'Bench', caps: a, choice: choice(a, [0, 10]) },
    { model: 'Second', caps: b, choice: choice(b, [0]) },
  ];
  assert.deepEqual(togetherProblems(both, null, channelLabel), []);
  assert.deepEqual(togetherProblems(both, [10, 7], channelLabel), ['Second: capture CH7 SYNC too; the capture is lined up by it.']);
  assert.deepEqual(togetherProblems(both, [10, 99], channelLabel), ['Choose the channel of Second that sees the shared signal.']);
  const apart = [both[0], { model: 'DLA', caps: { ...dla, ratesHz: [1e6] }, choice: choice(dla, [0]) }];
  assert.match(togetherProblems(apart, null, channelLabel)[0], /share no sample rate, so they cannot be one capture/);
});

test('a problem with one capture says which device it is about, when it is about one', () => {
  const pick = (channels) => ({ ...defaultChoice(vla, 'Bench'), channels });
  const both = [
    { model: 'Bench', caps: vla, choice: pick([0, 2]) },
    { model: 'Second', caps: vla, choice: pick([0]) },
  ];
  assert.deepEqual(togetherIssues(both, [2, 2], channelLabel), [{ text: 'Second: capture CH2 SCL too; the capture is lined up by it.', topic: 'signal', device: 1 }]);
  const unchosen = togetherIssues(both, [2, 99], channelLabel)[0];
  assert.equal(unchosen.device, null, 'choosing the shared signal belongs to lining up, not a device');
  assert.equal(unchosen.topic, 'signal');
  const apart = [both[0], { model: 'DLA', caps: { ...dla, ratesHz: [1e6] }, choice: { ...defaultChoice(dla, 'DLA'), channels: [0] } }];
  assert.equal(togetherIssues(apart, null, channelLabel)[0].topic, 'rate');
});

test('the dialog has a step per chosen device, between how to capture and the start', () => {
  assert.deepEqual(
    captureSteps([]).map((s) => s.id),
    ['devices'],
    'nothing chosen: only the devices',
  );
  const one = captureSteps([{ id: 'vla/a', model: 'Virtual analyser: Bench' }]);
  assert.deepEqual(one.map((s) => s.id), ['devices', 'capture', 'device:vla/a', 'review']);
  assert.deepEqual(one.map((s) => s.label), ['Devices', 'Capture', 'Bench', 'Check and start']);
  const two = captureSteps([
    { id: 'vla/a', model: 'Virtual analyser: Bench' },
    { id: 'vla/b', model: 'Virtual analyser: Bench' },
    { id: 'usb/1', model: 'DLA-16 Plus' },
  ]);
  assert.deepEqual(two.map((s) => s.label), ['Devices', 'Capture', 'Bench 1', 'Bench 2', 'DLA-16 Plus', 'Check and start'], 'the same model twice is numbered');
  assert.equal(shortModel('DLA-16 Plus'), 'DLA-16 Plus');
});

test('lining up is a step only when several devices go into one capture', () => {
  const two = [
    { id: 'vla/a', model: 'Virtual analyser: Bench' },
    { id: 'vla/b', model: 'Virtual analyser: Second' },
  ];
  assert.deepEqual(captureSteps(two, { lineUp: true }).map((s) => s.id), ['devices', 'capture', 'lineup', 'device:vla/a', 'device:vla/b', 'review']);
  assert.ok(!captureSteps(two).some((s) => s.id === 'lineup'), 'each into its own tab: nothing to line up');
  assert.ok(!captureSteps(two.slice(0, 1), { lineUp: true }).some((s) => s.id === 'lineup'), 'one device: nothing to line up');
});

test('a step that went away (its device was unpicked) falls back to the first', () => {
  const steps = captureSteps([{ id: 'vla/a', model: 'Bench' }]);
  assert.equal(currentStep(steps, 'review'), 3);
  assert.equal(currentStep(steps, 'device:vla/gone'), 0);
  assert.equal(currentStep(captureSteps([]), 'capture'), 0);
});

test('a trigger level needs conditions and a count', () => {
  const base = { channels: [0, 1], rateHz: 10e6, mode: 'stream', thresholdVolts: null, title: 'Live: x' };
  const t = (levels, positionPercent) => problems(dla, { ...base, rateHz: 1e6, trigger: { levels, positionPercent } }, seconds(0.5), rate);
  assert.deepEqual(t([{ conditions: [], count: 1, continuous: false }]), ['Each trigger level needs at least one condition.']);
  const times = (count) => t([{ conditions: [{ channel: 0, kind: 'low' }], count, continuous: false }]);
  // the count is one byte in the device: 1 to 255, whole
  for (const count of [0, 256, 2.5]) assert.deepEqual(times(count), ['A trigger step happens a whole number of times, from 1 to 255.'], String(count));
  for (const count of [1, 255]) assert.deepEqual(times(count), [], String(count));
  assert.deepEqual(t([{ conditions: [{ channel: 0, kind: 'low' }], count: 1, continuous: false }]), []);
  assert.deepEqual(t([]), ['Add at least one trigger level.']);
  const one = [{ conditions: [{ channel: 0, kind: 'low' }], count: 1, continuous: false }];
  assert.deepEqual(t(one, 100), ['The trigger position must be above 0 % and below 100 %.']);
  assert.deepEqual(t(Array(17).fill(one[0])), ["This device's trigger has at most 16 levels; this one has 17."]);
  const oneLevel = { ...dla, triggerLevels: 1 };
  assert.deepEqual(problems(oneLevel, { ...base, rateHz: 1e6, trigger: { levels: [one[0], one[0]] } }, seconds(0.5), rate), [
    "This device's trigger has at most 1 level; this one has 2.",
  ]);
  assert.deepEqual(problems(vla, { ...base, trigger: { levels: one } }, seconds(1), rate), [
    'This device has no hardware trigger; capture without one and search the capture instead.',
  ]);
});

test('a short stream is fine', () => {
  const base = { channels: [0, 1], rateHz: 10e6, mode: 'stream', thresholdVolts: null, trigger: null, title: 'Live: x' };
  assert.deepEqual(problems(vla, base, seconds(0.001), rate), []);
});

// the DLA-32 Plus: no buffer depth in its capabilities, but a 40-bit sample count
const counted = { ...dla, maxSamples: 2 ** 40 - 1 };

test('until stopped never asks a device for more than it counts', () => {
  // a day at 20 MS/s would be 1.7e12 samples, more than 2^40 - 1: the device refused that
  assert.equal(samplesFor(counted, 20e6, { untilStopped: true, seconds: 0 }), 2 ** 40 - 1);
  assert.ok(20e6 * UNTIL_STOPPED_SECONDS > 2 ** 40 - 1);
  assert.deepEqual(problems(counted, { mode: 'stream', rateHz: 25e6, channels: [0], thresholdVolts: null, trigger: null, title: 'Live: x' }, { untilStopped: true, seconds: 0 }, rate), []);
});

test('the count ends a capture until stopped only at high rates, and then it is said how soon', () => {
  // at 1 MS/s the count lasts twelve days: the person stops it first
  assert.equal(untilStoppedLimit(counted, 1e6), null);
  const at100 = untilStoppedLimit(counted, 100e6);
  assert.ok(Math.abs(at100 - 10995.1) < 0.1);
  assert.equal(longTime(at100), '3 h 3 min');
  // a device without a limit is stopped by the person only
  assert.equal(untilStoppedLimit({ ...dla, maxSamples: null }, 100e6), null);
});

test('a long time is written as people say it', () => {
  assert.equal(longTime(90), '90 s');
  assert.equal(longTime(45 * 60), '45 min');
  assert.equal(longTime(2 * 3600), '2 h');
  assert.equal(longTime(3 * 3600 + 3 * 60 + 15), '3 h 3 min');
});

// the DLA's buffer: one memory shared by the channel slots, so more channels hold fewer samples
const shared = {
  ...dla,
  ratesHz: [1e6, 10e6, 100e6],
  maxSamples: 2 ** 40 - 1,
  limits: [
    { maxChannels: 1, maxRateHz: 100e6, modes: ['buffer'], maxSamples: 2 ** 32 },
    { maxChannels: 8, maxRateHz: 100e6, modes: ['buffer'], maxSamples: 2 ** 29 },
    { maxChannels: 8, maxRateHz: 100e6, modes: ['stream'] },
  ],
};

test('how much a buffer holds depends on the channels; a stream is limited by the count alone', () => {
  assert.deepEqual(mostSamples(shared, 1, 'buffer'), { samples: 2 ** 32, byChannels: true });
  assert.deepEqual(mostSamples(shared, 2, 'buffer'), { samples: 2 ** 29, byChannels: true });
  assert.deepEqual(mostSamples(shared, 8, 'buffer'), { samples: 2 ** 29, byChannels: true });
  assert.deepEqual(mostSamples(shared, 8, 'stream'), { samples: 2 ** 40 - 1, byChannels: false });
  // no channel chosen yet: as for one
  assert.deepEqual(mostSamples(shared, 0, 'buffer'), { samples: 2 ** 32, byChannels: true });
  assert.equal(mostSamples({ ...shared, maxSamples: null, limits: [] }, 4, 'buffer'), null);
  // the device's own limit wins where it is the smaller one
  assert.deepEqual(mostSamples({ ...shared, maxSamples: 1000 }, 1, 'buffer'), { samples: 1000, byChannels: false });
});

test('a buffer capture too long for its channels is refused with what would fit', () => {
  const choice = (channels, mode = 'buffer') => ({ mode, rateHz: 100e6, channels, thresholdVolts: null, trigger: null, title: 'Live: x' });
  const len = { untilStopped: false, seconds: 10 };
  // ten seconds at 100 MS/s are 1e9 samples: one channel holds them, two do not
  assert.deepEqual(problems(shared, choice([0]), len, rate), []);
  assert.deepEqual(problems(shared, choice([0, 1]), len, rate), [
    'With 2 channels this device holds at most 536,870,912 samples per channel, 5.369 s at this rate. Choose a shorter length, a lower rate or fewer channels, or Stream.',
  ]);
  assert.deepEqual(problems(shared, choice([0, 1], 'stream'), len, rate), []);
});

test('only a stream runs until it is stopped: a buffer keeps its duration', () => {
  const until = { untilStopped: true, seconds: 0.5 };
  assert.deepEqual(lengthFor('stream', until), until);
  assert.deepEqual(lengthFor('buffer', until), { untilStopped: false, seconds: 0.5 });
  const timed = { untilStopped: false, seconds: 2 };
  assert.equal(lengthFor('buffer', timed), timed);
  // so a buffer capture never asks for the whole count
  assert.equal(samplesFor(shared, 1e6, lengthFor('buffer', until)), 500_000);
});

test('a new capture replaces only an unsaved, finished capture from an analyser, and only when asked to', () => {
  const live = { id: 'c1', source: { kind: 'device' }, path: null, state: 'complete' };
  assert.equal(captureToReplace('replace', live), 'c1');
  assert.equal(captureToReplace('replace', { ...live, state: 'aborted' }), 'c1', 'a capture that was stopped');
  assert.equal(captureToReplace('tab', live), null, 'the usual: every capture its own tab');
  assert.equal(captureToReplace('replace', undefined), null, 'the start screen is in front');
  assert.equal(captureToReplace('replace', { ...live, path: 'C:/kept.lacap' }), null, 'saved to a file: kept');
  assert.equal(captureToReplace('replace', { ...live, source: { kind: 'file' }, path: 'a.demo' }), null, 'an opened file');
  assert.equal(captureToReplace('replace', { ...live, source: { kind: 'synthetic' } }), null);
  assert.equal(captureToReplace('replace', { ...live, state: 'capturing' }), null, 'still running, on another analyser');
});

test('the window offers nothing below 50 MS/s, and keeps every rate of a device that has nothing faster', () => {
  assert.equal(MIN_OFFERED_RATE_HZ, 50e6);
  assert.deepEqual(offeredRates([1e6, 4e6, 25e6, 40e6, 50e6, 100e6, 1e9]), [50e6, 100e6, 1e9]);
  assert.deepEqual(offeredRates([1e6, 10e6, 25e6]), [1e6, 10e6, 25e6], 'a device with only slow rates stays usable');
  assert.deepEqual(offeredRates([49_999_999, 50e6]), [50e6]);
  assert.deepEqual(offeredRates([]), []);
  const caps = { ...dla, ratesHz: [1e6, 50e6, 100e6] };
  assert.deepEqual(offeredCaps(caps).ratesHz, [50e6, 100e6]);
  assert.deepEqual({ ...offeredCaps(caps), ratesHz: caps.ratesHz }, caps, 'only the rates change');
  const fast = { ...dla, ratesHz: [100e6, 250e6] };
  assert.equal(offeredCaps(fast), fast, 'nothing to cut: the same object');
  assert.equal(offeredCaps({ ...dla, ratesHz: [1e6] }).ratesHz.length, 1);
});

test('a remembered rate that is no longer offered falls back to the lowest one offered, without a message', () => {
  const caps = offeredCaps({ ...dla, ratesHz: [1e6, 10e6, 50e6, 100e6, 250e6] });
  const old = { channels: [0, 1], rateHz: 1e6, mode: 'stream', thresholdVolts: 1.6, trigger: null, title: 'Live: x' };
  const back = withOfferedRate(old, caps);
  assert.equal(back.rateHz, 50e6);
  assert.deepEqual({ ...back, rateHz: old.rateHz }, old, 'everything else is kept');
  const kept = { ...old, rateHz: 100e6 };
  assert.equal(withOfferedRate(kept, caps), kept, 'an offered rate stays');
  assert.deepEqual(problems(caps, back, { untilStopped: false, seconds: 0.1 }, rate).filter((p) => /not a rate/.test(p)), []);
});

test('a first choice for a stream is the lowest offered rate the connection keeps up with', () => {
  const caps = {
    ...dla,
    ratesHz: [50e6, 100e6, 250e6],
    modes: ['stream'],
    limits: [
      { maxChannels: 8, maxRateHz: 250e6, modes: ['stream'] },
      { maxChannels: 32, maxRateHz: 100e6, modes: ['stream'] },
    ],
    channels: Array.from({ length: 32 }, (_, i) => i),
  };
  assert.equal(defaultChoice(caps, 'DLA').rateHz, 50e6, 'the lowest offered');
  const tight = { ...caps, limits: [{ maxChannels: 32, maxRateHz: 40e6, modes: ['stream'] }] };
  assert.equal(defaultChoice(tight, 'DLA').rateHz, 50e6, 'nothing fits: still the lowest offered, and the problems say why');
});

test('the longest "until I stop it" at the lowest offered rate is hours, not days', () => {
  const counted = { ...dla, maxSamples: 2 ** 40 - 1 };
  const lowest = untilStoppedLimit(counted, 50e6);
  assert.equal(longTime(lowest), '6 h 6 min');
  assert.equal(longTime(untilStoppedLimit(counted, 100e6)), '3 h 3 min');
});

// Logica's own capture design reports no count of 2^40: the engine's store (2^53 samples) is its ceiling
const ours = { ...dla, maxSamples: 2 ** 53 - 1 };

test('the stock protocol says how far the device counts; our own path does not claim a limit', () => {
  const stock = untilStoppedText(counted, 100e6);
  assert.match(stock, /for 3 h 3 min at most: that is as far as this device counts at this rate/);
  assert.equal(untilStoppedText(ours, 100e6), 'The capture runs until you stop it.');
  assert.equal(untilStoppedText({ ...dla, maxSamples: null }, 100e6), 'The capture runs until you stop it.');
  // a day at 100 MS/s is 8.64e12 samples, over 2^40: on our path it is not what is asked for
  assert.equal(samplesFor(ours, 100e6, { untilStopped: true, seconds: 0 }), 2 ** 53 - 1);
  assert.equal(samplesFor(ours, 100e6, { untilStopped: true, seconds: 0 }), MOST_SAMPLES);
  assert.ok(Number.isSafeInteger(samplesFor(ours, 100e6, { untilStopped: true, seconds: 0 })));
  assert.equal(untilStoppedLimit(ours, 100e6), null, '2.85 years at 100 MS/s: the person stops it first');
  assert.deepEqual(problems(ours, { mode: 'stream', rateHz: 100e6, channels: [0], thresholdVolts: null, trigger: null, title: 'Live: x' }, { untilStopped: true, seconds: 0 }, rate), []);
});

// What a capture design reports: a top rate for each count of channels, any inputs
const fast = {
  ...dla,
  channels: Array.from({ length: 32 }, (_, i) => i),
  ratesHz: [1e9, 500e6, 250e6, 200e6, 125e6, 100e6, 50e6, 25e6],
  limits: [
    { maxChannels: 4, maxRateHz: 1e9 },
    { maxChannels: 8, maxRateHz: 500e6 },
    { maxChannels: 16, maxRateHz: 250e6 },
    { maxChannels: 32, maxRateHz: 125e6 },
  ],
  maxSamples: 2 ** 53 - 1,
  modes: ['stream'],
};
const choose = (channels, rateHz) => ({ mode: 'stream', rateHz, channels, thresholdVolts: null, trigger: null, title: 'Live: x' });
const forever = { untilStopped: true, seconds: 0 };

test('the rates a design reports follow the number of channels without a change in the window', () => {
  assert.deepEqual(offeredRates(fast.ratesHz), [1e9, 500e6, 250e6, 200e6, 125e6, 100e6, 50e6], 'all the fast rates stay offered');
  const ok = (channels, rateHz) => problems(fast, choose(channels, rateHz), forever, rate);
  // any four inputs, not the first four
  assert.deepEqual(ok([31, 2, 17, 9], 1e9), []);
  assert.deepEqual(ok([0, 1, 2, 3, 4], 500e6), []);
  assert.deepEqual(ok(Array.from({ length: 16 }, (_, i) => i), 250e6), []);
  assert.deepEqual(ok(Array.from({ length: 32 }, (_, i) => i), 125e6), []);
  assert.match(ok([0, 1, 2, 3, 4], 1e9)[0], /1 GS\/s is not available with 5 channels; the most is 500 MS\/s/);
  assert.match(ok(Array.from({ length: 17 }, (_, i) => i), 250e6)[0], /the most is 125 MS\/s/);
  // a first choice with every channel on is the 32-channel mode's top rate
  assert.equal(defaultChoice(fast, 'DLA-32 Plus').rateHz, 125e6);
  assert.equal(defaultChoice({ ...fast, channels: [0, 1, 2, 3], limits: [fast.limits[0]] }, 'DLA-32 Plus').rateHz, 1e9);
});

// what Logica's DLA capture design reports for its 32 inputs, and FNIRSI's firmware for its Stream
const inputs = Array.from({ length: 32 }, (_, i) => i);
const design = {
  ...dla,
  channels: inputs,
  modes: ['stream'],
  limits: [[2, 1e9], [4, 500e6], [8, 250e6], [16, 125e6], [32, 50e6]].map(([maxChannels, maxRateHz]) => ({ maxChannels, maxRateHz })),
};

test('a rate too fast for the enabled channels says how many it allows', () => {
  assert.deepEqual(
    [50e6, 100e6, 125e6, 200e6, 250e6, 500e6, 1e9].map((r) => rateNote(design, 32, r, 'stream')),
    [null, 'max 16 channels', 'max 16 channels', 'max 8 channels', 'max 8 channels', 'max 4 channels', 'max 2 channels'],
  );
  assert.equal(rateNote(design, 2, 1e9, 'stream'), null);
  assert.equal(rateNote(design, 3, 1e9, 'stream'), 'max 2 channels');
  // never more than the analyser has
  assert.equal(mostChannels({ ...design, channels: inputs.slice(0, 16) }, 50e6, 'stream'), 16);
  // no limits at all (the virtual analyser): nothing is marked
  assert.equal(rateNote(vla, 3, 25e6, 'stream'), null);
  assert.equal(mostChannels(vla, 25e6, 'stream'), 3);
});

test('one channel is singular, and a rate no channel count reaches says so without a number', () => {
  const stream = {
    ...design,
    ratesHz: [500e6, 1e9],
    limits: [
      { maxChannels: 1, maxRateHz: 500e6, modes: ['stream'] },
      { maxChannels: 32, maxRateHz: 50e6, modes: ['stream'] },
      { maxChannels: 8, maxRateHz: 1e9, modes: ['buffer'] },
    ],
  };
  assert.equal(rateNote(stream, 2, 500e6, 'stream'), 'max 1 channel');
  assert.equal(rateNote(stream, 2, 1e9, 'stream'), 'not in this mode');
  const at = (rateHz) => problems(stream, { mode: 'stream', rateHz, channels: [0, 1], thresholdVolts: null, trigger: null, title: 'x' }, { untilStopped: true, seconds: 1 }, rate);
  assert.deepEqual(at(500e6), ['500 MS/s is not available with 2 channels; the most is 50 MS/s. Choose at most 1 channel or a lower rate.']);
  assert.deepEqual(at(1e9), ['1 GS/s is not available with 2 channels; the most is 50 MS/s. Choose a lower rate.']);
});

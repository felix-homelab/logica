// When the app's own firmware is offered for an analyser, and the words of the offer and the dialog.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { BOOTLOADER_FACTS, beforeOurs, installsOurs, offerFor, replaces, shown, whileWriting } from '../src/renderer/src/firmwareoffer.ts';
import * as main from '../src/main/bundled.ts';

const release = (version, more = {}) => ({
  firmware: {
    version,
    page: 'https://github.com/x/y',
    news: '',
    models: ['FNIRSI DLA-32 Plus', 'FNIRSI DLA-16 Plus'].map((model) => ({ model, needsLogica: '0.3.1', tooOld: false, ...more })),
  },
  logica: '0.4.0',
  problem: null,
  checkedAt: 1,
});
const news = release('0.1.1');
const dla = { id: 'usb/1-2', driver: 'fnirsi-dla', model: 'FNIRSI DLA-32 Plus', firmware: '1.3', waiting: null, updatable: true, needsFirmware: false };
const on = (firmware, more = {}) => ({ ...dla, firmware, ...more });
const waits = on(null, { waiting: 'It waits.', updatable: false, needsFirmware: true });

test('an analyser with an older firmware of ours is told, on both models', () => {
  for (const model of ['FNIRSI DLA-32 Plus', 'FNIRSI DLA-16 Plus']) {
    const offer = offerFor(on('Logica 0.1.0', { model }), news);
    assert.deepEqual(offer, { is: 'offered', urgent: false, text: `Firmware 0.1.1 is available for this ${model.slice(7)}. It has 0.1.0.` });
    assert.ok(shown(offer, news, null));
  }
});

test('the same version gets no offer, and a newer one is not offered an older', () => {
  const same = offerFor(on('Logica 0.1.1'), news);
  assert.equal(same.is, 'same');
  assert.equal(shown(same, news, null), false);
  for (const own of ['0.1.2', '0.2.0', '1.0.0']) {
    const offer = offerFor(on(`Logica ${own}`), news);
    assert.equal(offer.is, 'none', own);
    assert.match(offer.text, /newer than the newest release/);
  }
  assert.equal(offerFor(on('Logica 0.1.0'), release('0.10.0')).is, 'offered');
});

test("FNIRSI's firmware is never told by itself", () => {
  const offer = offerFor(dla, news);
  assert.equal(offer.is, 'none');
  assert.equal(offer.text, "Logica's firmware 0.1.1 can replace FNIRSI's on this analyser.");
  assert.equal(shown(offer, news, null), false);
});

test('an analyser that cannot capture without firmware is told even after a dismissal', () => {
  for (const info of [waits, on('Logica 0.1.1', { needsFirmware: true, updatable: false })]) {
    const offer = offerFor(info, news);
    assert.equal(offer.is, 'offered');
    assert.ok(offer.urgent);
    assert.match(offer.text, /cannot capture without firmware\. Firmware 0\.1\.1 is available for this DLA-32 Plus\./);
    assert.ok(shown(offer, news, '0.1.1'));
  }
});

test('a dismissed version stays quiet; another one does not', () => {
  const offer = offerFor(on('Logica 0.1.0'), news);
  assert.equal(shown(offer, news, '0.1.1'), false);
  assert.equal(shown(offer, release('0.1.2'), '0.1.1'), true);
});

test('a release that needs a newer Logica says so', () => {
  const offer = offerFor(on('Logica 0.1.0'), release('0.2.0', { needsLogica: '0.5.0', tooOld: true }));
  assert.equal(offer.text, 'Firmware 0.2.0 is available for this DLA-32 Plus. It has 0.1.0. It needs Logica 0.5.0 or later; this is 0.4.0. Update Logica first.');
});

test('without a release, a package or a known model nothing is offered, and it says why', () => {
  for (const nothing of [null, { ...news, firmware: null }]) assert.match(offerFor(dla, nothing).text, /knows of no firmware release/);
  const only32 = { ...news, firmware: { ...news.firmware, models: news.firmware.models.slice(0, 1) } };
  assert.match(offerFor(on('Logica 0.1.0', { model: 'FNIRSI DLA-16 Plus' }), only32).text, /no package for this DLA-16 Plus/);
  assert.match(offerFor(on('Logica 0.1.0', { model: 'FNIRSI DLA' }), news).text, /model Logica does not know/);
  assert.equal(offerFor({ ...dla, driver: 'synthetic' }, news), null);
  assert.equal(offerFor({ ...dla, updatable: false }, news), null);
});

const image = (name, label, installed = false) => ({ name, label, bytes: 1000, installed });
const ours = { state: '', notes: [], parts: [image('MCU application', 'Logica 0.1.0'), image('FPGA image', 'Logica 0.1.0, fast release')] };
const vendor = { state: '', notes: [], parts: [image('MCU application', 'APP_DLA32_V1.1.bin'), image('FPGA image', 'FPGA_DLA32.bin', true)] };

test("before ours replaces FNIRSI's the dialog says what is missing and the way back", () => {
  assert.equal(installsOurs(ours), true);
  assert.equal(installsOurs(vendor), false);
  const said = beforeOurs(dla, ours).join(' ');
  for (const words of ['one DLA-32 Plus only', 'no Buffer mode', 'USB 3 only', 'The threshold can be chosen, from -5.1 V to +5.1 V.', "FNIRSI's firmware file for your model"]) assert.ok(said.includes(words), words);
  assert.equal(replaces(dla, ours), "This replaces FNIRSI's firmware 1.3 with Logica 0.1.0.");
  // a DLA-16 Plus's package: the driver's note says what ran there, and nothing says it of the other model
  const other = beforeOurs(dla, { ...ours, notes: ["On a DLA-16 Plus, a trial build of Logica's firmware ran on one analyser."] });
  assert.deepEqual(other, beforeOurs(dla, ours).slice(1));
  assert.doesNotMatch(beforeOurs(dla, ours).join(' '), /experimental/i);
  // in the bootloader it is not known what was there
  assert.equal(beforeOurs(waits, ours).length, 6);
  assert.equal(replaces(waits, ours), null);
  // ours to ours, FNIRSI's file, and nothing to write
  assert.deepEqual(beforeOurs(on('Logica 0.2.0'), ours), []);
  assert.deepEqual(beforeOurs(dla, vendor), []);
  assert.deepEqual(beforeOurs(dla, { ...ours, parts: ours.parts.map((p) => ({ ...p, installed: true })) }), []);
});

test('while writing: how long, the cable, and what was never tried', () => {
  const said = whileWriting(ours).join(' ');
  assert.match(said, /has not been tried on any analyser yet/);
  assert.match(said, /Keep the analyser plugged in/);
  assert.match(said, /go back to FNIRSI's firmware/);
  const quick = whileWriting(vendor).join(' ');
  assert.match(quick, /^It takes a few seconds\. Keep/);
  assert.doesNotMatch(quick, /tried|go back/);
  assert.deepEqual(whileWriting({ ...vendor, parts: [image('MCU application', 'x', true)] }), []);
});

test('the package is found by its name, and never guessed', () => {
  const dir = mkdtempSync(join(tmpdir(), 'logica-fw-'));
  assert.match(main.findBundled(join(dir, 'missing')).none, /carries no/);
  writeFileSync(join(dir, 'README.md'), '');
  assert.match(main.findBundled(dir).none, /carries no/);
  writeFileSync(join(dir, 'logica-dla32-0.1.0.fw'), 'made up');
  assert.deepEqual(main.findBundled(dir), { path: join(dir, 'logica-dla32-0.1.0.fw'), firmware: { model: 'FNIRSI DLA-32 Plus', version: '0.1.0' } });
  writeFileSync(join(dir, 'logica-dla32-0.2.0.fw'), 'made up');
  assert.match(main.findBundled(dir).none, /more than one/);
  for (const name of ['logica-dla32-0.1.0-test.fw', 'logica-dla16-0.1.0.fw', 'firmware.fw']) {
    const odd = mkdtempSync(join(tmpdir(), 'logica-fw-'));
    writeFileSync(join(odd, name), 'made up');
    assert.match(main.findBundled(odd).none, /not named like/, name);
  }
});

test("the window's word for the package becomes its path, for firmware commands only", () => {
  const { BUNDLED } = main;
  const input = { device: 'd', path: BUNDLED };
  assert.deepEqual(main.withBundled('firmware.inspect', input, '/app/x.fw'), { device: 'd', path: '/app/x.fw' });
  assert.throws(() => main.withBundled('firmware.update', input, ''), /comes without firmware of its own/);
  assert.equal(main.withBundled('file.open', input, '/app/x.fw'), input);
  const chosen = { device: 'd', path: '/home/me/x.fw' };
  assert.equal(main.withBundled('firmware.update', chosen, '/app/x.fw'), chosen);
  assert.equal(main.withBundled('firmware.inspect', undefined, '/app/x.fw'), undefined);
});

test('where the plan asks for a tick, the points do not say that it has run on an analyser', () => {
  const asks = { ...ours, confirm: { warning: 'It has never run on this model.', tick: 'I understand.' } };
  assert.equal(beforeOurs(dla, asks).length, beforeOurs(dla, ours).length - 1);
  assert.doesNotMatch(beforeOurs(dla, asks).join(' '), /has run on/);
});

test('the bootloader facts say what cannot be undone and where it was installed', () => {
  const said = BOOTLOADER_FACTS.join(' ');
  for (const words of ["erases FNIRSI's bootloader for good", 'case has to be opened', 'PA13', 'So far it has been installed on a DLA-32 Plus']) assert.ok(said.includes(words), words);
  assert.doesNotMatch(said, /experimental|one analyser only|DLA-32 Plus only/i);
});

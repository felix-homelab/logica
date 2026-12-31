// When the app's own firmware is offered for an analyser, and the words of the offer and the dialog.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { BOOTLOADER_FACTS, BUNDLED, beforeOurs, installsOurs, offerFor, replaces, shown, TOLD_BY_ITSELF, whileWriting } from '../src/renderer/src/firmwareoffer.ts';
import * as main from '../src/main/bundled.ts';

const pack = { model: 'FNIRSI DLA-32 Plus', version: '0.1.0' };
const dla = { id: 'usb/1-2', driver: 'fnirsi-dla', model: 'FNIRSI DLA-32 Plus', firmware: '1.3', waiting: null, updatable: true, needsFirmware: false };
const on = (firmware, more = {}) => ({ ...dla, firmware, ...more });
const waits = on(null, { waiting: 'It waits.', updatable: false, needsFirmware: true });

test('another version is offered, higher or lower; the same one is not', () => {
  for (const other of ['0.0.9', '0.2.0', '1.0.0']) {
    const offer = offerFor(on(`Logica ${other}`), pack);
    assert.equal(offer.is, 'offered', other);
    assert.equal(offer.urgent, false);
    assert.equal(offer.text, `This app comes with Logica 0.1.0 for this analyser, which runs Logica ${other}.`);
  }
  const same = offerFor(on('Logica 0.1.0'), pack);
  assert.equal(same.is, 'same');
  assert.match(same.text, /runs Logica 0\.1\.0, the version that comes with this app/);
  assert.equal(shown(same, pack, null), false);
});

test("FNIRSI's firmware is offered ours, with no label of its own", () => {
  const offer = offerFor(dla, pack);
  assert.equal(offer.is, 'offered');
  assert.equal(offer.urgent, false);
  assert.match(offer.text, /comes with Logica 0\.1\.0, firmware for this analyser that can replace FNIRSI's\.$/);
});

test('it is urgent only when the analyser cannot capture without firmware', () => {
  assert.equal(offerFor(waits, pack).urgent, true);
  // its design does not fit: also the same version is written again
  const broken = offerFor(on('Logica 0.1.0', { waiting: 'Its design does not answer.', needsFirmware: true }), pack);
  assert.deepEqual([broken.is, broken.urgent], ['offered', true]);
  // on USB 2 another port helps, not firmware
  assert.equal(offerFor(on('Logica 0.2.0', { waiting: 'It is on USB 2.' }), pack).urgent, false);
  assert.equal(offerFor(on('Logica 0.1.0', { waiting: 'It is on USB 2.' }), pack).is, 'same');
});

test('a dismissed version stays quiet; another version, and what is urgent, do not', () => {
  const offer = offerFor(dla, pack);
  assert.equal(shown(offer, pack, null), true);
  assert.equal(shown(offer, pack, '0.1.0'), false);
  assert.equal(shown(offer, pack, '0.2.0'), true);
  assert.equal(shown(offerFor(waits, pack), pack, '0.1.0'), true);
});

test('another or an unknown model, and a build without a package, are offered nothing and told why', () => {
  const other = offerFor({ ...dla, model: 'FNIRSI DLA-16 Plus' }, pack);
  assert.equal(other.is, 'none');
  assert.match(other.text, /for the DLA-32 Plus only, and this is a DLA-16 Plus/);
  const unknown = offerFor({ ...waits, model: 'FNIRSI DLA-16/32 Plus' }, pack);
  assert.equal(unknown.is, 'none');
  assert.match(unknown.text, /does not know which model this is/);
  for (const info of [dla, waits, on('Logica 0.1.0')]) {
    const none = offerFor(info, null);
    assert.equal(none.is, 'none');
    assert.match(none.text, /^This build of Logica comes without firmware of its own/);
    assert.equal(shown(none, null, null), false);
  }
  assert.equal(offerFor({ ...dla, driver: 'vla' }, pack), null, 'not a DLA');
  assert.equal(offerFor({ ...dla, updatable: false }, pack), null, 'its firmware cannot be written');
});

const image = (name, label, installed = false) => ({ name, label, bytes: 1000, installed });
const ours = { state: '', notes: [], parts: [image('MCU application', 'Logica 0.1.0'), image('FPGA image', 'Logica 0.1.0, fast release')] };
const vendor = { state: '', notes: [], parts: [image('MCU application', 'APP_DLA32_V1.1.bin'), image('FPGA image', 'FPGA_DLA32.bin', true)] };

test("before ours replaces FNIRSI's the dialog says what is missing and the way back", () => {
  assert.equal(installsOurs(ours), true);
  assert.equal(installsOurs(vendor), false);
  const said = beforeOurs(dla, ours).join(' ');
  for (const words of ['one DLA-32 Plus only', 'no Buffer mode', 'USB 3 only', 'The threshold can be chosen on a DLA-32 Plus only, from -5.1 V to +5.1 V.', "FNIRSI's firmware file for your model"]) assert.ok(said.includes(words), words);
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
  assert.deepEqual(main.findBundled(dir), { path: join(dir, 'logica-dla32-0.1.0.fw'), firmware: pack });
  writeFileSync(join(dir, 'logica-dla32-0.2.0.fw'), 'made up');
  assert.match(main.findBundled(dir).none, /more than one/);
  for (const name of ['logica-dla32-0.1.0-test.fw', 'logica-dla16-0.1.0.fw', 'firmware.fw']) {
    const odd = mkdtempSync(join(tmpdir(), 'logica-fw-'));
    writeFileSync(join(odd, name), 'made up');
    assert.match(main.findBundled(odd).none, /not named like/, name);
  }
});

test("the window's word for the package becomes its path, for firmware commands only", () => {
  assert.equal(main.BUNDLED, BUNDLED);
  const input = { device: 'd', path: BUNDLED };
  assert.deepEqual(main.withBundled('firmware.inspect', input, '/app/x.fw'), { device: 'd', path: '/app/x.fw' });
  assert.throws(() => main.withBundled('firmware.update', input, ''), /comes without firmware of its own/);
  assert.equal(main.withBundled('file.open', input, '/app/x.fw'), input);
  const chosen = { device: 'd', path: '/home/me/x.fw' };
  assert.equal(main.withBundled('firmware.update', chosen, '/app/x.fw'), chosen);
  assert.equal(main.withBundled('firmware.inspect', undefined, '/app/x.fw'), undefined);
});

test('nobody with a DLA-16 Plus is told about new firmware until an owner has said that it works', () => {
  assert.deepEqual(TOLD_BY_ITSELF, ['FNIRSI DLA-32 Plus']);
  const pack16 = { model: 'FNIRSI DLA-16 Plus', version: '0.1.0' };
  for (const info of [dla, waits]) {
    const offer = offerFor({ ...info, model: 'FNIRSI DLA-16 Plus' }, pack16);
    assert.equal(offer.is, 'offered', 'the person who asks for it can have it');
    assert.equal(shown(offer, pack16, null), false);
  }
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

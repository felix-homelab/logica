import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { main } from '../dla-release.mjs';
import { ROOT, sha256 } from '../gateware-build.mjs';

const dir = mkdtempSync(join(tmpdir(), 'dla-release-'));
after(() => rmSync(dir, { recursive: true, force: true }));
mkdirSync(join(dir, 'firmware/application'), { recursive: true });
const needs = (text) => writeFileSync(join(dir, 'firmware/application/needs.json'), text);
const put = (name, text) => {
  writeFileSync(join(dir, name), text);
  return join(dir, name);
};
const args = (over = {}) => {
  const all = {
    version: '0.1.0', commit: 'a'.repeat(40), firmware: put('f.bin', 'mcu'), dla32: put('p.fw', 'package'),
    'dla32-fpga': put('g.bin', 'design'), dla16: put('q.fw', 'other package'), 'dla16-fpga': put('h.bin', 'other design'), news: put('news.md', '\n### Added\n\n- It.\n\n'), out: join(dir, 'out.json'), ...over,
  };
  return Object.entries(all).filter(([, v]) => v !== undefined).flatMap(([k, v]) => [`--${k}`, v]);
};

const NEEDS = { dla32: { logica: '0.3.0', bootloader: '0.1.1' }, dla16: { logica: '0.4.0', bootloader: '0.1.1' } };

test('the description names the tag, and for each model what it needs and its files', () => {
  needs(JSON.stringify(NEEDS));
  main(args(), dir);
  const got = JSON.parse(readFileSync(join(dir, 'out.json')));
  assert.equal(got.schema, 1);
  assert.equal(got.tag, 'dla-firmware-v0.1.0');
  assert.equal(got.firmware.sha256, sha256(Buffer.from('mcu')));
  const [dla32, dla16] = got.models;
  assert.equal(got.models.length, 2);
  assert.deepEqual([dla32.model, dla32.experimental, dla32.ran_on_this_model], ['FNIRSI DLA-32 Plus', false, true]);
  assert.deepEqual([dla16.model, dla16.experimental, dla16.ran_on_this_model], ['FNIRSI DLA-16 Plus', false, false]);
  assert.deepEqual([dla32.needs, dla16.needs], [NEEDS.dla32, NEEDS.dla16]);
  assert.deepEqual(dla32.package, { name: 'p.fw', bytes: 7, sha256: sha256(Buffer.from('package')) });
  assert.equal(dla32.fpga.sha256, sha256(Buffer.from('design')));
  assert.equal(dla16.package.name, 'q.fw');
  assert.equal(dla16.fpga.sha256, sha256(Buffer.from('other design')));
  assert.equal(got.news, '### Added\n\n- It.');
});

test('the committed needs are ones the description takes', () => {
  needs(readFileSync(join(ROOT, 'firmware/application/needs.json'), 'utf8'));
  main(args(), dir);
});

test('what is missing or wrong stops it', () => {
  needs(JSON.stringify(NEEDS));
  assert.throws(() => main(args({ version: '0.1.0-rc.1' }), dir), /not a firmware version/);
  assert.throws(() => main(args({ commit: 'abc' }), dir), /40 hex/);
  assert.throws(() => main(args({ news: undefined }), dir), /--news is missing/);
  assert.throws(() => main(args({ 'dla32-fpga': join(dir, 'none') }), dir), /cannot be read/);
  assert.throws(() => main(args({ firmware: put('empty', '') }), dir), /is empty/);
  assert.throws(() => main(args({ dla16: undefined }), dir), /--dla16 is missing/);
  needs('{ "logica": "0.3.0", "bootloader": "0.1.1" }');
  assert.throws(() => main(args(), dir), /does not say which versions .* on the FNIRSI DLA-32 Plus/);
  needs(JSON.stringify({ ...NEEDS, dla16: { logica: '0.4.0' } }));
  assert.throws(() => main(args(), dir), /does not say which versions .* on the FNIRSI DLA-16 Plus/);
  needs('not JSON');
  assert.throws(() => main(args(), dir), /does not say which versions/);
});

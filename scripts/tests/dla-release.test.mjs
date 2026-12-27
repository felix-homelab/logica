import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { main } from '../dla-release.mjs';
import { sha256 } from '../gateware-build.mjs';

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
    version: '0.1.0', commit: 'a'.repeat(40), package: put('p.fw', 'package'), firmware: put('f.bin', 'mcu'),
    fpga: put('g.bin', 'design'), news: put('news.md', '\n### Added\n\n- It.\n\n'), out: join(dir, 'out.json'), ...over,
  };
  return Object.entries(all).filter(([, v]) => v !== undefined).flatMap(([k, v]) => [`--${k}`, v]);
};

test('the description names the tag, the needs and every file', () => {
  needs('{ "logica": "0.3.0", "bootloader": "0.1.1" }');
  main(args(), dir);
  const got = JSON.parse(readFileSync(join(dir, 'out.json')));
  assert.equal(got.schema, 1);
  assert.equal(got.tag, 'dla-firmware-v0.1.0');
  assert.deepEqual(got.needs, { logica: '0.3.0', bootloader: '0.1.1' });
  assert.deepEqual(got.package, { name: 'p.fw', bytes: 7, sha256: sha256(Buffer.from('package')) });
  assert.equal(got.images.fpga.sha256, sha256(Buffer.from('design')));
  assert.equal(got.news, '### Added\n\n- It.');
});

test('what is missing or wrong stops it', () => {
  needs('{ "logica": "0.3.0", "bootloader": "0.1.1" }');
  assert.throws(() => main(args({ version: '0.1.0-rc.1' }), dir), /not a firmware version/);
  assert.throws(() => main(args({ commit: 'abc' }), dir), /40 hex/);
  assert.throws(() => main(args({ news: undefined }), dir), /--news is missing/);
  assert.throws(() => main(args({ fpga: join(dir, 'none') }), dir), /cannot be read/);
  assert.throws(() => main(args({ firmware: put('empty', '') }), dir), /is empty/);
  needs('{ "logica": "0.3.0" }');
  assert.throws(() => main(args(), dir), /does not say which versions/);
  needs('not JSON');
  assert.throws(() => main(args(), dir), /does not say which versions/);
});

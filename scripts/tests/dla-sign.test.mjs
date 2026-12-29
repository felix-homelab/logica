import assert from 'node:assert/strict';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { main } from '../dla-sign.mjs';
import { sha256 } from '../gateware-build.mjs';

const names = {
  package: 'logica-dla32-0.1.0.fw',
  firmware: 'logica-dla-0.1.0-firmware.bin',
  fpga: 'logica-dla32-0.1.0-fpga.bin',
  'dla16-package-not-run': 'logica-dla16-0.1.0-experimental.fw',
  'dla16-fpga-not-run': 'logica-dla16-0.1.0-experimental-fpga.bin',
};
const tested = Object.fromEntries(Object.keys(names).map((kind) => [kind, sha256(Buffer.from(kind))]));
const args = (over = {}) => Object.entries({ version: '0.1.0', ...tested, ...over }).flatMap(([k, v]) => [`--${k}`, v]);

// a made-up gh, git and ssh-keygen; `draft` changes what the release holds
function fake(draft = {}) {
  const calls = [];
  const run = (command, list) => {
    calls.push([command, ...list].join(' '));
    if (list[1] === 'view') return JSON.stringify({ isDraft: draft.isDraft ?? true, assets: draft.assets ?? [] });
    if (list[1] === 'download') {
      const dir = list.at(-1);
      const files = Object.fromEntries(Object.entries(names).map(([kind, name]) => [name, draft[kind] ?? kind]));
      const hash = (name) => sha256(Buffer.from(files[name]));
      const file = (kind) => ({ name: names[kind], sha256: hash(names[kind]) });
      const model = (name, ran, pack, fpga) => ({
        model: `FNIRSI ${name} Plus`, experimental: !ran, ran_on_this_model: ran, package: file(pack), fpga: file(fpga),
      });
      const said = {
        tag: draft.tag ?? 'dla-firmware-v0.1.0',
        version: '0.1.0',
        firmware: file('firmware'),
        models: [model('DLA-32', true, 'package', 'fpga'), model('DLA-16', false, 'dla16-package-not-run', 'dla16-fpga-not-run')],
      };
      draft.said?.(said);
      files['logica-dla-0.1.0.json'] = JSON.stringify(said);
      files.SHA256SUMS = Object.keys(files).map((name) => `${hash(name)}  ${name}\n`).join('');
      Object.assign(files, draft.after);
      for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
    }
    if (list[1] === 'verify' && draft.unattested) throw new Error('no attestation');
    return command === 'git' ? '/key.pub\n' : '';
  };
  return { run, calls, signed: () => calls.some((c) => c.startsWith('ssh-keygen') || c.includes('release upload')) };
}

test('the tested draft is attested, signed and the signature uploaded', () => {
  const { run, calls } = fake();
  main(args(), run);
  assert.equal(calls.filter((c) => c.includes('attestation verify')).length, 2);
  assert.match(calls.join('\n'), /attestation verify \S+SHA256SUMS .*--source-ref refs\/tags\/dla-firmware-v0\.1\.0/);
  assert.match(calls.at(-2), /^ssh-keygen -Y sign -f \/key\.pub -n logica-dla-firmware \S+0\.1\.0\.json$/);
  assert.match(calls.at(-1), /release upload dla-firmware-v0\.1\.0 \S+0\.1\.0\.json\.sig/);
});

test('anything else is not signed, and it says why', () => {
  const refused = (draft, why, over) => {
    const { run, signed } = fake(draft);
    assert.throws(() => main(args(over), run), why);
    assert.equal(signed(), false);
  };
  refused({ fpga: 'built again' }, /fpga\.bin in the draft is not the file that was tested.*built again/);
  refused({ package: 'built again' }, /\.fw in the draft is not the file that was tested/);
  refused({}, /is not the file that was tested/, { firmware: 'a'.repeat(64) });
  refused({ after: { [names.fpga]: 'swapped' } }, /does not have the SHA-256 that SHA256SUMS names/);
  refused({ after: { SHA256SUMS: `${tested.package}  ${names.package}\n` } }, /does not name/);
  refused({ tag: 'dla-firmware-v0.0.9' }, /does not describe the tested files/);
  refused({ 'dla16-fpga-not-run': 'built again' }, /experimental-fpga\.bin in the draft is not the file/);
  refused({ said: (s) => s.models.pop() }, /does not describe the tested files/);
  refused({ said: (s) => s.models.push(s.models[0]) }, /does not describe the tested files/);
  refused({ said: (s) => delete s.models }, /does not describe the tested files/);
  refused({ said: (s) => (s.version = '0.1.1') }, /does not describe the tested files/);
  refused({ said: (s) => (s.firmware.name = 'x.bin') }, /does not describe the tested files/);
  refused({ said: (s) => (s.models[0].package.name = names['dla16-package-not-run']) }, /does not describe the tested files/);
  refused({ said: (s) => (s.models[1].fpga.name = names.fpga) }, /does not describe the tested files/);
  // nobody signs that it ran on a DLA-16 Plus
  refused({ said: (s) => (s.models[1].ran_on_this_model = true) }, /does not describe the tested files/);
  refused({ said: (s) => (s.models[1].experimental = false) }, /does not describe the tested files/);
  refused({ said: (s) => (s.models[1].package = s.models[0].package) }, /does not describe the tested files/);
  refused({ unattested: true }, /no attestation/);
  refused({ isDraft: false }, /published already/);
  refused({ assets: [{ name: 'x.json.sig' }] }, /signed already/);
  refused({}, /not a SHA-256/, { package: 'abc' });
});

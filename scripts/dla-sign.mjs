#!/usr/bin/env node
// Signs the description of a drafted DLA firmware release, which approves it (RELEASING.md, "DLA
// firmware releases"). A draft can be built again until it is signed, so the maintainer gives the
// SHA-256s of what was tested, and nothing is signed unless the draft holds those very files.
//
//   node scripts/dla-sign.mjs --version X.Y.Z --package <sha256> --firmware <sha256> --fpga <sha256>
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { sha256, stop } from './gateware-build.mjs';

const REPO = 'felix-homelab/logica';
const WORKFLOW = `${REPO}/.github/workflows/release-dla-firmware.yml`;
const OPTIONS = ['version', 'package', 'firmware', 'fpga'];

// run(command, args): its output; the key's passphrase is asked on the terminal
const shell = (command, args) => execFileSync(command, args, { encoding: 'utf8', stdio: ['inherit', 'pipe', 'inherit'] });

export function main(argv, run = shell) {
  const { values } = parseArgs({ args: argv, options: Object.fromEntries(OPTIONS.map((name) => [name, { type: 'string' }])) });
  const missing = OPTIONS.find((name) => !values[name]);
  if (missing) stop(`--${missing} is missing.`);
  const { version } = values;
  if (!/^\d+\.\d+\.\d+$/.test(version)) stop(`"${version}" is not a firmware version X.Y.Z.`);
  const tested = Object.fromEntries(OPTIONS.slice(1).map((name) => [name, values[name].toLowerCase()]));
  const wrong = Object.keys(tested).find((name) => !/^[0-9a-f]{64}$/.test(tested[name]));
  if (wrong) stop(`--${wrong} is not a SHA-256 (64 hex digits). Take it from the test record.`);

  const tag = `dla-firmware-v${version}`;
  const release = JSON.parse(run('gh', ['release', 'view', tag, '--repo', REPO, '--json', 'isDraft,assets']));
  if (!release.isDraft) stop(`${tag} is published already; a published release is not changed.`);
  if (release.assets.some((asset) => asset.name.endsWith('.sig'))) stop(`the draft ${tag} is signed already.`);

  const dir = mkdtempSync(join(tmpdir(), 'dla-sign-'));
  run('gh', ['release', 'download', tag, '--repo', REPO, '--dir', dir]);
  const read = (name) => {
    try {
      return readFileSync(join(dir, name));
    } catch {
      return stop(`the draft ${tag} has no file ${name}. Nothing was signed.`);
    }
  };

  const description = `logica-dla32-${version}.json`;
  const files = {
    package: `logica-dla32-${version}.fw`,
    firmware: `logica-dla32-${version}-firmware.bin`,
    fpga: `logica-dla32-${version}-fpga.bin`,
  };
  const listed = new Map();
  for (const line of read('SHA256SUMS').toString('utf8').trim().split('\n')) {
    const [, sum, name] = /^([0-9a-f]{64}) [ *]([^/\\]+)$/.exec(line) ?? stop(`SHA256SUMS has a line that cannot be read: ${line}`);
    if (sha256(read(name)) !== sum) stop(`${name} does not have the SHA-256 that SHA256SUMS names. Nothing was signed.`);
    listed.set(name, sum);
  }
  const unlisted = [description, ...Object.values(files)].find((name) => !listed.has(name));
  if (unlisted) stop(`SHA256SUMS does not name ${unlisted}. Nothing was signed.`);

  for (const name of ['SHA256SUMS', description]) {
    run('gh', ['attestation', 'verify', join(dir, name), '--repo', REPO, '--signer-workflow', WORKFLOW, '--source-ref', `refs/tags/${tag}`]);
  }

  for (const [kind, name] of Object.entries(files)) {
    if (listed.get(name) !== tested[kind]) {
      stop(
        `${name} in the draft is not the file that was tested: the draft has ${listed.get(name)}, you gave ${tested[kind]}. ` +
          'The draft was built again after the test, or the SHA-256 is wrong. Nothing was signed; test the files the draft has now.',
      );
    }
  }
  const said = JSON.parse(read(description));
  const agrees =
    said.tag === tag &&
    said.package?.sha256 === tested.package &&
    said.images?.firmware?.sha256 === tested.firmware &&
    said.images?.fpga?.sha256 === tested.fpga;
  if (!agrees) stop(`${description} does not describe the tested files. Nothing was signed.`);

  const key = run('git', ['config', 'user.signingkey']).trim();
  run('ssh-keygen', ['-Y', 'sign', '-f', key, '-n', 'logica-dla-firmware', join(dir, description)]);
  run('gh', ['release', 'upload', tag, join(dir, `${description}.sig`), '--repo', REPO]);
  console.log(`Signed ${description} and added the signature to the draft ${tag}.`);
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`error: ${error.message}`);
    process.exit(1);
  }
}

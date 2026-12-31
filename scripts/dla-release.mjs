#!/usr/bin/env node
// Writes the description of a DLA firmware release, logica-dla-X.Y.Z.json (RELEASING.md, "DLA
// firmware releases"): one for both models. The maintainer signs it, and a later Logica reads it, so
// fields may be added and anything else needs a new `schema`.
//
//   node scripts/dla-release.mjs --version X.Y.Z --commit <40 hex digits> --firmware <file>
//        --dla32 <.fw> --dla32-fpga <file> --dla16 <.fw> --dla16-fpga <file> --news <file> --out <file>
import { readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { Failure, ROOT, isCommit, sha256, stop } from './gateware-build.mjs';

const NEEDS = 'firmware/application/needs.json';
/** The models of a release. `ran`: our firmware has run on one (RAN_ON in the protocol crate's
 * package.rs); the description says so, the files' names do not. `experimental` stays in the
 * description, false for every model since 0.1.1. */
export const MODELS = {
  dla32: { name: 'FNIRSI DLA-32 Plus', ran: true, files: (version) => `logica-dla32-${version}` },
  dla16: { name: 'FNIRSI DLA-16 Plus', ran: false, files: (version) => `logica-dla16-${version}` },
};
const OPTIONS = ['version', 'commit', 'firmware', 'dla32', 'dla32-fpga', 'dla16', 'dla16-fpga', 'news', 'out'];
const isVersion = (v) => typeof v === 'string' && /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(v);

function read(path) {
  let bytes;
  try {
    bytes = readFileSync(path);
  } catch (error) {
    stop(`${path} cannot be read (${error.code}). Name the right file.`);
  }
  return bytes.length > 0 ? bytes : stop(`${path} is empty. Make it again.`);
}

const file = (path) => {
  const bytes = read(path);
  return { name: basename(path), bytes: bytes.length, sha256: sha256(bytes) };
};

export function describe(values, root = ROOT) {
  const { version, commit } = values;
  if (!isVersion(version)) stop(`"${version}" is not a firmware version X.Y.Z.`);
  if (!isCommit(commit)) stop('--commit is the 40 hex digits of the commit the images are from.');
  let needs;
  try {
    needs = JSON.parse(read(join(root, NEEDS)));
  } catch (error) {
    if (error instanceof Failure) throw error;
  }
  const unsaid = Object.keys(MODELS).find((model) => !isVersion(needs?.[model]?.logica) || !isVersion(needs[model].bootloader));
  if (unsaid) stop(`${NEEDS} does not say which versions of logica and bootloader the firmware needs on the ${MODELS[unsaid].name}.`);
  return {
    schema: 1,
    tag: `dla-firmware-v${version}`,
    version,
    commit,
    firmware: file(values.firmware),
    models: Object.entries(MODELS).map(([model, { name, ran }]) => ({
      model: name,
      experimental: false,
      ran_on_this_model: ran,
      needs: { logica: needs[model].logica, bootloader: needs[model].bootloader },
      package: file(values[model]),
      fpga: file(values[`${model}-fpga`]),
    })),
    news: read(values.news).toString('utf8').trim(),
  };
}

export function main(argv, root = ROOT) {
  const { values } = parseArgs({ args: argv, options: Object.fromEntries(OPTIONS.map((name) => [name, { type: 'string' }])) });
  const missing = OPTIONS.find((name) => !values[name]);
  if (missing) stop(`--${missing} is missing.`);
  writeFileSync(values.out, `${JSON.stringify(describe(values, root), null, 2)}\n`);
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`error: ${error.message}`);
    process.exit(1);
  }
}

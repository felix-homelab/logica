#!/usr/bin/env node
// Has the DLA's FPGA design built on the maintainer's build server for a release, and keeps the
// result only if it passes the gate in gateware/release.json (gateware/README.md, "The build for a
// release"; issue #240, section 7).
//
//   node scripts/gateware-build.mjs --commit <40 hex digits> --out <folder> [--pins <file>]
//
// Which design that is, with its build script, seeds and interface number, stands in
// gateware/release.json at that commit and nowhere else.
//
// The commit has to be pushed: the server clones it by itself. The folder gets the bitstream and
// design.json, which says what it was built from; a run that fails leaves neither.
//
// The server's address and the token come from the environment only, LOGICA_BUILD_SERVER_URL and
// LOGICA_BUILD_SERVER_TOKEN, and are never printed or written. Nor is the server's log, because the
// logs of a public repository's workflows are public. Whether the commit is on `main` is for the
// caller to check. Exit code: 0 when the bitstream passed, 1 for everything else.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, realpathSync, renameSync, writeFileSync } from 'node:fs';
import { dirname, join, posix } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { crc32 } from 'node:zlib';

export const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const PINS = 'gateware/release.json';
const USAGE = 'usage: gateware-build.mjs --commit <40 hex digits> --out <folder> [--pins gateware/release-dla16.json]';
/** Milliseconds, but for `tries`; `build` is for each placement tried. A build of one takes about five
 * minutes (issue #240), one of four took 35. */
const LIMITS = { request: 30_000, download: 300_000, queue: 600_000, build: 1_800_000, poll: 5_000, pause: 5_000, tries: 4 };
const UNDER_WAY = ['queued', 'fetching', 'waiting_seat', 'building', 'collecting'];
const ENDED = ['succeeded', 'failed', 'cancelled', 'timed_out'];
const MOST_JSON_BYTES = 16 * 1024 * 1024;

/** A failure with a sentence for the person. `again`: the same request may work a moment later. */
export class Failure extends Error {
  constructor(message, again = false) {
    super(message);
    this.again = again;
  }
}
export const stop = (message) => {
  throw new Failure(message);
};
export const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const isCount = (n) => Number.isInteger(n) && n >= 0;
const isId = (n) => Number.isSafeInteger(n) && n > 0;
const isText = (s) => typeof s === 'string' && s !== '';
export const isObject = (o) => typeof o === 'object' && o !== null && !Array.isArray(o);
export const isSha256 = (s) => typeof s === 'string' && /^[0-9a-f]{64}$/.test(s);
export const isCommit = (s) => typeof s === 'string' && /^[0-9a-f]{40}$/.test(s);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
/** Text from the server on one line and short, so that it cannot pass for a line of ours. */
const quoted = (text) => (isText(text) ? `"${text.replace(/[^\x20-\x7e]+/g, ' ').slice(0, 300)}"` : 'no reason given');

/** A file as the commit has it, whatever the working copy holds. */
function fileAt(root, commit, path) {
  try {
    return execFileSync('git', ['-C', root, 'show', `${commit}:${path}`], { maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'ignore'] });
  } catch {
    return stop(`Commit ${commit} has no ${path} here. Fetch the commit (git fetch origin), or name one that has the file.`);
  }
}

/** What gateware/release.json, or `from`, asks for. An entry that is missing would weaken the gate, so it stops. */
export function readPins(bytes, from = PINS) {
  let pins;
  try {
    pins = JSON.parse(bytes);
  } catch {
    stop(`${from} is not valid JSON. Correct it.`);
  }
  const right = {
    project: isText,
    git_url: (v) => isText(v) && v.startsWith('https://'),
    script: isText,
    top: isText,
    // Only carried on, into design.json: the bitstream does not say it, and the package's writer
    // refuses a number that is not its firmware's.
    interface: isId,
    suite: isText,
    seeds: (v) => isId(v) && v <= 16,
    bitstream: (v) => isObject(v) && /^[\w.-]+\.bin$/.test(v.name) && isId(v.bytes),
    clocks: (v) => isObject(v) && Object.keys(v).length > 0 && Object.values(v).every((ns) => ns > 0),
    usage_percent: (v) => isObject(v) && Object.keys(v).length > 0 && Object.values(v).every((most) => most > 0 && most <= 100),
    criticals: (v) => Array.isArray(v) && v.every((c) => isText(c?.code) && isId(c.count) && Array.isArray(c.texts) && c.texts.every(isText)),
  };
  for (const [name, check] of Object.entries(right)) {
    if (!isObject(pins) || !check(pins[name])) stop(`${from} has no valid "${name}". The gate needs every entry; correct the file.`);
  }
  const strange = Object.keys(pins).find((name) => !(name in right));
  if (strange !== undefined) stop(`${from} has "${strange}", which this script does not know, so it would not be checked.`);
  return pins;
}

/**
 * What the bitstream is made from at a commit: the pins and the SHA-256 of each file that goes in,
 * which are gateware/release.json (or `from`), the build script and every source and constraint it names.
 */
export function designAt(root, commit, from = PINS) {
  const files = {};
  const take = (path) => {
    const bytes = fileAt(root, commit, path);
    files[path] = sha256(bytes);
    return bytes.toString('utf8');
  };
  const pins = readPins(take(from), from);
  let top;
  let sources = 0;
  let merged = false;
  let constraints = 0;
  for (const line of take(pins.script).split('\n').map((l) => l.trim())) {
    top = /^compile -top_module (\w+)$/.exec(line)?.[1] ?? top;
    // Anywhere in the line: a loop could name files too.
    const adds = /\badd_|\bsource\b/.test(line);
    if (line.startsWith('#') || (!adds && !/\$\{?here\b/.test(line))) continue;
    // A script of checks that runs in the build. It counts as part of the design, and must not
    // bring in a further file.
    const sourced = /^source "\$here\/([\w./-]+\.tcl)"$/.exec(line)?.[1];
    if (sourced) {
      const path = posix.join(posix.dirname(pins.script), sourced);
      if (path.startsWith('..')) stop(`${pins.script} has a line that this script cannot follow to a file: ${quoted(line)}. Teach designAt() to read it.`);
      const code = take(path).split('\n').filter((l) => !l.trim().startsWith('#'));
      if (code.some((l) => /\badd_(design|constraint)\b|\bsource\b|\$\{?here\b/.test(l))) {
        stop(`${path} reads a further file, which would go unnoticed when it changes. Teach designAt() to follow it.`);
      }
      continue;
    }
    // Constraints that the script puts together from files, each named in a line of its own.
    if (line === 'add_constraint $merged') {
      merged = true;
      continue;
    }
    const one = line.split('$here/').length === 2;
    const named = one && (adds ? /^add_(?:design|constraint) "\$here\/([\w./-]+)"$/ : /"\$here\/([\w./-]+)"/).exec(line)?.[1];
    const path = named && posix.join(posix.dirname(pins.script), named);
    if (!path || path.startsWith('..')) stop(`${pins.script} has a line that this script cannot follow to a file: ${quoted(line)}. Teach designAt() to read it.`);
    if (/^\s*`include|\$readmem/m.test(take(path))) stop(`${path} reads a further file, which would go unnoticed when it changes. Teach designAt() to follow it.`);
    sources += 1;
    if (!adds) constraints += 1;
  }
  if (sources === 0) stop(`${pins.script} names no sources. Check "script" in ${from}.`);
  if (merged !== (constraints > 0)) stop(`${pins.script} puts constraints together in a way that this script cannot follow to files. Teach designAt() to read it.`);
  if (top !== pins.top) stop(`${pins.script} builds ${top}, and ${from} asks for ${pins.top}. Make them agree.`);
  return { pins, files };
}

/** Everything that speaks against a finished build. What the answer does not say speaks against it. */
export function judge(build, pins, commit, from = PINS) {
  const against = [];
  const need = (right, text) => {
    if (!right) against.push(text);
  };
  const stats = build.stats ?? {};
  need(build.kind === 'build' && build.state === 'succeeded' && build.exit_code === 0, 'It is not a build that succeeded with exit code 0.');
  need(build.cancel_requested === false && build.files_removed === false, 'It was cancelled, or its files are removed.');
  need(build.source?.kind === 'git' && build.source.git_url === pins.git_url, 'It was not built from our repository.');
  need(build.source?.commit === commit, 'It was built from another commit than the one asked for, or does not say from which.');
  need(build.build_script === pins.script, `It did not run ${pins.script}.`);
  need(
    build.pds_version === pins.suite && build.requested_version === pins.suite && build.pds_version_source === 'request',
    `It was not built with ${pins.suite} as asked, but with ${quoted(build.pds_version)}.`,
  );
  // The server says null for one seed, and which of several it kept.
  const seedsSaid = pins.seeds === 1 ? stats.seeds === null : stats.seeds?.results?.some?.((r) => r?.seed === stats.seeds.best && r.ok === true);
  need(build.seeds === pins.seeds && seedsSaid, `It was not placed with ${pins.seeds} seed(s) as asked, or does not say so.`);

  const timing = stats.timing ?? {};
  need(timing.source === 'report' && timing.design === pins.top, `There is no timing report for ${pins.top}; the router's own figures are not enough.`);
  need(timing.met === true && isCount(timing.wns_ps) && isCount(timing.whs_ps), `Timing is missed or not said: setup ${timing.wns_ps} ps, hold ${timing.whs_ps} ps.`);
  const clocks = Array.isArray(timing.clocks) ? timing.clocks : [];
  for (const [name, period] of Object.entries(pins.clocks)) {
    const found = clocks.filter((c) => c?.name === name);
    if (found.length !== 1) {
      against.push(`The timing report does not have the clock ${name} once. A constraint may be lost.`);
      continue;
    }
    const [c] = found;
    need(c.period_ns === period, `The clock ${name} was checked for a period of ${c.period_ns} ns instead of ${period} ns.`);
    need(isCount(c.setup_ps) && isCount(c.hold_ps) && c.failing === 0, `The clock ${name} misses timing or does not say: setup ${c.setup_ps} ps, hold ${c.hold_ps} ps, ${c.failing} failing.`);
  }
  for (const c of clocks) need(Object.hasOwn(pins.clocks, c?.name), `The timing report has a clock that ${from} does not know: ${quoted(c?.name)}.`);
  // One of the two may be null between clocks: no path of that kind.
  const fine = (ps) => ps === null || isCount(ps);
  need(
    Array.isArray(timing.crossings) && timing.crossings.every((x) => fine(x?.setup_ps) && fine(x.hold_ps) && (x.setup_ps ?? x.hold_ps) !== null),
    'A path between two clocks misses timing, or the report does not say.',
  );
  need(Array.isArray(timing.paths) && timing.paths.length > 0 && timing.paths.every((p) => p?.met === true), 'A path misses timing, or the report lists none.');

  const usage = Array.isArray(stats.usage) ? stats.usage : [];
  for (const [name, most] of Object.entries(pins.usage_percent)) {
    const u = usage.find((row) => row?.name === name);
    if (!isCount(u?.used) || !isId(u.available)) against.push(`It does not say how many ${name} it uses.`);
    else need(u.used * 100 <= most * u.available, `It uses ${u.used} of ${u.available} ${name}, more than ${most} %.`);
  }

  const messages = stats.messages ?? {};
  const groups = Array.isArray(messages.groups) ? messages.groups.filter((g) => g?.severity !== 'warning') : [];
  need(messages.errors === 0, 'It has errors, or does not say how many.');
  need(isCount(messages.criticals) && groups.reduce((sum, g) => sum + g?.count, 0) === messages.criticals, 'It does not list all of its critical messages.');
  for (const g of groups) {
    const known = pins.criticals.find((c) => c.code === g?.code);
    const texts = Array.isArray(g?.examples) ? g.examples.map((e) => e?.text) : [];
    if (g?.severity !== 'critical' || !known) {
      against.push(`A critical message that ${from} does not know: ${quoted(g?.code)}, ${quoted(texts[0])}.`);
      continue;
    }
    need(isId(g.count) && g.count <= known.count, `${g.count} critical messages ${known.code} instead of at most ${known.count}.`);
    need(texts.length === g.count, `The answer shows ${texts.length} of ${g.count} critical messages ${known.code}, so not all could be checked.`);
    for (const text of new Set(texts)) need(known.texts.includes(text), `A critical message ${known.code} with a text that ${from} does not know: ${quoted(text)}.`);
  }

  const files = Array.isArray(build.artifacts) ? build.artifacts.filter((a) => posix.basename(String(a?.name)) === pins.bitstream.name) : [];
  if (files.length !== 1) against.push(`It has ${files.length} files named ${pins.bitstream.name} instead of one.`);
  else {
    need(isId(files[0].id) && isSha256(files[0].sha256), 'The bitstream has no SHA-256 to compare with.');
    need(files[0].size === pins.bitstream.bytes, `The bitstream is ${files[0].size} bytes instead of ${pins.bitstream.bytes}.`);
  }
  return against;
}

/** The server's address and the token from the environment, neither of them quoted when wrong. */
function access(env) {
  const token = env.LOGICA_BUILD_SERVER_TOKEN ?? '';
  const address = env.LOGICA_BUILD_SERVER_URL ?? '';
  if (token === '' || address === '') stop('Set LOGICA_BUILD_SERVER_URL and LOGICA_BUILD_SERVER_TOKEN in the environment (RELEASING.md, "The DLA\'s FPGA design").');
  if (!/^[\x21-\x7e]{16,}$/.test(token)) stop('LOGICA_BUILD_SERVER_TOKEN is not a token: it has to be one word of 16 characters or more, without a line break.');
  const url = URL.canParse(address) ? new URL(address) : stop('LOGICA_BUILD_SERVER_URL is not an address. It starts with https://.');
  const here = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  if (url.protocol !== 'https:' && !(url.protocol === 'http:' && here)) stop('LOGICA_BUILD_SERVER_URL has to start with https://, or the token could be read on the way.');
  if (url.username || url.password || url.search || url.hash) stop('LOGICA_BUILD_SERVER_URL must be the plain address, without a name, a password or a query.');
  return { token, server: url.href.replace(/\/+$/, ''), host: url.host };
}

/** One request with a time limit and a limit on the answer's size. Never follows a redirect. */
async function request(at, method, path, { body, limit = at.limits.request, most = MOST_JSON_BYTES } = {}) {
  const chunks = [];
  let answer;
  let size = 0;
  try {
    answer = await fetch(`${at.server}${path}`, {
      method,
      redirect: 'error',
      headers: { authorization: `Bearer ${at.token}`, ...(body && { 'content-type': 'application/json' }) },
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(limit),
    });
    for await (const chunk of answer.body ?? []) {
      size += chunk.length;
      if (size > most) break;
      chunks.push(chunk);
    }
  } catch (error) {
    // Only the kind of error: its text can hold the address.
    const kind = error.name === 'TimeoutError' ? `no complete answer within ${limit / 1000} s` : (error.cause?.code ?? 'the connection broke');
    throw new Failure(`The build server cannot be reached (${kind}). Check that it is running and that this computer gets through to it, then run this again.`, true);
  }
  if (size > most) stop(`The build server sent more than the ${most} bytes expected. Nothing was kept.`);
  const bytes = Buffer.concat(chunks);
  if (answer.ok) return bytes;
  const advice = {
    401: 'The build server does not accept the token. It may have expired: make a new one and put it in LOGICA_BUILD_SERVER_TOKEN.',
    403: 'The account of the token may not do this. It needs the role builder in the team of the project.',
    404: 'The build server does not have this (any more): the project, the build or its file. Check "project" in gateware/release.json, then run this again for a new build.',
    410: 'The file has expired on the build server. Run this again for a new build.',
  }[answer.status];
  let detail;
  try {
    detail = JSON.parse(bytes).detail;
  } catch {
    // Not the server's own form of an error: a proxy in front of it, for example.
  }
  throw new Failure(
    advice ?? `The build server answered with status ${answer.status}: ${quoted(detail)}. Look at the server, then run this again.`,
    answer.status === 429 || answer.status >= 500,
  );
}

async function json(at, method, path, options) {
  const bytes = await request(at, method, path, options);
  let value;
  try {
    value = JSON.parse(bytes);
  } catch {
    // Said below, together with JSON that is no object.
  }
  return isObject(value) ? value : stop('The build server answered in a form this script does not know. Check the address and the version of the server.');
}

/** Again after a moment when the failure may pass. Only for requests that change nothing. */
async function persistently(at, attempt) {
  for (let n = 1; ; n += 1) {
    try {
      return await attempt();
    } catch (error) {
      if (!error.again || n >= at.limits.tries) throw error;
      await pause(at.limits.pause);
    }
  }
}

async function submit(at, pins, commit) {
  let build;
  try {
    build = await json(at, 'POST', '/api/builds', {
      body: { project: pins.project, git_url: pins.git_url, git_ref: commit, build_script: pins.script, pds_version: pins.suite, seeds: pins.seeds, stop_when_met: false },
    });
  } catch (error) {
    // Asking twice could start two builds.
    throw error.again ? new Failure(`${error.message} The build may have been queued all the same; look on the server first.`) : error;
  }
  return isId(build.id) ? build.id : stop('The build server took the build but gave it no number. Look on the server whether one runs, and cancel it.');
}

async function finished(at, id, seeds) {
  const began = Date.now();
  const minutes = (ms) => `${Math.round(ms / 6000) / 10} minutes`;
  for (;;) {
    const build = await persistently(at, () => json(at, 'GET', `/api/builds/${id}`));
    if (build.id !== id) stop('The build server answered with another build than the one asked for.');
    if (ENDED.includes(build.state)) return build;
    if (!UNDER_WAY.includes(build.state)) stop(`The build is in a state this script does not know: ${quoted(build.state)}. The server may be newer than the script.`);
    const waited = Date.now() - began;
    if (waited > at.limits.queue && ['queued', 'waiting_seat'].includes(build.state)) {
      stop(`The build still waits after ${minutes(waited)}. Look on the server for other builds, the runner and the suite's licence, then run this again.`);
    }
    if (waited > at.limits.build * seeds) stop(`The build is not done after ${minutes(waited)}, with ${seeds} placement(s) to try. Look at its log on the server.`);
    await pause(at.limits.poll);
  }
}

async function download(at, id, file) {
  return persistently(at, async () => {
    const bytes = await request(at, 'GET', `/api/builds/${id}/artifacts/${file.id}`, { limit: at.limits.download, most: file.size });
    if (bytes.length !== file.size) throw new Failure(`The download was cut off at ${bytes.length} of ${file.size} bytes each time. Nothing was kept; run this again.`, true);
    if (sha256(bytes) !== file.sha256) stop('The bitstream that arrived does not have the SHA-256 the build server lists. Nothing was kept. Run this again; if it repeats, do not release and look at the server.');
    return bytes;
  });
}

/** The result a folder has from an earlier run, which is never replaced. */
function earlier(out, pins, commit) {
  const [bin, design] = [join(out, pins.bitstream.name), join(out, 'design.json')];
  if (!existsSync(bin) && !existsSync(design)) return null;
  try {
    const made = JSON.parse(readFileSync(design));
    if (made.commit === commit && made.bitstream.sha256 === sha256(readFileSync(bin))) return made.bitstream.sha256;
  } catch {
    // One of the two is missing or damaged: the same answer as for another commit.
  }
  return stop('The folder of --out holds a bitstream of another commit, or an incomplete one. It is not replaced: name another folder.');
}

async function run(options, { env, root, limits, say }) {
  const commit = options.commit;
  if (!isCommit(commit) || !options.out) stop(USAGE);
  const at = { ...access(env), limits };
  const from = options.pins ?? PINS;
  const { pins, files } = designAt(root, commit, from);
  const before = earlier(options.out, pins, commit);

  const { runners_online: runners } = await persistently(at, () => json(at, 'GET', '/api/status'));
  if (!isCount(runners)) stop('The build server does not say whether a runner is online. Its version may not fit this script.');
  if (runners === 0) stop('No runner is online on the build server, so nothing would be built. Start it, then run this again.');

  const id = await submit(at, pins, commit);
  say(`Build ${id} of ${commit} is queued.`);
  let build;
  try {
    build = await finished(at, id, pins.seeds);
  } catch (error) {
    const cancelled = await request(at, 'POST', `/api/builds/${id}/cancel`).then(() => true, () => false);
    throw new Failure(`${error.message} Build ${id} ${cancelled ? 'was cancelled.' : 'could not be cancelled; look at it on the server.'}`);
  }
  if (build.state !== 'succeeded') {
    const { step, code, text } = build.stats?.failure ?? {};
    stop(`Build ${id} ended as ${build.state}${isText(step) ? ` in the step ${quoted(step)}` : ''}: ${isText(code) ? `${quoted(code)}, ` : ''}${quoted(text || build.error)}. Its log is on the server. Correct the cause, then build again.`);
  }
  const against = judge(build, pins, commit, from);
  if (against.length > 0) stop(`Build ${id} does not pass the gate, and nothing was kept:\n${against.map((a) => `  - ${a}`).join('\n')}\nCorrect the design. Change ${from} only when the difference is meant, in a reviewed pull request.`);

  const file = build.artifacts.find((a) => posix.basename(a.name) === pins.bitstream.name);
  const bytes = await download(at, id, file);
  if (before !== null) {
    if (before !== file.sha256) stop(`Build ${id} gave another bitstream (${file.sha256}) than the earlier run (${before}) from the same commit. The earlier one is kept. Find out why before you release either.`);
    say(`Build ${id} gave the same bitstream as the earlier run, SHA-256 ${before}. Nothing was replaced.`);
    return;
  }
  const { timing, usage } = build.stats;
  const design = {
    commit,
    top: pins.top,
    interface: pins.interface,
    suite: build.pds_version,
    seeds: build.seeds,
    seed: build.stats.seeds?.best ?? null,
    build: id,
    slack_ps: Object.fromEntries(timing.clocks.map((c) => [c.name, { setup: c.setup_ps, hold: c.hold_ps }])),
    usage: Object.fromEntries(Object.keys(pins.usage_percent).map((name) => [name, usage.find((u) => u.name === name).used])),
    bitstream: { name: pins.bitstream.name, bytes: bytes.length, crc32: crc32(bytes).toString(16).padStart(8, '0'), sha256: file.sha256 },
    files,
  };
  mkdirSync(options.out, { recursive: true });
  // design.json last: a folder without it is known to be incomplete.
  for (const [name, content] of [[pins.bitstream.name, bytes], ['design.json', `${JSON.stringify(design, null, 2)}\n`]]) {
    writeFileSync(join(options.out, `${name}.part`), content);
    renameSync(join(options.out, `${name}.part`), join(options.out, name));
  }
  say(`Build ${id} passed: ${bytes.length} bytes, SHA-256 ${file.sha256}, worst slack ${timing.wns_ps} ps (setup) and ${timing.whs_ps} ps (hold).`);
}

/** The whole program, for the command line and for the tests, which give it their own server and limits. */
export async function main(args, { env = process.env, root = ROOT, limits = {}, out = console.log, err = console.error } = {}) {
  // Whatever a message quotes, the token, the address and the host never get out.
  const url = env.LOGICA_BUILD_SERVER_URL;
  const secrets = [env.LOGICA_BUILD_SERVER_TOKEN?.trim(), url?.trim(), URL.canParse(url ?? '') ? new URL(url).host : '', URL.canParse(url ?? '') ? new URL(url).hostname : ''];
  const clean = (text) => secrets.filter(Boolean).reduce((said, secret) => said.replaceAll(secret, '***'), String(text));
  try {
    let options;
    try {
      options = parseArgs({ args, options: { commit: { type: 'string' }, out: { type: 'string' }, pins: { type: 'string' } } }).values;
    } catch {
      stop(USAGE);
    }
    await run(options, { env, root, limits: { ...LIMITS, ...limits }, say: (text) => out(clean(text)) });
    return 0;
  } catch (error) {
    err(clean(`error: ${error instanceof Failure ? error.message : `something went wrong that this script does not expect: ${error.name}, ${error.code ?? 'no code'}. Do not use what the folder holds.`}`));
    return 1;
  }
}

// Through a symbolic link too: a gate that does nothing and exits with 0 would pass.
if (process.argv[1] && fileURLToPath(import.meta.url) === realpathSync(process.argv[1])) process.exitCode = await main(process.argv.slice(2));

// gateware-build.mjs against a made-up build server: what passes, and every way it must not pass.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, readFileSync, readdirSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { ROOT, designAt, judge, main, readPins, sha256 } from '../gateware-build.mjs';
import { BITSTREAM, PINS, TOKEN, goodBuild, repository, send, server } from './made-up-server.mjs';

const FAST = { request: 20_000, download: 20_000, queue: 60, build: 150, poll: 5, pause: 5, tries: 3 };

/** Runs the program against a server with these answers. Nothing it says may hold the token or the address. */
async function run(t, answers = {}, { env = {}, limits = {}, repo = repository(t), args, url } = {}) {
  const made = await server(t, answers);
  const out = join(repo.root, 'out');
  const said = [];
  const say = (text) => said.push(text);
  const address = url ?? made.url;
  const code = await main(args ?? ['--commit', repo.first, '--out', out], {
    env: { LOGICA_BUILD_SERVER_URL: address, LOGICA_BUILD_SERVER_TOKEN: TOKEN, ...env },
    root: repo.root, limits: { ...FAST, ...limits }, out: say, err: say,
  });
  const text = said.join('\n');
  for (const secret of [TOKEN, address, new URL(address).host]) assert.ok(!text.includes(secret), `the output holds ${secret}: ${text}`);
  const files = existsSync(out) ? readdirSync(out).sort() : [];
  for (const file of files) assert.ok(!readFileSync(join(out, file)).includes(TOKEN), `${file} holds the token`);
  return { code, text, out, files, repo, ...made };
}

async function fails(t, answers, message, options) {
  const result = await run(t, answers, options);
  assert.equal(result.code, 1, result.text);
  assert.match(result.text, message);
  assert.deepEqual(result.files, [], 'a failed run leaves no files');
  return result;
}
const cancelled = (result) => result.asked.includes('POST /api/builds/17/cancel');

test('a build that passes is kept, with what it was made from', async (t) => {
  let polls = 0;
  const states = ['queued', 'fetching', 'waiting_seat', 'building', 'collecting'];
  const result = await run(t, {
    'GET /api/builds/17': (res, _, sent) => send(res, 200, states[polls] ? { id: 17, state: states[polls++] } : goodBuild(sent.git_ref)),
  }, { limits: { queue: 5_000, build: 5_000 } });
  assert.equal(result.code, 0, result.text);
  assert.deepEqual(result.submitted, [{
    project: PINS.project, git_url: PINS.git_url, git_ref: result.repo.first, build_script: PINS.script, pds_version: PINS.suite, seeds: 1, stop_when_met: false,
  }]);
  assert.deepEqual(result.files, ['design.json', PINS.bitstream.name]);
  assert.ok(readFileSync(join(result.out, PINS.bitstream.name)).equals(BITSTREAM));
  const design = JSON.parse(readFileSync(join(result.out, 'design.json')));
  assert.equal(design.commit, result.repo.first);
  assert.equal(design.bitstream.sha256, sha256(BITSTREAM));
  assert.equal(design.interface, 3);
  assert.equal(design.slack_ps.word_clk.hold, 187);
  assert.deepEqual(Object.keys(design.files).sort(), [
    'gateware/made/build_made.tcl', 'gateware/made/constraints/top.fdc', 'gateware/made/rtl/top.v', 'gateware/part/rtl/part.v', 'gateware/release.json',
  ]);
});

test('a repeated run never replaces what is there', async (t) => {
  const first = await run(t);
  const design = readFileSync(join(first.out, 'design.json'), 'utf8');
  const again = await run(t, {}, { repo: first.repo });
  assert.equal(again.code, 0, again.text);
  assert.match(again.text, /same bitstream as the earlier run/);

  const other = Buffer.from(BITSTREAM).fill(1, 0, 4);
  const differs = await run(t, {
    'GET /api/builds/17': (res, _, sent) => {
      const build = goodBuild(sent.git_ref);
      build.artifacts[1].sha256 = sha256(other);
      send(res, 200, build);
    },
    'GET /api/builds/17/artifacts/41': (res) => res.end(other),
  }, { repo: first.repo });
  assert.equal(differs.code, 1);
  assert.match(differs.text, /another bitstream .* The earlier one is kept/);

  const next = first.repo.commit({ 'README.md': 'x' });
  const elsewhere = await run(t, {}, { repo: first.repo, args: ['--commit', next, '--out', first.out] });
  assert.equal(elsewhere.code, 1);
  assert.match(elsewhere.text, /name another folder/);
  assert.deepEqual(elsewhere.submitted, [], 'nothing is built when the result has no place');
  assert.equal(readFileSync(join(first.out, 'design.json'), 'utf8'), design);
  assert.ok(readFileSync(join(first.out, PINS.bitstream.name)).equals(BITSTREAM));

  writeFileSync(join(first.out, 'design.json'), '{');
  assert.match((await run(t, {}, { repo: first.repo })).text, /incomplete one\. It is not replaced/);
});

test('the server cannot be reached, or only for a moment', async (t) => {
  const closed = createServer().listen(0, '127.0.0.1');
  await once(closed, 'listening');
  const url = `http://127.0.0.1:${closed.address().port}`;
  await new Promise((done) => closed.close(done));
  const away = await fails(t, {}, /cannot be reached \(ECONNREFUSED\).*Check that it is running/, { url });
  assert.deepEqual(away.asked, []);
  await fails(t, { 'GET /api/status': () => {} }, /no complete answer within 0\.05 s/, { limits: { request: 50 } });
  await fails(t, { 'GET /api/status': (res) => send(res, 503, '<html>') }, /status 503/);
  const back = await run(t, {
    'GET /api/builds/17': (res, times, sent) => (times < 3 ? res.destroy() : send(res, 200, goodBuild(sent.git_ref))),
  });
  assert.equal(back.code, 0, back.text);
});

test('a server that goes away during the build is not taken for a result', async (t) => {
  const result = await fails(t, { 'GET /api/builds/17': (res) => res.destroy(), 'POST /api/builds/17/cancel': (res) => res.destroy() },
    /cannot be reached.*Build 17 could not be cancelled; look at it on the server/);
  assert.equal(result.asked.filter((a) => a === 'GET /api/builds/17').length, FAST.tries);
});

test('a build is asked for once, also when the answer is lost', async (t) => {
  const result = await fails(t, { 'POST /api/builds': (res) => res.destroy() }, /may have been queued all the same; look on the server first/);
  assert.equal(result.submitted.length, 1);
});

test('no runner, a queue that never moves, a build that never ends', async (t) => {
  const none = await fails(t, { 'GET /api/status': { runners_online: 0 } }, /No runner is online.*Start it/);
  assert.deepEqual(none.submitted, []);
  for (const state of ['queued', 'waiting_seat']) {
    assert.ok(cancelled(await fails(t, { 'GET /api/builds/17': { id: 17, state } }, /still waits after .* Build 17 was cancelled/)));
  }
  assert.ok(cancelled(await fails(t, { 'GET /api/builds/17': { id: 17, state: 'building' } }, /is not done after .* Build 17 was cancelled/)));
  // four placements get four times as long
  const repo = repository(t);
  repo.first = repo.commit({ 'gateware/release.json': JSON.stringify({ ...PINS, seeds: 4 }) });
  const began = Date.now();
  await fails(t, { 'GET /api/builds/17': { id: 17, state: 'building' } }, /is not done after .* 4 placement/, { repo });
  assert.ok(Date.now() - began >= 4 * FAST.build);
});

test('a build that fails says where, on one line, without the address', async (t) => {
  const failure = { step: 'place', code: 'Place-0086', text: `no room\n::error::seen at http://127.0.0.1 with ${TOKEN}` };
  const { text } = await fails(t, { 'GET /api/builds/17': { id: 17, state: 'failed', stats: { failure } } },
    /ended as failed in the step "place": "Place-0086", "no room ::error::seen at .*Correct the cause/);
  assert.ok(!/^::/m.test(text), 'a workflow would take such a line for a command');
  assert.ok(!text.includes('127.0.0.1'));
  await fails(t, { 'GET /api/builds/17': { id: 17, state: 'timed_out', error: 'took too long' } }, /ended as timed_out: "took too long"/);
  await fails(t, { 'GET /api/builds/17': { id: 17, state: 'cancelled' } }, /ended as cancelled: no reason given/);
});

test('answers in an unknown form', async (t) => {
  await fails(t, { 'GET /api/status': (res) => send(res, 200, '<html>') }, /a form this script does not know/);
  await fails(t, { 'GET /api/status': [] }, /a form this script does not know/);
  await fails(t, { 'GET /api/status': { runners: 1 } }, /does not say whether a runner is online/);
  await fails(t, { 'POST /api/builds': { id: '17/../..' } }, /gave it no number/);
  await fails(t, { 'GET /api/builds/17': { id: 18, state: 'succeeded' } }, /another build than the one asked for/);
  assert.ok(cancelled(await fails(t, { 'GET /api/builds/17': { id: 17, state: 'dreaming' } }, /state this script does not know: "dreaming"/)));
  await fails(t, { 'GET /api/builds/17': { id: 17, state: 'succeeded' } }, /does not pass the gate/);
  await fails(t, { 'GET /api/status': (res) => res.writeHead(302, { location: '/elsewhere' }).end() }, /cannot be reached/);
});

test('refusals say what to do, and are not repeated', async (t) => {
  for (const [status, message] of [[401, /make a new one/], [403, /role builder/], [404, /Check "project"/], [422, /status 422: "bad seeds"/]]) {
    const result = await fails(t, { 'POST /api/builds': (res) => send(res, status, { detail: 'bad seeds' }) }, message);
    assert.equal(result.submitted.length, 1);
  }
});

test('downloads that are cut, expired, too long or wrong', async (t) => {
  const file = 'GET /api/builds/17/artifacts/41';
  const short = await fails(t, { [file]: (res) => res.end(BITSTREAM.subarray(0, 1000)) }, /cut off at 1000 of 5000 bytes/);
  assert.equal(short.asked.filter((a) => a === file).length, FAST.tries);
  await fails(t, { [file]: (res) => (res.writeHead(200, { 'content-length': BITSTREAM.length }), res.write(BITSTREAM.subarray(0, 1000), () => res.destroy())) }, /cannot be reached/);
  await fails(t, { [file]: () => {} }, /no complete answer within 0\.05 s/, { limits: { download: 50 } });
  await fails(t, { [file]: (res) => send(res, 404, { detail: 'gone' }) }, /for a new build/);
  await fails(t, { [file]: (res) => send(res, 410, { detail: 'gone' }) }, /has expired/);
  await fails(t, { [file]: (res) => res.end(Buffer.concat([BITSTREAM, Buffer.alloc(1)])) }, /more than the 5000 bytes expected/);
  await fails(t, { [file]: (res) => res.end(Buffer.alloc(BITSTREAM.length)) }, /does not have the SHA-256 the build server lists/);
  const second = await run(t, { [file]: (res, times) => res.end(times === 1 ? BITSTREAM.subarray(0, 1000) : BITSTREAM) });
  assert.equal(second.code, 0, second.text);
});

test('the gate: each thing wrong or missing in the answer is found', () => {
  const commit = 'a'.repeat(40);
  assert.deepEqual(judge(goodBuild(commit), PINS, commit), []);
  const gone = (path) => (b) => {
    const keys = path.split('.');
    delete keys.slice(0, -1).reduce((o, k) => o[k], b)[keys.at(-1)];
  };
  const clock = (b) => b.stats.timing.clocks[1];
  const critical = (b) => b.stats.messages.groups[0];
  const cases = [
    ['another commit', (b) => (b.source.commit = 'b'.repeat(40)), /another commit/],
    ['no commit', gone('source.commit'), /another commit/],
    ['another repository', (b) => (b.source.git_url = 'https://example.invalid/x/y.git'), /our repository/],
    ['an archive', (b) => (b.source.kind = 'archive'), /our repository/],
    ['no source', gone('source'), /our repository/],
    ['another script', (b) => (b.build_script = 'build.tcl'), /did not run/],
    ['a simulation', (b) => (b.kind = 'sim'), /not a build/],
    ['an exit code', (b) => (b.exit_code = 1), /exit code 0/],
    ['no exit code', gone('exit_code'), /exit code 0/],
    ['another suite', (b) => (b.pds_version = 'PDS_2022.2-SP3'), /not built with PDS_2024.2-SP2/],
    ['the suite by default', (b) => (b.pds_version_source = 'default'), /as asked/],
    ['no suite', gone('pds_version'), /no reason given|not built with/],
    ['more seeds', (b) => (b.seeds = 4), /1 seed/],
    ['seeds in the log', (b) => (b.stats.seeds = { best: 1, results: [] }), /1 seed/],
    ['nothing on seeds', gone('stats.seeds'), /does not say so/],
    ['no figures at all', gone('stats'), /no timing report/],
    ["only the router's figures", gone('stats.timing.source'), /no timing report/],
    ['the report of another design', (b) => (b.stats.timing.design = 'other_top'), /no timing report/],
    ['no timing', (b) => (b.stats.timing = null), /no timing report/],
    ['timing missed', (b) => (b.stats.timing.met = false), /Timing is missed/],
    ['negative setup', (b) => (b.stats.timing.wns_ps = -1), /setup -1 ps/],
    ['hold not said', (b) => (b.stats.timing.whs_ps = null), /hold null ps/],
    ['a clock lost', (b) => b.stats.timing.clocks.pop(), /does not have the clock link_clk/],
    ['a clock twice', (b) => b.stats.timing.clocks.push(clock(b)), /does not have the clock logic_clk once/],
    ['a new clock', (b) => b.stats.timing.clocks.push({ ...clock(b), name: 'new_clk' }), /does not know: "new_clk"/],
    ['no clocks', gone('stats.timing.clocks'), /does not have the clock slow_clk/],
    ['a slower clock', (b) => (clock(b).period_ns = 20), /period of 20 ns instead of 10 ns/],
    ['a clock misses setup', (b) => (clock(b).setup_ps = -5), /logic_clk misses timing/],
    ['a clock without hold', (b) => (clock(b).hold_ps = null), /logic_clk misses timing or does not say/],
    ['endpoints that fail', (b) => (clock(b).failing = 3), /3 failing/],
    ['a crossing misses', (b) => b.stats.timing.crossings.push({ from: 'a', to: 'b', setup_ps: -1, hold_ps: null }), /between two clocks/],
    ['a crossing without figures', (b) => b.stats.timing.crossings.push({ from: 'a', to: 'b', setup_ps: null, hold_ps: null }), /between two clocks/],
    ['no crossings said', gone('stats.timing.crossings'), /between two clocks/],
    ['a path misses', (b) => (b.stats.timing.paths[0].met = false), /A path misses/],
    ['no paths', (b) => (b.stats.timing.paths = []), /lists none/],
    ['too full', (b) => (b.stats.usage[0].used = 12276), /12276 of 17536 LUT, more than 70 %/],
    ['no usage', (b) => (b.stats.usage = []), /how many LUT/],
    ['no size of the device', (b) => (b.stats.usage[0].available = 0), /how many LUT/],
    ['errors', (b) => (b.stats.messages.errors = 1), /has errors/],
    ['no messages', gone('stats.messages'), /has errors, or does not say/],
    ['a new critical message', (b) => ((critical(b).code = 'New-0001')), /does not know: "New-0001"/],
    ['a known one with a new text', (b) => (critical(b).examples[1].text = 'A lost constraint'), /does not know: "A lost constraint"/],
    ['a known one more often', (b) => ((critical(b).count = 3), critical(b).examples.push(critical(b).examples[0]), (b.stats.messages.criticals = 4)), /3 critical messages Place-2028 instead of at most 2/],
    ['one whose text is not shown', (b) => critical(b).examples.pop(), /shows 1 of 2/],
    ['criticals left out', (b) => b.stats.messages.groups.shift(), /does not list all/],
    ['no list of them', gone('stats.messages.groups'), /does not list all/],
    ['no bitstream', (b) => b.artifacts.pop(), /0 files named/],
    ['two bitstreams', (b) => b.artifacts.push({ ...b.artifacts[1], name: `old/${PINS.bitstream.name}` }), /2 files named/],
    ['no files', gone('artifacts'), /0 files named/],
    ['another size', (b) => (b.artifacts[1].size = 12), /12 bytes instead of 5000/],
    ['no hash', (b) => (b.artifacts[1].sha256 = null), /no SHA-256/],
  ];
  for (const [name, change, message] of cases) {
    const build = goodBuild(commit);
    change(build);
    assert.match(judge(build, PINS, commit).join('\n'), message, name);
  }
  const several = { ...PINS, seeds: 4 };
  const build = { ...goodBuild(commit), seeds: 4 };
  assert.match(judge(build, several, commit).join(), /4 seed/);
  build.stats.seeds = { best: 2, results: [{ seed: 2, ok: true }] };
  assert.deepEqual(judge(build, several, commit), []);
  const crossed = goodBuild(commit);
  crossed.stats.timing.crossings.push({ from: 'a', to: 'b', setup_ps: 5, hold_ps: 5 }, { from: 'b', to: 'a', setup_ps: 5, hold_ps: null });
  assert.deepEqual(judge(crossed, PINS, commit), []);
});

test('a build that misses the gate is not downloaded', async (t) => {
  const result = await fails(t, {
    'GET /api/builds/17': (res, _, sent) => {
      const build = goodBuild(sent.git_ref);
      Object.assign(build.stats.timing, { met: false, wns_ps: -1215 });
      send(res, 200, build);
    },
  }, /does not pass the gate, and nothing was kept:\n {2}- Timing is missed or not said: setup -1215 ps/);
  assert.ok(!result.asked.some((a) => a.includes('artifacts')));
});

test('the token and the address: needed, checked and never shown', async (t) => {
  await fails(t, {}, /Set LOGICA_BUILD_SERVER_URL and/, { env: { LOGICA_BUILD_SERVER_TOKEN: '' } });
  await fails(t, {}, /not a token/, { env: { LOGICA_BUILD_SERVER_TOKEN: `${TOKEN}\n` } });
  const { text } = await fails(t, {}, /does not accept the token/, { env: { LOGICA_BUILD_SERVER_TOKEN: 'another-token-that-is-wrong' } });
  assert.ok(!text.includes('another-token'));
  for (const [url, message] of [['http://build.example.invalid', /has to start with https/], ['https://me:secret-word@build.example.invalid', /plain address/]]) {
    const result = await fails(t, {}, message, { url });
    assert.ok(!/build\.example|secret-word/.test(result.text));
  }
  await fails(t, {}, /is not an address/, { env: { LOGICA_BUILD_SERVER_URL: 'somewhere' } });
  // An option that does not exist, such as the token on the command line, is not repeated.
  const wrong = await fails(t, {}, /^error: usage/, { args: ['--token', TOKEN] });
  assert.deepEqual(wrong.asked, []);
  await fails(t, {}, /^error: usage/, { args: [TOKEN] });
});

test('from the command line, also through a link', async (t) => {
  const made = await server(t);
  const link = join(repository(t).root, 'link.mjs');
  symlinkSync(join(ROOT, 'scripts/gateware-build.mjs'), link);
  const env = { ...process.env, LOGICA_BUILD_SERVER_URL: made.url, LOGICA_BUILD_SERVER_TOKEN: TOKEN };
  const { code, said } = await new Promise((done) => {
    execFile(process.execPath, [link, '--commit', '0'.repeat(40), '--out', join(link, 'x')], { env }, (error, out, err) => done({ code: error?.code, said: out + err }));
  });
  assert.equal(code, 1);
  assert.match(said, /Fetch the commit/);
  assert.ok(!said.includes(TOKEN) && !said.includes(made.url));
});

test('the design is read from the commit, and only when all of it is understood', async (t) => {
  const { root, commit, first, script } = repository(t);
  const tcl = PINS.script;
  assert.equal(Object.keys(designAt(root, first).files).length, 5);
  writeFileSync(join(root, 'gateware/made/rtl/top.v'), 'not committed');
  assert.deepEqual(designAt(root, first).files['gateware/made/rtl/top.v'], sha256('module made_top; endmodule\n'));
  for (const [files, message] of [
    [{ [tcl]: `${script}add_design $other\n` }, /cannot follow to a file/],
    [{ [tcl]: `${script}foreach f [glob *.v] { add_design $f }\n` }, /cannot follow to a file/],
    [{ [tcl]: `${script}source more.tcl\n` }, /cannot follow to a file/],
    [{ [tcl]: script.replace('../part', '../../../part') }, /cannot follow to a file/],
    [{ [tcl]: script.replace(PINS.top, 'other_top') }, /builds other_top/],
    [{ [tcl]: `compile -top_module ${PINS.top}\n` }, /names no sources/],
    [{ [tcl]: script, 'gateware/part/rtl/part.v': '`include "more.vh"\n' }, /reads a further file/],
    [{ 'gateware/part/rtl/part.v': null }, /has no gateware\/part\/rtl\/part.v/],
  ]) assert.throws(() => designAt(root, commit(files)), message);
});

test('a sourced script of checks is part of the design and brings in nothing further', async (t) => {
  const { root, commit, script } = repository(t);
  const at = (line, files = {}) => designAt(root, commit({ ...files, [PINS.script]: `${script}${line}\n` }));
  const check = 'gateware/made/check.tcl';
  assert.ok(check in at('source "$here/check.tcl"', { [check]: '# Sourced by the build.\nerror "no"\n' }).files);
  assert.throws(() => at('source "$here/missing.tcl"'), /has no gateware\/made\/missing.tcl/);
  for (const inner of ['source other.tcl', 'add_design other.v', 'read "$here/other"']) {
    assert.throws(() => at('source "$here/check.tcl"', { [check]: `${inner}\n` }), /reads a further file/, inner);
  }
  assert.throws(() => at('source "$here/../../../check.tcl"'), /cannot follow to a file/);
});

test('constraints put together from files are followed to each of them', async (t) => {
  const { root, commit, script } = repository(t);
  const line = 'add_constraint "$here/constraints/top.fdc"\n';
  assert.ok(script.includes(line));
  const parts = 'foreach l [lines_of "$here/constraints/top.fdc"] { lappend all $l }\nputs $f [lines_of "$here/other/pins.fdc"]\n';
  const merged = `${parts}add_constraint $merged\n`;
  const pins = { 'gateware/made/other/pins.fdc': 'define_attribute\n' };
  const at = (text) => designAt(root, commit({ ...pins, [PINS.script]: text }));
  assert.ok('gateware/made/other/pins.fdc' in at(script.replace(line, merged)).files);
  assert.equal(Object.keys(at(script.replace(line, merged)).files).length, 6);
  for (const wrong of [
    'add_constraint $merged\n',
    parts,
    merged.replace('top.fdc', '*.fdc'),
    merged.replace('"$here/other/pins.fdc"', '"$here/other/pins.fdc" "$here/rtl/top.v"'),
    merged.replace('$merged', '$other'),
    `puts $f [lines_of "\${here}/other/pins.fdc"]\n${merged}`,
    `puts $f [lines_of [file join $here other pins.fdc]]\n${merged}`,
  ]) assert.throws(() => at(script.replace(line, wrong)), /cannot follow to (a file|files)/, wrong);
});

test('another design is built from pins of its own', async (t) => {
  const repo = repository(t);
  const from = 'gateware/release-other.json';
  const commit = repo.commit({ [from]: JSON.stringify({ ...PINS, interface: 7 }), 'gateware/release.json': 'broken' });
  const out = join(repo.root, 'out');
  const { code, text } = await run(t, { build: goodBuild(commit) }, { repo, args: ['--commit', commit, '--out', out, '--pins', from] });
  assert.equal(code, 0, text);
  const design = JSON.parse(readFileSync(join(out, 'design.json')));
  assert.equal(design.interface, 7);
  assert.ok(from in design.files && !('gateware/release.json' in design.files));
  assert.throws(() => designAt(repo.root, commit), /release\.json is not valid JSON/);
});

test('the pins must be whole', () => {
  assert.throws(() => readPins('{'), /not valid JSON/);
  for (const name of Object.keys(PINS)) assert.throws(() => readPins(JSON.stringify({ ...PINS, [name]: undefined })), new RegExp(`no valid "${name}"`));
  assert.throws(() => readPins(JSON.stringify({ ...PINS, clocks: {} })), /no valid "clocks"/);
  assert.throws(() => readPins(JSON.stringify({ ...PINS, hold: 1 })), /has "hold"/);
});

for (const own of ['gateware/release.json', 'gateware/release-dla16.json']) test(`the repository's own ${own} and its design can be read`, (t) => {
  // From the working copy, so that it holds in a change that is not committed yet.
  const { root, commit } = repository(t);
  const { script } = readPins(readFileSync(join(ROOT, own)));
  const files = Object.fromEntries([own, script].map((path) => [path, readFileSync(join(ROOT, path))]));
  for (const [, path] of files[script].toString().matchAll(/"\$here\/([\w./-]+)"/g)) {
    const full = join(dirname(script), path);
    files[full] = readFileSync(join(ROOT, full));
  }
  assert.equal(Object.keys(designAt(root, commit(files), own).files).length, Object.keys(files).length);
});

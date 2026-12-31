// When the check asks, what it remembers, and that switched off it asks nothing.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { withDownloaded } from '../src/main/downloaded.ts';
import { DOWNLOADED } from '../src/main/released.ts';
import { getter, Refused, sha256 } from '../src/main/releases.ts';
import { createChecker } from '../src/main/updatecheck.ts';
import { release, signingKey } from './support/releases.mjs';

const key = signingKey();
const HOUR = 3_600_000;
const refused = (promise, why) => assert.rejects(promise, (e) => e instanceof Refused && why.test(e.message));

/** A checker against a made-up GitHub whose answer, clock and setting the test turns. */
function setup(file = join(mkdtempSync(join(tmpdir(), 'logica-check-')), 'firmware', 'releases.json')) {
  const world = { now: 100 * HOUR, on: true, releases: [release(key, '0.1.1')], down: false, asked: 0, told: [], log: [] };
  const fetch = async (url) => {
    world.asked++;
    if (world.down) throw new TypeError('fetch failed');
    if (url.endsWith('/list')) return new Response(JSON.stringify(world.releases.map((r) => r.api)));
    const [tag, name] = url.slice('https://github.com/x/'.length).split('/');
    return new Response(world.releases.find((r) => r.api.tag_name === tag).files.get(name));
  };
  const make = (options = {}) =>
    createChecker({
      file,
      get: getter(fetch),
      signer: key.signer,
      url: 'https://api.github.com/list',
      version: '0.4.0',
      now: () => world.now,
      enabled: () => world.on,
      publish: (news) => world.told.push(news),
      log: (level, message) => world.log.push(`${level} ${message}`),
      ...options,
    });
  return { world, make, file };
}

test('asks at the first start, then once a day', async () => {
  const { world, make } = setup();
  const checker = make();
  await checker.due();
  assert.equal(world.asked, 3);
  assert.equal(world.told.at(-1).firmware.version, '0.1.1');
  assert.deepEqual(world.told.at(-1).firmware.models.map((m) => m.tooOld), [false, false]);
  world.now += 23 * HOUR;
  await checker.due();
  // a restart the same day knows it from the file, checked against the key again
  const again = make();
  await again.due();
  assert.equal(world.asked, 3);
  assert.equal(world.told.at(-1).firmware.version, '0.1.1');
  world.now += HOUR;
  await again.due();
  assert.equal(world.asked, 6);
});

test('switched off, nothing is asked and nothing is said, not even on demand', async () => {
  const { world, make } = setup();
  const checker = make();
  await checker.due();
  world.on = false;
  world.now += 100 * HOUR;
  await checker.due();
  assert.equal((await checker.checkNow()).firmware, null);
  assert.equal(world.asked, 3);
  assert.equal(world.told.at(-1).firmware, null);
  await refused(checker.fetch('FNIRSI DLA-32 Plus'), /no firmware release to download/);
});

test('without network the last answer holds; only the person who asked is told why', async () => {
  const { world, make } = setup();
  const checker = make();
  await checker.due();
  world.down = true;
  world.now += 25 * HOUR;
  await checker.due();
  assert.equal(world.told.at(-1).firmware.version, '0.1.1');
  assert.equal(world.told.at(-1).problem, null);
  assert.ok(world.log.some((l) => /^warn .*could not be reached/.test(l)));
  const asked = await checker.checkNow();
  assert.match(asked.problem, /could not be reached/);
});

test('a refused release replaces what was known, and says why', async () => {
  const { world, make } = setup();
  const checker = make();
  await checker.due();
  world.releases = [release(signingKey(), '0.2.0')];
  const news = await checker.checkNow();
  assert.equal(news.firmware, null);
  assert.match(news.problem, /another key/);
});

test('a release that needs a newer Logica is marked', async () => {
  const { world, make } = setup();
  world.releases = [release(key, '0.2.0', { change: (d) => ((d.models[0].needs.logica = '0.5.0'), d) })];
  const news = await make().checkNow();
  assert.deepEqual(news.firmware.models.map((m) => [m.needsLogica, m.tooOld]), [['0.5.0', true], ['0.4.0', false]]);
});

test('a kept answer that was changed, or is not one, is asked for again', async () => {
  const { world, make, file } = setup();
  await make().due();
  writeFileSync(file, readFileSync(file, 'utf8').replace('What is new', 'What is bad'));
  const checker = make();
  assert.equal(checker.news().firmware, null);
  await checker.due();
  assert.equal(world.asked, 6);
  writeFileSync(file, 'not JSON');
  assert.equal(make().news().checkedAt, null);
});

test('two asks at once make one', async () => {
  const { world, make } = setup();
  const checker = make();
  await Promise.all([checker.checkNow(), checker.checkNow(), checker.due()]);
  assert.equal(world.asked, 3);
});

test('a download is kept only when it is the signed package, and only when the person asks', async () => {
  const { world, make, file } = setup();
  const checker = make();
  await refused(checker.fetch('FNIRSI DLA-32 Plus'), /no firmware release to download/);
  await checker.due();
  const asked = world.asked;
  const got = await checker.fetch('FNIRSI DLA-32 Plus');
  assert.equal(world.asked, asked + 1);
  assert.equal(got.path, join(dirname(file), 'logica-dla32-0.1.1.fw'));
  assert.equal(got.version, '0.1.1');
  assert.deepEqual(readFileSync(got.path), world.releases[0].files.get(got.name));
  // a later download that is cut short leaves nothing behind
  world.releases[0].files.set(got.name, Buffer.from('cut'));
  await refused(checker.fetch('FNIRSI DLA-32 Plus'), /not complete/);
  assert.equal(existsSync(got.path), false);
  world.down = true;
  await refused(checker.fetch('FNIRSI DLA-16 Plus'), /could not be reached/);
  await refused(checker.fetch('FNIRSI DLA'), /no firmware release to download/);
  world.on = false;
  await refused(checker.fetch('FNIRSI DLA-32 Plus'), /no firmware release to download/);
});

test('a package for a newer Logica is not downloaded', async () => {
  const { world, make } = setup();
  world.releases = [release(key, '0.2.0', { change: (d) => ((d.models[0].needs.logica = '0.5.0'), d) })];
  const checker = make();
  await checker.due();
  const asked = world.asked;
  await refused(checker.fetch('FNIRSI DLA-32 Plus'), /needs Logica 0\.5\.0 or later; this is 0\.4\.0/);
  assert.equal(world.asked, asked);
});

test('the engine gets the path of a downloaded file only while it is still the signed one', () => {
  const path = join(mkdtempSync(join(tmpdir(), 'logica-dl-')), 'a.fw');
  writeFileSync(path, 'signed');
  const files = new Map([['a.fw', { name: 'a.fw', path, sha256: sha256(Buffer.from('signed')) }]]);
  const input = { device: 'd', path: `${DOWNLOADED}a.fw` };
  assert.deepEqual(withDownloaded('firmware.inspect', input, files), { device: 'd', path });
  assert.equal(withDownloaded('file.open', input, files), input);
  const chosen = { device: 'd', path: '/home/me/x.fw' };
  assert.equal(withDownloaded('firmware.update', chosen, files), chosen);
  assert.equal(withDownloaded('firmware.inspect', undefined, files), undefined);
  assert.throws(() => withDownloaded('firmware.update', { path: `${DOWNLOADED}b.fw` }, files), /not there any more/);
  writeFileSync(path, 'swapped');
  assert.throws(() => withDownloaded('firmware.update', input, files), /was changed on this computer/);
  assert.equal(existsSync(path), false);
  assert.throws(() => withDownloaded('firmware.update', input, files), /not there any more/);
});

test('a newer Logica is said only where the app does not update itself', async () => {
  const app = (tag_name, more = {}) => ({ tag_name, draft: false, prerelease: false, html_url: `https://github.com/x/${tag_name}`, assets: [], ...more });
  const list = [{ api: app('v0.4.0') }, { api: app('v0.5.0') }, { api: app('v0.6.0-rc.1') }, { api: app('v0.7.0', { prerelease: true }) }];
  const told = async (options) => {
    const { world, make } = setup();
    world.releases = list;
    return (await make(options).checkNow()).newer;
  };
  assert.deepEqual(await told({ tellNewer: true }), { version: '0.5.0', page: 'https://github.com/x/v0.5.0' });
  assert.equal(await told({ tellNewer: false }), null);
  assert.equal(await told({ tellNewer: true, version: '0.5.0' }), null);
  assert.equal(await told({ tellNewer: true, version: '0.5.1' }), null);
  assert.equal((await told({ tellNewer: true, version: '0.5.0-rc.1' })).version, '0.5.0');
});

test('the newer Logica is remembered over a restart, and switched off it is not said', async () => {
  const { world, make } = setup();
  world.releases = [{ api: { tag_name: 'v0.5.0', draft: false, prerelease: false, html_url: 'https://github.com/x/v0.5.0', assets: [] } }];
  await make({ tellNewer: true }).due();
  assert.equal(make({ tellNewer: true }).news().newer.version, '0.5.0');
  world.on = false;
  assert.equal(make({ tellNewer: true }).news().newer, null);
});

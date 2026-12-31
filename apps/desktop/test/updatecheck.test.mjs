// When the check asks, what it remembers, and that switched off it asks nothing.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { getter } from '../src/main/releases.ts';
import { createChecker } from '../src/main/updatecheck.ts';
import { release, signingKey } from './support/releases.mjs';

const key = signingKey();
const HOUR = 3_600_000;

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
  const make = () =>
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
  assert.equal(checker.release(), null);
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

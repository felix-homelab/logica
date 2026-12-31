// Which DLA firmware release is used, and everything that keeps one from being used.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { check, checkSignature, download, getter, newest, receive, Refused, SIGNER } from '../src/main/releases.ts';
import { compare } from '../src/main/released.ts';
import { release, signingKey } from './support/releases.mjs';

const key = signingKey();
const BASE = 'https://github.com/x/';

/** GitHub with these releases; `answer` may replace the response for an address. */
function github(releases, answer = () => undefined) {
  const asked = [];
  const fetch = async (url, init) => {
    asked.push({ url, init });
    const own = answer(url);
    if (own) return own;
    if (url.includes('/repos/')) return new Response(JSON.stringify(releases.map((r) => r.api)));
    const [tag, name] = url.slice(BASE.length).split('/');
    const bytes = releases.find((r) => r.api.tag_name === tag)?.files.get(name);
    return bytes ? new Response(bytes) : new Response('', { status: 404 });
  };
  return { get: getter(fetch), asked };
}

const read = async (releases, signer = key.signer) => {
  const got = await receive(github(releases).get);
  return got && check(got, signer);
};
const refused = (promise, why) => assert.rejects(promise, (e) => e instanceof Refused && why.test(e.message));

test('the highest version counts; drafts, pre-releases, candidates and other tags do not', async () => {
  const list = [
    release(key, '0.2.0', { base: BASE }),
    release(key, '0.10.0', { base: BASE }),
    release(key, '0.9.9', { base: BASE }),
  ];
  assert.equal((await read(list)).version, '0.10.0');
  const api = (tag_name, more = {}) => ({ tag_name, draft: false, prerelease: false, assets: [], ...more });
  const others = [api('v9.0.0'), api('dla-bootloader-v9.0.0'), api('dla-firmware-v9.0.0-rc.1'), api('dla-firmware-v9.0.0', { draft: true }), api('dla-firmware-v9.0.0', { prerelease: true })];
  assert.equal(newest(others, 'dla-firmware-v'), null);
  assert.equal(newest(others, 'v').version, '9.0.0');
  assert.equal(await read(others.map((a) => ({ api: a }))), null);
  assert.ok(compare('0.1.0', '0.1.1') < 0 && compare('1.0.0', '0.99.99') > 0 && compare('2.3.4', '2.3.4') === 0);
  assert.throws(() => newest({ message: 'no' }, 'v'), /cannot be read/);
});

test('the request carries nothing but the user agent', async () => {
  const hub = github([release(key, '0.2.0', { base: BASE })]);
  const found = check(await receive(hub.get), key.signer);
  assert.equal(hub.asked.length, 3);
  for (const { init } of hub.asked) {
    assert.deepEqual(init.headers, { 'User-Agent': 'Logica', 'Accept-Language': '*' });
    assert.equal(init.credentials, 'omit');
    assert.equal(init.body, undefined);
  }
  assert.equal(found.news, '### Added\n\n- What is new in 0.2.0.');
  assert.deepEqual(found.packages.map((p) => p.model), ['FNIRSI DLA-32 Plus', 'FNIRSI DLA-16 Plus']);
});

test('names with `experimental`, as 0.1.0 has them, are as good as without', async () => {
  const found = await read([release(key, '0.1.0', { base: BASE, experimental: true })]);
  assert.equal(found.packages[1].name, 'logica-dla16-0.1.0-experimental.fw');
});

test('a signature of another key, another namespace or another text is refused', async () => {
  const good = release(key, '0.2.0', { base: BASE });
  const with_ = (name, bytes) => ({ api: { ...good.api, assets: good.api.assets.map((a) => (a.name === name ? { ...a, size: bytes.length } : a)) }, files: new Map([...good.files, [name, bytes]]) });
  const sig = 'logica-dla-0.2.0.json.sig';
  const json = good.files.get('logica-dla-0.2.0.json');
  await refused(read([good], signingKey().signer), /another key/);
  await refused(read([good], SIGNER), /another key/);
  await refused(read([with_(sig, Buffer.from(key.sign(json, 'git')))]), /not one for a firmware release/);
  await refused(read([with_('logica-dla-0.2.0.json', Buffer.concat([json, Buffer.from(' ')]))]), /changed after it was signed/);
  for (const damaged of ['', 'not a signature', '-----BEGIN SSH SIGNATURE-----\nU1NIU0lH\n-----END SSH SIGNATURE-----\n', good.files.get(sig).toString().replace(/\n.{20}/, '\n')]) {
    await refused(read([with_(sig, Buffer.from(damaged))]), /signature/i);
  }
  const unsigned = { ...good, api: { ...good.api, assets: good.api.assets.filter((a) => a.name !== sig) } };
  await refused(read([unsigned]), /has no file logica-dla-0\.2\.0\.json\.sig/);
});

test('a signed description that does not fit its release is refused', async () => {
  const made = (change) => release(key, '0.2.0', { base: BASE, change: (d) => (change(d), d) });
  const [one, two] = ['FNIRSI DLA-32 Plus', 'FNIRSI DLA-16 Plus'];
  const cases = [
    [(d) => (d.schema = 2), /Update Logica first/],
    [(d) => (d.tag = 'dla-firmware-v0.1.0'), /not for the release dla-firmware-v0\.2\.0/],
    [(d) => (d.version = '0.3.0'), /is for firmware 0\.3\.0/],
    [(d) => (d.models = []), /no package for an analyser/],
    [(d) => (d.models = [{ ...d.models[0], model: 'FNIRSI DLA-64 Plus' }]), /no package for an analyser/],
    [(d) => (d.models[0].model = two), new RegExp(`package for the ${two} that fits`)],
    [(d) => (d.models[0].package.name = 'logica-dla32-0.1.0.fw'), new RegExp(`package for the ${one}`)],
    [(d) => (d.models[0].package.name = '../../logica-dla32-0.2.0.fw'), /fits it/],
    [(d) => (d.models[0].package.sha256 = 'abc'), /fits it/],
    [(d) => (d.models[0].package.bytes = 1 << 30), /fits it/],
    [(d) => delete d.models[0].needs, /fits it/],
    [(d) => (d.models[0].package.bytes += 1), /does not hold logica-dla32-0\.2\.0\.fw as described/],
  ];
  for (const [change, why] of cases) await refused(read([made(change)]), why);
  // fields a later release adds are ignored
  assert.equal((await read([made((d) => (d.more = { later: true }))])).version, '0.2.0');
});

test('a package is taken only whole and with the signed SHA-256', async () => {
  const good = release(key, '0.2.0', { base: BASE });
  const [pack] = (await read([good])).packages;
  const bytes = good.files.get(pack.name);
  assert.deepEqual(await download(github([good]).get, pack), bytes);
  const answers = (body) => github([good], (url) => (url === pack.url ? new Response(body) : undefined)).get;
  await refused(download(answers(bytes.subarray(0, 5)), pack), /not complete: 5 of/);
  await refused(download(answers(Buffer.alloc(bytes.length)), pack), /SHA-256 differs/);
  await refused(download(answers(Buffer.alloc(bytes.length + 1)), pack), /more than expected/);
  const cut = new ReadableStream({ start: (c) => c.enqueue(bytes.subarray(0, 3)), pull: (c) => c.error(new Error('reset')) });
  await refused(download(answers(cut), pack), /stopped before the end/);
  await refused(download(github([good]).get, { ...pack, url: 'https://example.com/a.fw' }), /outside GitHub/);
});

test('no network, the rate limit and an error of GitHub each say why', async () => {
  const offline = getter(async () => {
    throw new TypeError('fetch failed');
  });
  await refused(receive(offline), /could not be reached/);
  for (const status of [403, 429]) await refused(receive(getter(async () => new Response('', { status }))), /used up/);
  await refused(receive(getter(async () => new Response('', { status: 500 }))), /error 500/);
  await refused(receive(getter(async () => new Response('<html>'))), /cannot be read/);
});

test("the maintainer's signature of the published 0.1.0 is accepted with the key in the app", () => {
  const at = (name) => readFileSync(new URL(`./fixtures/dla-firmware-0.1.0/${name}`, import.meta.url));
  const got = {
    release: JSON.parse(at('release.json')),
    version: '0.1.0',
    description: at('logica-dla-0.1.0.json').toString('utf8'),
    signature: at('logica-dla-0.1.0.json.sig').toString('utf8'),
  };
  const found = check(got);
  assert.deepEqual(
    found.packages.map((p) => [p.name, p.needsLogica]),
    [['logica-dla32-0.1.0.fw', '0.3.1'], ['logica-dla16-0.1.0-experimental.fw', '0.4.0']],
  );
  assert.equal(newest([{ ...got.release }], 'dla-firmware-v').version, '0.1.0');
  assert.throws(() => checkSignature(Buffer.from(got.description.replace('0.1.0', '0.9.0')), got.signature, SIGNER), /changed after/);
});

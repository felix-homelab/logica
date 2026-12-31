// The DLA firmware releases on GitHub (ADR 0025): which one is the newest, whether the maintainer
// signed its description, and whether its files are the ones described. No Electron here: main
// passes the request function in, so all of it is tested on its own.
//
// Nothing in a request says anything about the person or the analyser: it asks GitHub for the list
// of releases and for their files, as `Logica`, and nothing else.
import { createHash, createPublicKey, verify } from 'node:crypto';

/** The maintainer's public key, the one that signs the release tags. It is never fetched. */
export const SIGNER = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICZoxJYegIIZmXcNTW1ueX+j1vgcJnm7D3UYyLiSYvYl';
export const NAMESPACE = 'logica-dla-firmware';
export const RELEASES = 'https://api.github.com/repos/felix-homelab/logica/releases?per_page=100';

/** The models a package is made for, as the drivers name them, and what its file names call them. */
const MODELS: Record<string, string> = { 'FNIRSI DLA-32 Plus': 'dla32', 'FNIRSI DLA-16 Plus': 'dla16' };

/** The largest answer of each kind; a package is under 1 MB today. */
const LIMIT = { list: 4 << 20, description: 256 << 10, signature: 8 << 10, package: 16 << 20 };

/** Why a release, or an answer of GitHub, is not used: a sentence for the person. */
export class Refused extends Error {}

const refuse = (why: string): never => {
  throw new Refused(why);
};

// ---- the signature ----

/** The next length-prefixed string of SSH's wire format, and what follows it. */
function take(from: Buffer): [Buffer, Buffer] {
  const length = from.length >= 4 ? from.readUInt32BE(0) : Infinity;
  if (length > from.length - 4) refuse('The signature of the firmware release is damaged.');
  return [from.subarray(4, 4 + length), from.subarray(4 + length)];
}

const wire = (part: Buffer): Buffer => {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(part.length);
  return Buffer.concat([length, part]);
};

/**
 * Checks what `ssh-keygen -Y sign -n logica-dla-firmware` wrote for `message` against the public
 * key `signer` (an ed25519 key as in an `authorized_keys` line).
 */
export function checkSignature(message: Buffer, signature: string, signer: string): void {
  const armour = /^-----BEGIN SSH SIGNATURE-----\r?\n([A-Za-z0-9+/=\r\n]+)-----END SSH SIGNATURE-----\s*$/.exec(signature);
  const blob = Buffer.from(armour?.[1] ?? '', 'base64');
  if (blob.subarray(0, 6).toString() !== 'SSHSIG' || blob.length < 10 || blob.readUInt32BE(6) !== 1) refuse('The signature of the firmware release is damaged.');
  const [key, afterKey] = take(blob.subarray(10));
  const [namespace, afterNamespace] = take(afterKey);
  const [reserved, afterReserved] = take(afterNamespace);
  const [hash, afterHash] = take(afterReserved);
  const [signed] = take(afterHash);
  const expected = Buffer.from(signer.split(' ')[1] ?? '', 'base64');
  if (!key.equals(expected)) refuse("The firmware release is signed with another key than the maintainer's.");
  if (namespace.toString() !== NAMESPACE) refuse('The signature is not one for a firmware release.');
  const algorithm = hash.toString();
  if (algorithm !== 'sha512' && algorithm !== 'sha256') refuse('The signature of the firmware release is damaged.');
  const [type, rest] = take(expected);
  const [point] = take(rest);
  const [signedType, afterType] = take(signed);
  const [value] = take(afterType);
  if (type.toString() !== 'ssh-ed25519' || signedType.toString() !== 'ssh-ed25519') refuse('The signature of the firmware release is damaged.');
  const publicKey = createPublicKey({ key: { kty: 'OKP', crv: 'Ed25519', x: point.toString('base64url') }, format: 'jwk' });
  const digest = createHash(algorithm).update(message).digest();
  const data = Buffer.concat([Buffer.from('SSHSIG'), wire(namespace), wire(reserved), wire(hash), wire(digest)]);
  if (!verify(null, data, publicKey, value)) refuse('The signature does not fit the description of the firmware release: it was changed after it was signed.');
}

// ---- versions and releases ----

const VERSION = /^(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})$/;

export const isVersion = (v: unknown): v is string => typeof v === 'string' && VERSION.test(v);

/** Below zero when `a` is the lower version. Both are `X.Y.Z`. */
export function compare(a: string, b: string): number {
  const [x, y] = [a, b].map((v) => v.split('.').map(Number)) as [number[], number[]];
  return x[0]! - y[0]! || x[1]! - y[1]! || x[2]! - y[2]!;
}

export interface Asset {
  name: string;
  browser_download_url: string;
  size: number;
}

export interface Release {
  tag_name: string;
  html_url: string;
  assets: Asset[];
}

/**
 * The release with the highest version among those tagged `<prefix>X.Y.Z` exactly. Drafts,
 * pre-releases (a release is withdrawn by marking it as one) and candidates do not count.
 */
export function newest(list: unknown, prefix: 'v' | 'dla-firmware-v'): { release: Release; version: string } | null {
  if (!Array.isArray(list)) refuse("GitHub's list of releases cannot be read.");
  let best: { release: Release; version: string } | null = null;
  for (const r of list as (Partial<Release> & { draft?: unknown; prerelease?: unknown })[]) {
    if (!r || r.draft !== false || r.prerelease !== false || typeof r.tag_name !== 'string' || !r.tag_name.startsWith(prefix)) continue;
    const version = r.tag_name.slice(prefix.length);
    if (!isVersion(version) || (best && compare(version, best.version) <= 0)) continue;
    const assets = (Array.isArray(r.assets) ? r.assets : []).filter((a) => typeof a?.name === 'string' && typeof a.browser_download_url === 'string');
    best = { release: { tag_name: r.tag_name, html_url: String(r.html_url ?? ''), assets }, version };
  }
  return best;
}

// ---- the description ----

export interface Package {
  model: string;
  /** The Logica that reads this package. */
  needsLogica: string;
  name: string;
  bytes: number;
  sha256: string;
  url: string;
}

/** A firmware release whose description the maintainer signed. */
export interface FirmwareRelease {
  version: string;
  /** The release's page on GitHub. */
  page: string;
  /** Its changelog section, shown as text. */
  news: string;
  packages: Package[];
}

/**
 * What the signed `description` of `release` says, after the signature, the tag, the version and
 * every package's model, name and size agree; throws Refused with the reason otherwise. A field a
 * later release adds is ignored, and so is a model this Logica does not know.
 */
export function readRelease(release: Release, version: string, description: Buffer, signature: string, signer: string): FirmwareRelease {
  checkSignature(description, signature, signer);
  const later = 'This firmware release is described in a way this Logica does not know. Update Logica first.';
  let said: Record<string, unknown>;
  try {
    said = JSON.parse(description.toString('utf8')) as Record<string, unknown>;
  } catch {
    return refuse(later);
  }
  if (said?.schema !== 1) refuse(later);
  if (said.tag !== release.tag_name || said.version !== version) {
    refuse(`The signed description is for firmware ${String(said.version)}, not for the release ${release.tag_name} it is in.`);
  }
  const packages: Package[] = [];
  for (const entry of Array.isArray(said.models) ? (said.models as Record<string, any>[]) : []) {
    const model = String(entry?.model);
    const short = MODELS[model];
    if (!short) continue;
    const { name, bytes, sha256 } = (entry.package ?? {}) as Record<string, unknown>;
    // the DLA-16 Plus's files of 0.1.0 have `experimental` in their names
    const named = typeof name === 'string' && (name === `logica-${short}-${version}.fw` || name === `logica-${short}-${version}-experimental.fw`);
    const sized = Number.isInteger(bytes) && (bytes as number) > 0 && (bytes as number) <= LIMIT.package;
    const needsLogica: unknown = entry.needs?.logica;
    if (!named || !sized || typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sha256) || !isVersion(needsLogica)) {
      refuse(`The signed description of firmware ${version} does not describe a package for the ${model} that fits it.`);
    }
    const asset = release.assets.find((a) => a.name === name);
    if (!asset || asset.size !== bytes) refuse(`The release ${release.tag_name} does not hold ${String(name)} as described.`);
    packages.push({ model, needsLogica: needsLogica as string, name: name as string, bytes: bytes as number, sha256: sha256 as string, url: asset!.browser_download_url });
  }
  if (packages.length === 0) refuse(`Firmware ${version} has no package for an analyser this Logica knows.`);
  return { version, page: release.html_url, news: typeof said.news === 'string' ? said.news : '', packages };
}

// ---- asking GitHub ----

/** The body at `url`, at most `limit` bytes of it, or a Refused that says why there is none. */
export type Get = (url: string, limit: number) => Promise<Buffer>;

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

/** Requests over `fetch`. Only addresses that start with one of `allowed` are asked. */
export function getter(fetch: Fetch, allowed: string[] = ['https://api.github.com/', 'https://github.com/']): Get {
  return async (url, limit) => {
    if (!allowed.some((start) => url.startsWith(start))) refuse(`The release names a file outside GitHub (${url}).`);
    let response: Response;
    try {
      response = await fetch(url, {
        // all that is sent besides the address; `*` keeps the computer's languages out of it
        headers: { 'User-Agent': 'Logica', 'Accept-Language': '*' },
        credentials: 'omit',
        cache: 'no-store',
        signal: AbortSignal.timeout(60_000),
      });
    } catch {
      return refuse('GitHub could not be reached. Check the network connection.');
    }
    if (response.status === 403 || response.status === 429) {
      refuse('GitHub takes only so many requests an hour from one internet address, and they are used up. Try again later.');
    }
    if (!response.ok) refuse(`GitHub answered with the error ${response.status}.`);
    const parts: Uint8Array[] = [];
    let length = 0;
    try {
      for await (const part of response.body as unknown as AsyncIterable<Uint8Array>) {
        length += part.length;
        if (length > limit) break;
        parts.push(part);
      }
    } catch {
      refuse('The download stopped before the end. Try again.');
    }
    if (length > limit) refuse('GitHub sent more than expected, so none of it is used.');
    return Buffer.concat(parts);
  };
}

/** A signed description as it was received, kept so that it can be checked again later. */
export interface Received {
  release: Release;
  version: string;
  description: string;
  signature: string;
}

/** The description and signature of the newest firmware release in GitHub's list, unchecked; null without one. */
export async function receive(get: Get, url = RELEASES): Promise<Received | null> {
  let list: unknown;
  const body = await get(url, LIMIT.list);
  try {
    list = JSON.parse(body.toString('utf8'));
  } catch {
    refuse("GitHub's list of releases cannot be read.");
  }
  const found = newest(list, 'dla-firmware-v');
  if (!found) return null;
  const { release, version } = found;
  const file = async (name: string, limit: number): Promise<string> => {
    const asset = release.assets.find((a) => a.name === name);
    if (!asset) refuse(`Firmware ${version} has no file ${name}, so it is not used: every release is signed.`);
    return (await get(asset!.browser_download_url, limit)).toString('utf8');
  };
  const description = await file(`logica-dla-${version}.json`, LIMIT.description);
  const signature = await file(`logica-dla-${version}.json.sig`, LIMIT.signature);
  return { release, version, description, signature };
}

export const check = (got: Received, signer = SIGNER): FirmwareRelease =>
  readRelease(got.release, got.version, Buffer.from(got.description, 'utf8'), got.signature, signer);

/** The package's bytes, only with the size and SHA-256 the signed description names. */
export async function download(get: Get, pack: Package): Promise<Buffer> {
  const bytes = await get(pack.url, pack.bytes);
  if (bytes.length !== pack.bytes) refuse(`The download of ${pack.name} is not complete: ${bytes.length} of ${pack.bytes} bytes. Try again.`);
  if (sha256(bytes) !== pack.sha256) refuse(`${pack.name} is not the file that was signed: its SHA-256 differs. It is not used.`);
  return bytes;
}

export const sha256 = (bytes: Buffer): string => createHash('sha256').update(bytes).digest('hex');

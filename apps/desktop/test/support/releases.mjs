// Made-up DLA firmware releases, signed with a key made for the test and thrown away with it.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

/** A throwaway ed25519 key: its public line, and signing as the release script does it. */
export function signingKey() {
  const dir = mkdtempSync(join(tmpdir(), 'logica-key-'));
  const key = join(dir, 'key');
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', 'test', '-f', key]);
  let n = 0;
  return {
    signer: readFileSync(`${key}.pub`, 'utf8').trim(),
    sign(message, namespace = 'logica-dla-firmware') {
      const file = join(dir, `message-${++n}`);
      writeFileSync(file, message);
      execFileSync('ssh-keygen', ['-q', '-Y', 'sign', '-f', key, '-n', namespace, file], { stdio: 'pipe' });
      return readFileSync(`${file}.sig`, 'utf8');
    },
  };
}

const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');

/**
 * A release of firmware `version` as GitHub would serve it under `base`: the API's entry and the
 * content of every file. `change` may alter the description before it is signed.
 */
export function release(key, version, { base = 'https://github.com/x/', change = (d) => d, experimental = false } = {}) {
  const tag = `dla-firmware-v${version}`;
  const files = new Map();
  const entry = (short, model) => {
    const name = `logica-${short}-${version}${experimental && short === 'dla16' ? '-experimental' : ''}.fw`;
    // what the pretend DLA of the engine reads as firmware of ours
    const bytes = Buffer.from(`LOGICA-TEST-FIRMWARE ours ${version}`);
    files.set(name, bytes);
    return { model, needs: { logica: '0.4.0', bootloader: '0.1.1' }, package: { name, bytes: bytes.length, sha256: hash(bytes) } };
  };
  const description = change({
    schema: 1,
    tag,
    version,
    models: [entry('dla32', 'FNIRSI DLA-32 Plus'), entry('dla16', 'FNIRSI DLA-16 Plus')],
    news: `### Added\n\n- What is new in ${version}.`,
  });
  const text = Buffer.from(JSON.stringify(description));
  files.set(`logica-dla-${version}.json`, text);
  files.set(`logica-dla-${version}.json.sig`, Buffer.from(key.sign(text)));
  const api = {
    tag_name: tag,
    draft: false,
    prerelease: false,
    html_url: `${base}releases/tag/${tag}`,
    assets: [...files].map(([name, bytes]) => ({ name, size: bytes.length, browser_download_url: `${base}${tag}/${name}` })),
  };
  return { api, files, description };
}

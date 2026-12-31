// A made-up GitHub on this computer with DLA firmware releases signed by a key of the test's own
// (LOGICA_TEST_RELEASES, which only a build that is not packaged reads).
import { createServer, type IncomingHttpHeaders } from 'node:http';
import type { AddressInfo } from 'node:net';
import { release, signingKey } from '../test/support/releases.mjs';

export interface Release {
  api: { tag_name: string };
  files: Map<string, Buffer>;
}

export async function github() {
  const key = signingKey();
  const asked: { path: string; headers: IncomingHttpHeaders }[] = [];
  const state = { releases: [] as Release[] };
  const server = createServer((request, response) => {
    const path = request.url!.slice(1);
    asked.push({ path, headers: request.headers });
    if (path === 'releases') return response.end(JSON.stringify(state.releases.map((r) => r.api)));
    const [tag, name] = path.split('/');
    const bytes = state.releases.find((r) => r.api.tag_name === tag)?.files.get(name!);
    response.statusCode = bytes ? 200 : 404;
    return response.end(bytes);
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
  return {
    asked,
    env: { LOGICA_TEST_RELEASES: base, LOGICA_TEST_SIGNER: key.signer },
    /** Publishes firmware `version`; `change` may alter the description before it is signed. */
    publish(version: string, change?: (description: any) => unknown): void {
      state.releases.push(release(key, version, { base, ...(change ? { change } : {}) }));
    },
    /** Publishes Logica `version`. */
    publishLogica(version: string): void {
      const tag_name = `v${version}`;
      state.releases.push({ api: { tag_name, draft: false, prerelease: false, html_url: `https://github.com/x/${tag_name}`, assets: [] } as Release['api'], files: new Map() });
    },
    /** The files of a published release, for a test to damage. */
    files: (version: string) => state.releases.find((r) => r.api.tag_name === `dla-firmware-v${version}`)!.files,
    close: () => server.close(),
  };
}

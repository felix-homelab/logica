// When Logica asks GitHub for new DLA firmware, and what it remembers (ADR 0025): at start if the
// last time is a day old, then daily, and when the person presses "Check now". The setting "Check
// for updates" governs all three: switched off, nothing is asked and nothing is said. No Electron
// here, so it is tested on its own.
import { readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import type { DownloadedFile } from './downloaded.ts';
import { check, download, newest, receive, Refused, type FirmwareRelease, type Get, type Received } from './releases.ts';
import { compare, isVersion, type FirmwareNews } from './released.ts';

export type { FirmwareNews };

const DAY = 24 * 60 * 60 * 1000;

export interface CheckerOptions {
  /** Where the last answer is kept between runs. */
  file: string;
  get: Get;
  signer: string;
  /** Where GitHub's list of releases is; releases.ts has the real one. */
  url?: string;
  /** This Logica's version. */
  version: string;
  /** Logica does not update itself here, so a newer one is told (ADR 0025). */
  tellNewer?: boolean;
  now?: () => number;
  /** The setting "Check for updates". */
  enabled: () => boolean;
  publish: (news: FirmwareNews) => void;
  log: (level: 'info' | 'warn', message: string) => void;
}

export function createChecker(options: CheckerOptions) {
  const { file, get, signer, url, version, tellNewer, enabled, publish, log, now = Date.now } = options;
  let checkedAt: number | null = null;
  /** The signed description as received, checked again at every start. */
  let kept: Received | null = null;
  let found: FirmwareRelease | null = null;
  /** The newest release of Logica itself, as the same list names it. */
  let logica: FirmwareNews['newer'] = null;
  let problem: string | null = null;
  let running: Promise<void> | null = null;

  try {
    const saved = JSON.parse(readFileSync(file, 'utf8')) as { checkedAt?: unknown; received?: Received | null; logica?: FirmwareNews['newer'] };
    if (typeof saved.checkedAt === 'number' && saved.checkedAt <= now()) checkedAt = saved.checkedAt;
    if (isVersion(saved.logica?.version) && typeof saved.logica.page === 'string') logica = saved.logica;
    if (saved.received) {
      found = check(saved.received, signer);
      kept = saved.received;
    }
  } catch {
    // none yet, or one that does not pass: the next check writes it anew
    checkedAt = null;
  }

  const news = (): FirmwareNews => {
    const on = enabled();
    return {
      firmware:
        on && found
          ? {
              version: found.version,
              page: found.page,
              news: found.news,
              models: found.packages.map((p) => ({ model: p.model, needsLogica: p.needsLogica, tooOld: compare(version, p.needsLogica) < 0 })),
            }
          : null,
      logica: version,
      // a release candidate is older than the release of the same number
      newer: on && tellNewer && logica && (compare(logica.version, version) > 0 || (version.includes('-') && compare(logica.version, version) === 0)) ? logica : null,
      problem: on ? problem : null,
      checkedAt: on ? checkedAt : null,
    };
  };

  const ask = async (byPerson: boolean): Promise<void> => {
    checkedAt = now();
    problem = null;
    let answered = false;
    try {
      const got = await receive(get, url, (list) => {
        const app = newest(list, 'v');
        logica = app && { version: app.version, page: app.release.html_url };
      });
      answered = true;
      found = got && check(got, signer);
      kept = got;
      log('info', found ? `The newest DLA firmware release is ${found.version}.` : 'There is no DLA firmware release.');
    } catch (e) {
      const why = e instanceof Refused ? e.message : `The check failed: ${(e as Error).message}`;
      log('warn', `The check for new DLA firmware: ${why}`);
      // without an answer the last one still holds; an answer that is refused replaces it
      if (answered) found = kept = null;
      if (byPerson || answered) problem = why;
    }
    try {
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, JSON.stringify({ checkedAt, received: kept, logica }));
    } catch (e) {
      log('warn', `The answer of the update check could not be saved: ${String(e)}`);
    }
  };

  /** Asks once at a time; `byPerson` also says why nothing came back. */
  const run = async (byPerson: boolean): Promise<FirmwareNews> => {
    if (enabled()) {
      running ??= ask(byPerson).finally(() => (running = null));
      await running;
    }
    const told = news();
    publish(told);
    return told;
  };

  return {
    news,
    /** Asks if the last time is a day old, and says what is known. Called at start and every hour. */
    async due(): Promise<void> {
      if (enabled() && (checkedAt === null || now() - checkedAt >= DAY)) await run(false);
      else publish(news());
    },
    /** "Check now" in the settings. */
    checkNow: () => run(true),
    /**
     * The person asked for the package for `model`: downloads it beside the cache file and keeps it
     * only when it is the signed one. Throws Refused with the reason.
     */
    async fetch(model: string): Promise<DownloadedFile & { version: string }> {
      const release = enabled() ? found : null;
      const pack = release?.packages.find((p) => p.model === model);
      if (!release || !pack) throw new Refused('There is no firmware release to download for this analyser. Check for updates in the settings.');
      if (compare(version, pack.needsLogica) < 0) {
        throw new Refused(`Firmware ${release.version} needs Logica ${pack.needsLogica} or later; this is ${version}. Update Logica first.`);
      }
      const path = join(dirname(file), pack.name);
      // an earlier download does not outlive one that fails
      rmSync(path, { force: true });
      const bytes = await download(get, pack);
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, bytes);
      log('info', `Downloaded ${pack.name} and checked it against the signed description.`);
      return { name: pack.name, path, sha256: pack.sha256, version: release.version };
    },
  };
}

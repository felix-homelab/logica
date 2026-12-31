// When Logica asks GitHub for new DLA firmware, and what it remembers (ADR 0025): at start if the
// last time is a day old, then daily, and when the person presses "Check now". The setting "Check
// for updates" governs all three: switched off, nothing is asked and nothing is said. No Electron
// here, so it is tested on its own.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname } from 'node:path';
import { check, receive, Refused, type FirmwareRelease, type Get, type Received } from './releases.ts';
import { compare, type FirmwareNews } from './released.ts';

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
  now?: () => number;
  /** The setting "Check for updates". */
  enabled: () => boolean;
  publish: (news: FirmwareNews) => void;
  log: (level: 'info' | 'warn', message: string) => void;
}

export function createChecker(options: CheckerOptions) {
  const { file, get, signer, url, version, enabled, publish, log, now = Date.now } = options;
  let checkedAt: number | null = null;
  /** The signed description as received, checked again at every start. */
  let kept: Received | null = null;
  let found: FirmwareRelease | null = null;
  let problem: string | null = null;
  let running: Promise<void> | null = null;

  try {
    const saved = JSON.parse(readFileSync(file, 'utf8')) as { checkedAt?: unknown; received?: Received | null };
    if (typeof saved.checkedAt === 'number' && saved.checkedAt <= now()) checkedAt = saved.checkedAt;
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
      problem: on ? problem : null,
      checkedAt: on ? checkedAt : null,
    };
  };

  const ask = async (byPerson: boolean): Promise<void> => {
    checkedAt = now();
    problem = null;
    let answered = false;
    try {
      const got = await receive(get, url);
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
      writeFileSync(file, JSON.stringify({ checkedAt, received: kept }));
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
    /** The release the person may download from, with where its files are; null while switched off. */
    release: (): FirmwareRelease | null => (enabled() ? found : null),
  };
}

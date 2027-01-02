// Starting the app for a test, and talking MCP to it as an agent would (over HTTP, with the token
// from the lock file).
import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { promisify } from 'node:util';
import { _electron as electron, type ElectronApplication, type Locator, type Page } from '@playwright/test';

export const repo = resolve(__dirname, '..', '..', '..');
export const fixture = (name: string): string => join(repo, 'fixtures', name);

// built once, then started directly: `cargo run` on Windows runs the program as its own child,
// which killing cargo leaves running (still listening), so a test could not make it go away
let built: Promise<string> | null = null;
function program(): Promise<string> {
  built ??= promisify(execFile)('cargo', ['build', '-q', '-p', 'logica-vla'], { cwd: repo, timeout: 600_000 }).then(() =>
    join(repo, 'target', 'debug', process.platform === 'win32' ? 'logica-vla.exe' : 'logica-vla'),
  );
  return built;
}

/** Starts the virtual analyser on a free port (built by cargo first); resolves with its address. */
export async function analyser(extra: string[] = []): Promise<{ at: string; proc: ChildProcess }> {
  const proc = spawn(await program(), ['--listen', '127.0.0.1:0', '--seed', '5', ...extra], { cwd: repo });
  return new Promise((resolve, reject) => {
    let out = '';
    const timer = setTimeout(() => reject(new Error(`logica-vla did not start within 3 minutes: ${out}`)), 180_000);
    proc.stdout?.on('data', (b: Buffer) => {
      out += String(b);
      const m = /Listening on (\S+)\./.exec(out);
      if (m?.[1]) {
        clearTimeout(timer);
        resolve({ at: m[1], proc });
      }
    });
    proc.stderr?.on('data', (b: Buffer) => (out += String(b)));
    proc.on('exit', (code) => reject(new Error(`logica-vla ended (${code}): ${out}`)));
  });
}

export interface Running {
  app: ElectronApplication;
  page: Page;
  dataDir: string;
}

export interface StartOptions {
  env?: Record<string, string>;
  /** Reuse a data folder (settings, window size, lock file) instead of a fresh one. */
  dataDir?: string;
  /** Keep the window size the app chooses (restored from the last run). */
  keepSize?: boolean;
}

/** The built app with its own, fresh data folder; `files` are opened as from a double-click. */
export async function start(files: string[] = [], options: StartOptions = {}): Promise<Running> {
  const env = options.env ?? {};
  const dataDir = options.dataDir ?? mkdtempSync(join(tmpdir(), 'logica-e2e-'));
  const extra = process.platform === 'linux' && process.env.LOGICA_SMOKE_NO_SANDBOX === '1' ? ['--no-sandbox'] : [];
  const app = await electron.launch({
    args: [resolve(__dirname, '..'), ...extra, ...files],
    // USB analysers stay out unless a test asks for them, so an attached one changes nothing
    env: { ...process.env, LOGICA_USB: '0', LOGICA_DATA_DIR: dataDir, ...env } as Record<string, string>,
  });
  const page = await app.firstWindow();
  // the same layout on every machine, whatever its screen (CI runners have small ones); the
  // narrow-window test makes its own size
  if (!options.keepSize) {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.setSize(1440, 900));
    // the size arrives later on Linux: a test that measured the page before it would click where
    // things were, not where they are
    const size = () =>
      app.evaluate(({ BrowserWindow }) => {
        const w = BrowserWindow.getAllWindows()[0];
        return { outer: w?.getSize()[0] ?? 0, content: w?.getContentSize()[0] ?? 0 };
      });
    const until = async (done: () => Promise<boolean>): Promise<void> => {
      for (const end = Date.now() + 5000; Date.now() < end && !(await done()); ) await new Promise((r) => setTimeout(r, 50));
    };
    // a screen smaller than that keeps the window smaller, so neither wait fails the start
    await until(async () => (await size()).outer === 1440);
    await until(async () => (await page.evaluate(() => window.innerWidth)) === (await size()).content);
  }
  // the native "unsaved changes" prompt cannot be clicked in a test: record it and answer
  // "close without saving" (or what a test sets in __promptAnswer)
  await app.evaluate(({ dialog }) => {
    const g = globalThis as unknown as { __prompts: unknown[]; __promptAnswer: number };
    g.__prompts = [];
    g.__promptAnswer = 0;
    dialog.showMessageBoxSync = ((...args: unknown[]) => {
      g.__prompts.push(args[args.length - 1]);
      return g.__promptAnswer;
    }) as typeof dialog.showMessageBoxSync;
  });
  await page.waitForSelector('.app, .boot');
  return { app, page, dataDir };
}

/** A minimal MCP client over Streamable HTTP, as `logica mcp` relays for an agent. */
export class Agent {
  private session: string | null = null;
  private id = 1;
  constructor(
    private port: number,
    private token: string,
    readonly name: string,
  ) {}

  static async connect(dataDir: string, name: string): Promise<Agent> {
    const deadline = Date.now() + 15_000;
    for (;;) {
      try {
        const lock = JSON.parse(readFileSync(join(dataDir, 'logica.lock'), 'utf8')) as { port: number; token: string };
        const a = new Agent(lock.port, lock.token, name);
        await a.request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name, version: '1' } });
        await a.post({ jsonrpc: '2.0', method: 'notifications/initialized' });
        return a;
      } catch (e) {
        if (Date.now() > deadline) throw e;
        await new Promise((r) => setTimeout(r, 200));
      }
    }
  }

  private async post(body: unknown): Promise<unknown> {
    const headers: Record<string, string> = {
      authorization: `Bearer ${this.token}`,
      'content-type': 'application/json',
      accept: 'application/json, text/event-stream',
    };
    if (this.session) {
      headers['mcp-session-id'] = this.session;
      headers['mcp-protocol-version'] = '2025-06-18';
    }
    const r = await fetch(`http://127.0.0.1:${this.port}/mcp`, { method: 'POST', headers, body: JSON.stringify(body) });
    if (!r.ok && r.status !== 202) throw new Error(`MCP answered HTTP ${r.status}: ${await r.text()}`);
    this.session ??= r.headers.get('mcp-session-id');
    const text = await r.text();
    if (!text) return null;
    if ((r.headers.get('content-type') ?? '').startsWith('text/event-stream')) {
      const data = text
        .split('\n')
        .filter((l) => l.startsWith('data:'))
        .map((l) => l.slice(5).trim())
        .filter(Boolean)
        .map((d) => JSON.parse(d) as { id?: number });
      return data.find((d) => d.id !== undefined) ?? null;
    }
    return JSON.parse(text);
  }

  async request(method: string, params: unknown): Promise<{ result?: unknown; error?: { message: string } }> {
    return (await this.post({ jsonrpc: '2.0', id: this.id++, method, params })) as { result?: unknown; error?: { message: string } };
  }

  /** Calls a tool and returns its text; throws on a tool error. */
  async tool(name: string, args: Record<string, unknown>): Promise<string> {
    const r = await this.request('tools/call', { name, arguments: args });
    const res = r.result as { content: { text?: string }[]; isError?: boolean } | undefined;
    if (!res) throw new Error(r.error?.message ?? 'no result');
    const text = res.content.map((c) => c.text ?? '').join('\n');
    if (res.isError) throw new Error(text);
    return text;
  }

  /** Runs a command of the command API through `run_command` and returns its output. */
  async command<T>(command: string, input: Record<string, unknown>): Promise<T> {
    const r = await this.request('tools/call', { name: 'run_command', arguments: { command, input } });
    const res = r.result as { content: { text?: string }[]; structuredContent?: unknown; isError?: boolean } | undefined;
    if (!res || res.isError || res.structuredContent === undefined) throw new Error(r.error?.message ?? res?.content.map((c) => c.text ?? '').join('\n') ?? 'no result');
    return res.structuredContent as T;
  }
}

/**
 * Sets cursor A at a place of the window: "Measure a stretch" on, one click, and Escape, which
 * stops measuring and keeps what was placed.
 */
export async function setCursorA(page: Page, x: number, y: number): Promise<void> {
  const tool = page.getByRole('toolbar', { name: 'Waveform' }).getByRole('button', { name: 'Measure a stretch' });
  if ((await tool.getAttribute('aria-pressed')) !== 'true') await tool.click();
  await page.mouse.click(x, y);
  await page.locator('.wave__canvas').press('Escape');
}

/**
 * "Decoders" in the toolbar, then every find added: opening the panel looks for protocols and
 * only lists what it found, and a find becomes a decoder when it is added.
 */
export async function findAndAdd(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Decoders', exact: true }).click();
  const insp = page.getByRole('complementary', { name: 'Inspector' });
  const finds = insp.getByRole('list', { name: 'Protocols found' });
  await finds.locator(':scope > li').first().waitFor();
  const all = insp.getByRole('button', { name: /^Add all/ });
  if (await all.count()) await all.click();
  else await finds.getByRole('button', { name: /^Add / }).first().click();
}

/**
 * The box of `target` once the layout has stopped moving it: the same position and size over
 * several animation frames in a row. A drag started from a box measured while the window, the
 * rows or the inspector were still being laid out (as happens on a busy machine) grabs the
 * wrong place or the wrong starting height.
 */
export async function settledBox(target: Locator, frames = 5): Promise<{ x: number; y: number; width: number; height: number }> {
  const handle = await target.elementHandle();
  if (!handle) throw new Error('settledBox: the element is not there');
  await handle.evaluate(
    (el, need) =>
      new Promise<void>((done) => {
        let last = '';
        let same = 0;
        const tick = () => {
          const r = el.getBoundingClientRect();
          const now = `${r.x},${r.y},${r.width},${r.height}`;
          same = now === last ? same + 1 : 0;
          last = now;
          if (same >= need) done();
          else requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }),
    frames,
  );
  const box = await target.boundingBox();
  if (!box) throw new Error('settledBox: the element has no box');
  return box;
}

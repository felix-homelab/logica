// The engine process (docs/architecture.md): a thin Node host around the Rust engine's Node-API module. It
// answers commands arriving on each window's MessagePort, passes the engine's events to every
// window, and serves MCP for agents when the settings say so (docs/user/mcp.md, ADR 0007). It tells the main
// process when it is ready, or why it could not start; main restarts it if it ends unexpectedly.
import { createRequire } from 'node:module';
import type { MessagePortMain } from 'electron';
import { withDownloaded, type DownloadedFile } from '../main/downloaded';

interface NativeEngine {
  apiVersion(): string;
  execute(actor: string, command: string, input: string): Promise<string>;
  nextEvents(timeoutMs: number): Promise<string>;
  startMcp(dataDir: string): number;
  stopMcp(): void;
  shutdown(limitMs: number, promised: string[]): Promise<string>;
  keepCaptures(): Promise<string>;
  removeWorkingFiles(): Promise<void>;
  clearLeftovers(dataDir: string): Promise<string>;
  writingFiles(): boolean;
  capturing(): boolean;
}

interface Native {
  LogicaEngine: new (workDir: string, cacheMb?: number) => NativeEngine;
}

const parent = (process as unknown as { parentPort: Electron.ParentPort }).parentPort;

/** Tells main the engine cannot start, and why; main shows it and does not retry. */
function fatal(message: string): never {
  console.error(`The engine could not start: ${message}`);
  parent.postMessage({ type: 'fatal', message });
  // give the message time to leave before ending
  setTimeout(() => process.exit(2), 100);
  throw new Error(message);
}

// anything unexpected ends the process; main logs it and starts a new one
process.on('uncaughtException', (e) => {
  console.error(`The engine host failed: ${e.stack ?? e.message}`);
  process.exit(1);
});
process.on('unhandledRejection', (e) => {
  console.error(`The engine host failed: ${e instanceof Error ? (e.stack ?? e.message) : String(e)}`);
  process.exit(1);
});

const nativePath = process.env.LOGICA_NATIVE;
const workDir = process.env.LOGICA_WORK_DIR;
if (!nativePath || !workDir) fatal('the app did not say where the engine module and the working folder are.');

let engine: NativeEngine;
try {
  const native = createRequire(__filename)(nativePath!) as Native;
  const cacheMb = Number(process.env.LOGICA_CACHE_MB);
  engine = new native.LogicaEngine(workDir!, Number.isFinite(cacheMb) ? cacheMb : undefined);
} catch (e) {
  fatal(`${nativePath} could not be loaded (${e instanceof Error ? e.message : String(e)}).`);
}

const ports = new Set<MessagePortMain>();
/** The firmware packages main has downloaded, by name. */
const downloads = new Map<string, DownloadedFile>();

interface Call {
  id: number;
  command: string;
  input?: unknown;
}

const failure = (id: number, message: string) => ({ id, response: JSON.stringify({ ok: false, error: { code: 'failed', message } }) });

let writes = 0;
function sayWriting(change: number): void {
  writes += change;
  parent.postMessage({ type: 'writing', writing: writes > 0 });
}

/**
 * The orderly end (docs/architecture.md, "Quitting") in two steps: "closed" once every device is
 * closed, with how many captures are still to be saved, and "ended" once they are and the working
 * files of the others are removed.
 */
async function shutdown(limitMs: number, promised: string[]): Promise<void> {
  let toKeep = 0;
  let lost: string[] = [];
  try {
    // a file being saved is waited for, however long it takes, and main says so
    if (engine.writingFiles()) parent.postMessage({ type: 'waiting' });
    const closed = JSON.parse(await engine.shutdown(limitMs, promised)) as { toKeep: number; problems: string[] };
    toKeep = closed.toKeep;
    parent.postMessage({ type: 'closed', toKeep, problems: closed.problems });
    if (toKeep > 0) lost = (JSON.parse(await engine.keepCaptures()) as { problems: string[] }).problems;
    // what was to be kept is, or has failed and keeps its working file
    await engine.removeWorkingFiles();
    stopMcp();
  } catch (e) {
    lost = toKeep > 0 ? [`The capture could not be kept: ${String(e)}`] : [];
    console.error(`The engine could not end in an orderly way: ${String(e)}`);
  }
  parent.postMessage({ type: 'ended', lost });
}

function serve(port: MessagePortMain): void {
  ports.add(port);
  port.on('message', (e) => {
    const { id, command, input } = (e.data ?? {}) as Partial<Call>;
    if (typeof id !== 'number' || typeof command !== 'string') return;
    let text: string;
    try {
      text = JSON.stringify(withDownloaded(command, input, downloads) ?? {});
    } catch (err) {
      port.postMessage(failure(id, err instanceof TypeError ? `The input of ${command} cannot be sent to the engine.` : (err as Error).message));
      return;
    }
    // main asks before quitting while firmware is written, which would cut the update off
    const writing = command === 'firmware.update';
    if (writing) sayWriting(1);
    // a window is the person: every command from it carries the actor "user" (docs/architecture.md)
    engine
      .execute('user', command, text)
      .then((response) => port.postMessage({ id, response }))
      .catch((err: unknown) => port.postMessage(failure(id, `The engine failed on ${command}: ${String(err)}`)))
      .finally(() => {
        if (writing) sayWriting(-1);
      });
  });
  port.on('close', () => ports.delete(port));
  port.start();
}

// events: long polls, so the engine's threads never call into JavaScript; an error does not end
// the loop, it waits a moment and goes on
void (async () => {
  for (;;) {
    try {
      const events = JSON.parse(await engine.nextEvents(1000)) as unknown[];
      for (const event of events) {
        for (const p of ports) p.postMessage({ event });
      }
    } catch (e) {
      console.error(`Engine events could not be passed on: ${String(e)}`);
      await new Promise((r) => setTimeout(r, 500));
    }
  }
})();

// main keeps the computer awake while a capture runs or waits for its trigger, whoever started it.
// Looked at on a timer, as a command that waits for a capture keeps its events and answer back
let capturing = false;
setInterval(() => {
  const now = engine.capturing();
  if (now !== capturing) parent.postMessage({ type: 'capturing', capturing: (capturing = now) });
}, 250);

function startMcp(dataDir: string): void {
  try {
    parent.postMessage({ type: 'mcp', port: engine.startMcp(dataDir) });
  } catch (e) {
    parent.postMessage({ type: 'mcp', error: e instanceof Error ? e.message : String(e) });
  }
}

function stopMcp(): void {
  try {
    engine.stopMcp();
  } finally {
    parent.postMessage({ type: 'mcp' });
  }
}

parent.on('message', (e) => {
  const msg = (e.data ?? {}) as { type?: string; dataDir?: string; file?: DownloadedFile; limitMs?: number; promised?: string[] };
  if (msg.type === 'port' && e.ports[0]) serve(e.ports[0]);
  else if (msg.type === 'mcp-start' && msg.dataDir) startMcp(msg.dataDir);
  else if (msg.type === 'mcp-stop') stopMcp();
  else if (msg.type === 'shutdown') void shutdown(msg.limitMs ?? 0, msg.promised ?? []);
  else if (msg.type === 'downloaded' && msg.file) downloads.set(msg.file.name, msg.file);
});

// main says so once, when this is the one app with the data folder. Before MCP starts: a lock file
// that is there now is not ours
if (process.env.LOGICA_CLEAR_LEFTOVERS === '1' && process.env.LOGICA_DATA_DIR) {
  engine
    .clearLeftovers(process.env.LOGICA_DATA_DIR)
    .then((said) => (JSON.parse(said) as string[]).forEach((s) => console.log(s)))
    .catch((e: unknown) => console.error(`Working files of an earlier run could not be cleared: ${String(e)}`));
}

if (process.env.LOGICA_MCP === '1' && process.env.LOGICA_DATA_DIR) startMcp(process.env.LOGICA_DATA_DIR);

// the lock file must not outlive the engine
process.on('exit', () => {
  try {
    engine.stopMcp();
  } catch {
    // ending anyway
  }
});

parent.postMessage({ type: 'ready', apiVersion: engine.apiVersion() });

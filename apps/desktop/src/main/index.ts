// The main process (docs/architecture.md): windows, menus, native dialogs, file associations, settings, and the
// supervision of the engine process; nothing else. Command traffic goes from the window to the
// engine over a MessagePort and never passes through here.
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join, normalize, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  app,
  BrowserWindow,
  dialog,
  ipcMain,
  Menu,
  MessageChannelMain,
  nativeTheme,
  net,
  powerMonitor,
  powerSaveBlocker,
  protocol,
  screen,
  shell,
  utilityProcess,
  type MenuItemConstructorOptions,
  type UtilityProcess,
} from 'electron';
import { autoUpdater } from 'electron-updater';
import { keepAwake } from './awake';
import type { DownloadedFile } from './downloaded';
import { DOWNLOADED, type Download } from './released';
import { getter, Refused, RELEASES, SIGNER } from './releases';
import { createChecker } from './updatecheck';
import * as log from './log';
import { clearRingLeftovers } from './workfiles';
import { afterExit, restorable, type EngineState, type WindowState } from './policy';
import * as settingsFile from './settings';
import type { Settings } from './settings';

// when the process started, for the cold start measurement (spike S7)
const launchedAt = Date.now() - process.uptime() * 1000;
const smoke = process.env.LOGICA_SMOKE === '1';
const startedByAgent = process.argv.includes('--started-by-agent');

// the data folder (docs/architecture.md); tests and manual runs point it elsewhere
if (process.env.LOGICA_DATA_DIR) {
  app.setPath('userData', process.env.LOGICA_DATA_DIR);
}

// the window loads only the app's own files, through app:// (docs/architecture.md security baseline)
protocol.registerSchemesAsPrivileged([{ scheme: 'app', privileges: { standard: true, secure: true, supportFetchAPI: true } }]);

/** Serves app://logica/<path> from the renderer folder, and nothing outside it. */
function serveApp(): void {
  const root = normalize(join(__dirname, '../renderer'));
  protocol.handle('app', (req) => {
    const path = decodeURIComponent(new URL(req.url).pathname);
    const file = normalize(join(root, path === '/' ? 'index.html' : path));
    if ((file !== root && !file.startsWith(root + sep)) || !existsSync(file)) {
      return new Response('Not found', { status: 404 });
    }
    return net.fetch(pathToFileURL(file).toString());
  });
}

// one app per desktop: a second start hands its files to the first (ADR 0007, docs/formats/README.md)
if (!smoke && !app.requestSingleInstanceLock({ files: settingsFile.filesIn(process.argv) })) {
  app.quit();
}

// nothing that goes wrong in here is silent
process.on('uncaughtException', (e) => log.write('error', 'main', e.stack ?? String(e)));
process.on('unhandledRejection', (e) => log.write('error', 'main', e instanceof Error ? (e.stack ?? e.message) : String(e)));

const dataDir = (): string => app.getPath('userData');
const settingsPath = (): string => join(dataDir(), 'settings.json');
const windowPath = (): string => join(dataDir(), 'window.json');
let settings: Settings = settingsFile.DEFAULTS;
let engine: UtilityProcess | undefined;
let engineState: EngineState = { state: 'starting' };
let restarts = 0;
const crashes: number[] = [];
let quitting = false;
/** Whether the next engine removes the working files an earlier run left: only the app's first. */
let clearLeftovers = false;
/** Whether a firmware update is being written; quitting asks first. */
let writingFirmware = false;
/** The engine's orderly end under way, and whether it is over. */
let ending: Promise<void> | undefined;
let ended = false;
// how long the engine has to close the devices, and how long main waits for that before it ends
// the engine anyway. While a file is saved it waits as long as that takes, and says so after a
// moment; the person can close that window
const END_LIMIT_MS = 2500;
const END_WAIT_MS = 3000;
const SAVING_SHOWN_AFTER_MS = 500;
/** The captures the person was told are kept. */
let promised: string[] = [];
let main: BrowserWindow | undefined;
/** Keeps the computer awake while the engine says a capture is under way. */
const awake = keepAwake(powerSaveBlocker, (on) => {
  log.write('info', 'main', on ? 'A capture is under way: the computer is kept awake.' : 'No capture is under way: the computer may sleep again.');
  broadcast('logica:awake', on);
});
/** Windows whose page has loaded: they get an engine port whenever an engine is ready. */
const loaded = new Set<BrowserWindow>();
let mcpPort: number | null = null;
let mcpError: string | null = null;
const pendingFiles: string[] = settingsFile.filesIn(process.argv.slice(1));

function nativeModule(): string {
  // a test can point it elsewhere, to check what happens when the engine cannot start
  if (process.env.LOGICA_NATIVE_PATH) return process.env.LOGICA_NATIVE_PATH;
  return app.isPackaged ? join(process.resourcesPath, 'native', 'logica.node') : join(app.getAppPath(), 'native', 'logica.node');
}

/** Tells the CLI where the app is (`logica mcp` starts it, `logica open` hands it files). */
function recordInstall(): void {
  if (!app.isPackaged && !process.env.LOGICA_RECORD_APP) return;
  try {
    mkdirSync(dataDir(), { recursive: true });
    writeFileSync(join(dataDir(), 'app.json'), JSON.stringify({ executable: process.execPath, version: app.getVersion() }, null, 2));
  } catch (e) {
    log.write('warn', 'main', `app.json could not be written: ${String(e)}`);
  }
}

function applyTheme(): void {
  nativeTheme.themeSource = settings.theme;
}

function broadcast(channel: string, ...args: unknown[]): void {
  for (const w of BrowserWindow.getAllWindows()) {
    if (!w.isDestroyed()) w.webContents.send(channel, ...args);
  }
}

function setSettings(next: Settings): void {
  const before = settings;
  settings = settingsFile.sanitize(next);
  try {
    settingsFile.save(settingsPath(), settings);
  } catch (e) {
    log.write('error', 'main', `The settings could not be saved: ${String(e)}`);
  }
  applyTheme();
  if (before.mcp !== settings.mcp) {
    engine?.postMessage({ type: settings.mcp ? 'mcp-start' : 'mcp-stop', dataDir: dataDir() });
  }
  broadcast('logica:settings', settings);
  if (before.updates !== settings.updates && releases) {
    // switched off, what was found is no longer said; switched on, the check may be due
    broadcast('logica:releases', releases.news());
    checkFirmware();
  }
}

function openFiles(files: string[]): void {
  if (files.length === 0) return;
  if (main) {
    main.webContents.send('logica:open-files', files);
    if (main.isMinimized()) main.restore();
    main.focus();
  } else {
    pendingFiles.push(...files);
  }
}

function setEngineState(s: EngineState): void {
  engineState = s;
  broadcast('logica:engine', s);
}

/**
 * Starts the engine process and watches it. It says "ready" once its module is loaded; then every
 * loaded window gets a port. If it ends unexpectedly it is restarted (policy.afterExit), and the
 * windows learn why; a start failure is shown, not retried.
 */
function startEngine(): void {
  let fatal: string | null = null;
  const clear = clearLeftovers;
  clearLeftovers = false;
  const child = utilityProcess.fork(join(__dirname, 'host.js'), [], {
    serviceName: 'Logica engine',
    stdio: 'pipe',
    env: {
      ...process.env,
      LOGICA_NATIVE: nativeModule(),
      LOGICA_WORK_DIR: join(dataDir(), 'captures'),
      LOGICA_DATA_DIR: dataDir(),
      LOGICA_MCP: settings.mcp && !smoke ? '1' : '0',
      LOGICA_CACHE_MB: String(settings.memoryMb),
      LOGICA_CLEAR_LEFTOVERS: clear ? '1' : '0',
    },
  });
  engine = child;
  child.stdout?.on('data', (d: Buffer) => log.write('info', 'engine', d.toString()));
  child.stderr?.on('data', (d: Buffer) => log.write('error', 'engine', d.toString()));
  child.on('message', (m: { type?: string; port?: number; error?: string; message?: string; writing?: boolean; capturing?: boolean }) => {
    if (m.type === 'writing') {
      writingFirmware = m.writing === true;
    } else if (m.type === 'capturing') {
      awake.set(m.capturing === true);
    } else if (m.type === 'ready') {
      for (const file of downloads.values()) child.postMessage({ type: 'downloaded', file });
      setEngineState({ state: 'running', restarts });
      for (const w of loaded) connect(w);
    } else if (m.type === 'fatal') {
      fatal = m.message ?? 'unknown reason';
    } else if (m.type === 'mcp') {
      mcpPort = m.port ?? null;
      mcpError = m.error ?? null;
      if (mcpError) log.write('warn', 'main', `MCP: ${mcpError}`);
      broadcast('logica:mcp', { port: mcpPort, error: mcpError });
    }
  });
  child.on('exit', (code) => {
    if (engine === child) engine = undefined;
    writingFirmware = false;
    // with the engine its captures are gone, however it ended
    awake.set(false);
    if (quitting) return;
    mcpPort = null;
    broadcast('logica:mcp', { port: null, error: null });
    const next = afterExit(code, fatal, crashes, Date.now());
    log.write('error', 'main', `The engine process ended (exit code ${code}). ${next.reason}`);
    if (next.kind === 'fail') {
      setEngineState({ state: 'failed', reason: next.reason });
    } else {
      restarts++;
      setEngineState({ state: 'restarting', reason: next.reason, restarts });
      setTimeout(() => {
        if (!quitting) startEngine();
      }, next.delayMs);
    }
  });
}

function connect(win: BrowserWindow): void {
  if (!engine || win.isDestroyed()) return;
  const { port1, port2 } = new MessageChannelMain();
  engine.postMessage({ type: 'port' }, [port1]);
  win.webContents.postMessage('logica:engine-port', { launchedAt }, [port2]);
}

function secure(win: BrowserWindow): void {
  // no navigation and no new windows (docs/architecture.md security baseline); links go to the browser
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('https://')) void shell.openExternal(url);
    return { action: 'deny' };
  });
  win.webContents.on('will-navigate', (e) => e.preventDefault());
  // a crashed or hung page is logged; a crashed one is loaded again
  win.webContents.on('render-process-gone', (_e, d) => {
    log.write('error', 'main', `A window's page ended (${d.reason}, exit code ${d.exitCode}); it is loaded again.`);
    if (!win.isDestroyed() && d.reason !== 'clean-exit') win.webContents.reload();
  });
  win.on('unresponsive', () => log.write('warn', 'main', 'A window is not responding.'));
  win.on('responsive', () => log.write('info', 'main', 'The window responds again.'));
}

function load(win: BrowserWindow): void {
  const url = process.env.ELECTRON_RENDERER_URL;
  if (!app.isPackaged && url) void win.loadURL(url);
  else void win.loadURL('app://logica/index.html');
}

/**
 * The icon of a window (title bar, task bar): Windows takes the .ico with its small sizes. macOS
 * shows the app's own icon and ignores this.
 */
const windowIcon = (): string => join(app.getAppPath(), 'build', process.platform === 'win32' ? 'icon.ico' : 'icon.png');

const webPreferences = {
  preload: join(__dirname, '../preload/index.js'),
  sandbox: true,
  contextIsolation: true,
  nodeIntegration: false,
};

/** On every page load (a reload too): settings, state, and a port once the engine is ready. */
function onLoaded(win: BrowserWindow, extra: () => void): void {
  win.webContents.on('did-finish-load', () => {
    loaded.add(win);
    win.webContents.send('logica:settings', settings);
    win.webContents.send('logica:mcp', { port: mcpPort, error: mcpError });
    win.webContents.send('logica:awake', awake.on());
    win.webContents.send('logica:env', { packaged: app.isPackaged, logFile: log.file() });
    if (releases) win.webContents.send('logica:releases', releases.news());
    win.webContents.send('logica:engine', engineState);
    if (engineState.state === 'running') connect(win);
    extra();
  });
  win.on('closed', () => loaded.delete(win));
}

function loadWindowState(): WindowState | null {
  try {
    const displays = screen.getAllDisplays().map((d) => d.workArea);
    return restorable(JSON.parse(readFileSync(windowPath(), 'utf8')), displays);
  } catch {
    return null;
  }
}

function saveWindowState(win: BrowserWindow): void {
  try {
    const state: WindowState = { bounds: win.getNormalBounds(), maximized: win.isMaximized() };
    writeFileSync(windowPath(), JSON.stringify(state));
  } catch (e) {
    log.write('warn', 'main', `The window's size could not be kept: ${String(e)}`);
  }
}

/** Asks the window which captures have unsaved changes (nothing if it does not answer). */
function unsavedCaptures(win: BrowserWindow): Promise<{ titles: string[]; capturing: string[] }> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      ipcMain.removeListener('logica:unsaved', reply);
      log.write('warn', 'main', 'The window did not say whether there are unsaved changes; closing.');
      resolve({ titles: [], capturing: [] });
    }, 1500);
    const reply = (e: Electron.IpcMainEvent, titles: unknown, capturing: unknown) => {
      if (e.sender !== win.webContents) return;
      clearTimeout(timer);
      ipcMain.removeListener('logica:unsaved', reply);
      const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((t): t is string => typeof t === 'string') : []);
      resolve({ titles: strings(titles), capturing: strings(capturing) });
    };
    ipcMain.on('logica:unsaved', reply);
    win.webContents.send('logica:before-close');
  });
}

function createMain(): void {
  const saved = loadWindowState();
  const win = (main = new BrowserWindow({
    width: saved?.bounds.width ?? 1440,
    height: saved?.bounds.height ?? 900,
    ...(saved ? { x: saved.bounds.x, y: saved.bounds.y } : {}),
    minWidth: 960,
    minHeight: 600,
    show: false,
    title: 'Logica',
    icon: windowIcon(),
    backgroundColor: '#16181d',
    webPreferences,
  }));
  if (saved?.maximized) win.maximize();
  secure(win);
  onLoaded(win, () => {
    if (startedByAgent) win.webContents.send('logica:started-by-agent');
    openFiles(pendingFiles.splice(0));
  });
  win.once('ready-to-show', () => {
    if (startedByAgent) {
      win.showInactive();
      win.minimize();
    } else {
      win.show();
    }
  });
  // closing with unsaved work asks first (captures exist only in the engine until saved)
  let confirmed = false;
  win.on('close', (e) => {
    saveWindowState(win);
    if (confirmed || smoke) return;
    e.preventDefault();
    if (writingFirmware) {
      const choice = dialog.showMessageBoxSync(win, {
        type: 'warning',
        buttons: ['Keep writing', 'Quit anyway'],
        defaultId: 0,
        cancelId: 0,
        message: 'Firmware is being written.',
        detail: 'Quitting now cuts the update off, and the analyser then needs it written again before it works. Wait until the update is done.',
      });
      if (choice === 0) {
        quitting = false;
        return;
      }
    }
    void unsavedCaptures(win).then(({ titles, capturing }) => {
      promised = capturing;
      if (titles.length > 0) {
        const choice = dialog.showMessageBoxSync(win, {
          type: 'warning',
          buttons: ['Close without saving', 'Cancel'],
          defaultId: 1,
          cancelId: 1,
          message: titles.length === 1 ? 'A capture has unsaved changes.' : `${titles.length} captures have unsaved changes.`,
          detail: `${titles.join('\n')}\n\nRecordings, decoders, markers and names since the last save are lost when Logica closes. A capture that is still running is stopped and kept: it is under Recent at the next start.`,
        });
        if (choice !== 0) {
          quitting = false;
          promised = [];
          return;
        }
      }
      confirmed = true;
      win.close();
    });
  });
  // Windows shutting down or logging off closes no window: the engine ends in the time it gets
  win.on('session-end', () => {
    quitting = true;
    void endEngine();
  });
  win.on('closed', () => {
    main = undefined;
  });
  load(win);
}

async function chooseFiles(): Promise<string[]> {
  const r = await dialog.showOpenDialog(main ?? BrowserWindow.getFocusedWindow()!, {
    title: 'Open a file',
    properties: ['openFile', 'multiSelections'],
    filters: [
      { name: 'Captures', extensions: ['lacap', 'demo', 'sr', 'vcd'] },
      { name: 'All files', extensions: ['*'] },
    ],
  });
  return r.canceled ? [] : r.filePaths;
}

/** A menu item that runs an app action in the window. The window owns what actions do and their
 * keys; the menu shows the key without registering it, so it does not fire twice. */
const action = (label: string, id: string, accelerator?: string): MenuItemConstructorOptions => ({
  label,
  ...(accelerator ? { accelerator, registerAccelerator: false } : {}),
  click: () => main?.webContents.send('logica:menu', id),
});

function buildMenu(): void {
  const mac = process.platform === 'darwin';
  const template: MenuItemConstructorOptions[] = [
    ...(mac ? [{ role: 'appMenu' as const }] : []),
    {
      label: 'File',
      submenu: [
        { label: 'Open…', accelerator: 'CmdOrCtrl+O', registerAccelerator: false, click: () => void chooseFiles().then(openFiles) },
        {
          label: 'Open recent',
          submenu: settings.recent.length
            ? settings.recent.map((f) => ({ label: f, click: () => openFiles([f]) }))
            : [{ label: 'No recent captures', enabled: false }],
        },
        action('Capture from a device', 'capture.live', 'CmdOrCtrl+R'),
        { type: 'separator' },
        action('Save', 'file.save', 'CmdOrCtrl+S'),
        action('Save as…', 'file.saveAs', 'CmdOrCtrl+Shift+S'),
        action('Close tab', 'capture.close', 'CmdOrCtrl+W'),
        { type: 'separator' },
        action('Settings…', 'settings', 'CmdOrCtrl+,'),
        ...(mac ? [] : [{ type: 'separator' as const }, { role: 'quit' as const }]),
      ],
    },
    {
      label: 'Edit',
      submenu: [
        action('Undo', 'history.undo', 'CmdOrCtrl+Z'),
        action('Redo', 'history.redo', mac ? 'Cmd+Shift+Z' : 'Ctrl+Y'),
        { type: 'separator' },
        { role: 'cut' },
        { role: 'copy' },
        { role: 'paste' },
        { role: 'selectAll' },
      ],
    },
    {
      label: 'View',
      submenu: [
        action('Analyser', 'view.device', 'CmdOrCtrl+D'),
        action('Activity', 'view.activity', 'CmdOrCtrl+B'),
        action('Decoded data', 'view.bottom', 'CmdOrCtrl+J'),
        action('Search commands…', 'palette', 'CmdOrCtrl+K'),
        action('Search', 'view.search', 'CmdOrCtrl+F'),
        action('Measurements', 'view.measure', 'CmdOrCtrl+M'),
        action('Measure a stretch', 'measure.tool', 'CmdOrCtrl+Shift+M'),
        { type: 'separator' },
        action('Zoom in', 'zoom.in', 'CmdOrCtrl+='),
        action('Zoom out', 'zoom.out', 'CmdOrCtrl+-'),
        action('Show the whole capture', 'zoom.all', 'CmdOrCtrl+0'),
        { type: 'separator' },
        { role: 'togglefullscreen' },
        ...(app.isPackaged ? [] : [{ role: 'toggleDevTools' as const }]),
      ],
    },
    {
      label: 'Help',
      submenu: [
        action('Keyboard shortcuts…', 'help.keys', 'F1'),
        { type: 'separator' },
        { label: 'Open the log folder', click: () => void shell.openPath(join(dataDir(), 'logs')) },
        { label: 'Documentation', click: () => void shell.openExternal('https://github.com/felix-homelab/logica#readme') },
      ],
    },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

ipcMain.handle('logica:choose-files', () => chooseFiles());
ipcMain.handle('logica:choose-firmware', async () => {
  const r = await dialog.showOpenDialog(main ?? BrowserWindow.getFocusedWindow()!, {
    title: 'Choose the firmware file',
    properties: ['openFile'],
    filters: [
      { name: 'Firmware', extensions: ['bin', 'fw'] },
      { name: 'All files', extensions: ['*'] },
    ],
  });
  return r.canceled ? null : (r.filePaths[0] ?? null);
});
ipcMain.handle('logica:choose-save', async (_e, suggested: string, kind: unknown) => {
  // only the kinds the window knows; anything else is a capture
  const csv = kind === 'csv';
  const r = await dialog.showSaveDialog(main ?? BrowserWindow.getFocusedWindow()!, {
    title: csv ? 'Export values' : 'Save capture',
    defaultPath: suggested,
    filters: [csv ? { name: 'CSV table', extensions: ['csv'] } : { name: 'Logica capture', extensions: ['lacap'] }],
  });
  return r.canceled ? null : (r.filePath ?? null);
});
ipcMain.handle('logica:settings-get', () => settings);
ipcMain.handle('logica:settings-set', (_e, next: Settings) => {
  setSettings(next);
  buildMenu();
  return settings;
});
ipcMain.on('logica:opened', (_e, file: string) => {
  setSettings(settingsFile.withRecent(settings, file));
  buildMenu();
});
ipcMain.on('logica:engine-restart', () => {
  if (engine || engineState.state !== 'failed') return;
  crashes.length = 0;
  log.write('info', 'main', 'The person restarts the engine.');
  setEngineState({ state: 'starting' });
  startEngine();
});
ipcMain.on('logica:log', (_e, level: unknown, message: unknown) => {
  const l = level === 'error' || level === 'warn' ? level : 'info';
  log.write(l, 'window', String(message).slice(0, 4000));
});

ipcMain.once('logica:ready', (e, ms: unknown) => {
  console.log(`logica: cold start ${typeof ms === 'number' ? Math.round(ms) : '?'} ms`);
  const done = (): void => {
    if (smoke) app.quit();
  };
  // smoke runs can keep a picture of the window, to check by eye what it showed
  const shot = process.env.LOGICA_SCREENSHOT;
  if (shot) {
    setTimeout(() => {
      void e.sender.capturePage().then((img) => {
        writeFileSync(shot, img.toPNG());
        done();
      });
    }, Number(process.env.LOGICA_SCREENSHOT_DELAY_MS ?? 300));
  } else {
    done();
  }
});

ipcMain.once('logica:failed', (_e, message: unknown) => {
  log.write('error', 'main', `The window could not reach the engine: ${String(message)}`);
  if (smoke) app.exit(1);
});

app.on('second-instance', (_e, argv, _cwd, extra) => {
  const files = (extra as { files?: string[] } | undefined)?.files ?? settingsFile.filesIn(argv);
  openFiles(files);
});
// macOS hands files over this way (file associations, drag onto the dock icon)
app.on('open-file', (e, file) => {
  e.preventDefault();
  openFiles([file]);
});
app.on('before-quit', () => {
  quitting = true;
});
app.on('window-all-closed', () => app.quit());
/** Adds the captures the engine kept, now or when the app last quit, to Recent. */
function listKept(): void {
  const files = settingsFile.unlistedKept(join(dataDir(), 'captures', 'kept'));
  if (files.length === 0) return;
  setSettings(files.reduce((s, f) => settingsFile.withRecent(s, f), settings));
  settingsFile.markListed(files);
}

/** Says that a file is being saved; closing it gives the file up. */
function savingWindow(giveUp: () => void): BrowserWindow {
  const win = new BrowserWindow({
    width: 440,
    height: 160,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    title: 'Logica',
    icon: windowIcon(),
    webPreferences: { sandbox: true },
  });
  win.setMenu(null);
  secure(win);
  // quitting again closes no window that saves; closing it by hand does
  let quitAgain = false;
  const quit = (): void => {
    quitAgain = true;
  };
  app.on('before-quit', quit);
  win.on('close', (e) => {
    if (quitAgain) e.preventDefault();
    quitAgain = false;
  });
  win.on('closed', () => {
    app.removeListener('before-quit', quit);
    giveUp();
  });
  const page =
    '<!doctype html><meta charset="utf-8"><title>Logica</title><body style="font:14px system-ui;margin:24px;color-scheme:light dark">' +
    '<p role="status">Saving the capture…</p><p>Logica closes when it is saved, which takes a while for a large one. Closing this window quits without saving it.</p>';
  void win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(page)}`);
  return win;
}

/**
 * Lets the engine stop captures, switch outputs off and close the analysers, then save what was
 * captured (docs/architecture.md, "Quitting"), and ends its process. A device that does not
 * answer gets END_WAIT_MS; saving a file is waited for.
 */
function endEngine(): Promise<void> {
  return (ending ??= new Promise<void>((resolve) => {
    const child = engine;
    if (!child) return resolve();
    let over = false;
    let saving = false;
    let shown: NodeJS.Timeout | undefined;
    let notice: BrowserWindow | undefined;
    const done = (lost: string[] = []): void => {
      if (over) return;
      over = true;
      clearTimeout(timer);
      clearTimeout(shown);
      child.kill();
      listKept();
      for (const why of lost) log.write('error', 'main', `While quitting: ${why}`);
      if (lost.length > 0) dialog.showErrorBox('A file could not be saved', lost.join('\n'));
      if (notice && !notice.isDestroyed()) notice.destroy();
      resolve();
    };
    const timer = setTimeout(() => {
      log.write('warn', 'main', 'The engine did not end in time; its process is ended.');
      done();
    }, END_WAIT_MS);
    // a file is being saved: no time limit, as a file cut off is lost; a window says why
    const wait = (): void => {
      if (over || saving) return;
      saving = true;
      clearTimeout(timer);
      shown = setTimeout(() => {
        notice = savingWindow(() => {
          if (!over) log.write('warn', 'main', 'The person quit without waiting for the file to be saved.');
          done();
        });
      }, SAVING_SHOWN_AFTER_MS);
    };
    child.once('exit', () => done(saving ? ['The engine stopped while a file was saved.'] : []));
    child.on('message', (m: { type?: string; toKeep?: number; problems?: string[]; lost?: string[] }) => {
      if (m.type === 'waiting') {
        wait();
      } else if (m.type === 'closed') {
        for (const problem of m.problems ?? []) log.write('warn', 'main', `While quitting: ${problem}`);
        if (m.toKeep) wait();
      } else if (m.type === 'ended') {
        done(m.lost);
      }
    });
    child.postMessage({ type: 'shutdown', limitMs: END_LIMIT_MS, promised });
  }));
}

// every way of quitting comes here, the windows closed already; quitting again changes nothing
app.on('will-quit', (e) => {
  quitting = true;
  if (ended || !engine) return;
  e.preventDefault();
  void endEngine().then(() => {
    ended = true;
    app.quit();
  });
});

/** Windows, and Linux as an AppImage, the only Linux format that can replace itself. */
function updatesItself(): boolean {
  return process.platform === 'win32' || (process.platform === 'linux' && !!process.env.APPIMAGE);
}

/** Updates from GitHub Releases (the roadmap): Windows, and Linux as an AppImage (the only Linux
 * format that can replace itself). Never in development, smoke runs, or when switched off. */
function checkUpdates(): void {
  if (!app.isPackaged || smoke || !settings.updates || !updatesItself()) return;
  autoUpdater.on('update-downloaded', (info) => broadcast('logica:update', { version: info.version }));
  autoUpdater.on('error', (e) => log.write('warn', 'main', `The update check failed: ${e.message}`));
  void autoUpdater.checkForUpdatesAndNotify().catch(() => {});
}

/** A made-up GitHub on this computer, for the end-to-end tests; a packaged app has none. */
const testReleases = app.isPackaged ? undefined : process.env.LOGICA_TEST_RELEASES;

/** New DLA firmware on GitHub (ADR 0025): asked for by main, told to the window. */
function firmwareChecker(): ReturnType<typeof createChecker> {
  return createChecker({
    file: join(dataDir(), 'firmware', 'releases.json'),
    get: getter((url, init) => net.fetch(url, init), testReleases ? [testReleases] : undefined),
    signer: testReleases ? (process.env.LOGICA_TEST_SIGNER ?? SIGNER) : SIGNER,
    url: testReleases ? `${testReleases}releases` : RELEASES,
    version: app.getVersion(),
    tellNewer: !updatesItself(),
    enabled: () => settings.updates && !smoke,
    publish: (news) => broadcast('logica:releases', news),
    log: (level, message) => log.write(level, 'main', message),
  });
}

let releases: ReturnType<typeof createChecker> | null = null;

/** By itself only in a release build: a development run asks when "Check now" is pressed. */
function checkFirmware(): void {
  if (app.isPackaged || testReleases) void releases?.due();
}

ipcMain.handle('logica:check-releases', () => releases?.checkNow());

/** What has been downloaded, told again to an engine that was started anew. */
const downloads = new Map<string, DownloadedFile>();
ipcMain.handle('logica:download-firmware', async (_e, model: unknown): Promise<Download> => {
  try {
    const { version, ...file } = await releases!.fetch(String(model));
    downloads.set(file.name, file);
    engine?.postMessage({ type: 'downloaded', file });
    return { path: DOWNLOADED + file.name, version };
  } catch (e) {
    const problem = e instanceof Refused ? e.message : `The download failed: ${(e as Error).message}`;
    log.write('warn', 'main', problem);
    return { problem };
  }
});

void app.whenReady().then(() => {
  // macOS and Linux shutting down or logging out: quit as usual, so that the analysers are left idle
  // (Electron passes an event its types leave out)
  powerMonitor.on('shutdown', (...args: unknown[]) => {
    (args[0] as { preventDefault?(): void } | undefined)?.preventDefault?.();
    app.quit();
  });
  log.init(join(dataDir(), 'logs'));
  log.write('info', 'main', `Logica ${app.getVersion()} starts (${process.platform} ${process.arch}, Electron ${process.versions.electron}).`);
  serveApp();
  settings = settingsFile.load(settingsPath());
  // what was kept and not listed, as when the computer shut down meanwhile
  listKept();
  // only the one app with this data folder may remove working files; a smoke run takes no lock
  if (!smoke && app.hasSingleInstanceLock()) {
    clearRingLeftovers(join(dataDir(), 'captures'));
    clearLeftovers = true;
  }
  applyTheme();
  recordInstall();
  buildMenu();
  startEngine();
  releases = firmwareChecker();
  createMain();
  checkUpdates();
  checkFirmware();
  setInterval(checkFirmware, 60 * 60 * 1000).unref();
});

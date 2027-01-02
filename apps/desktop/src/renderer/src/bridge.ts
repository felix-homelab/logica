// What the preload exposes (src/preload/index.ts), typed, and the command API client over it.
import { Client } from '@logica/api';
import type { Download, FirmwareNews } from '../../main/released.ts';

export type { FirmwareNews };

export interface Settings {
  theme: 'system' | 'light' | 'dark';
  mcp: boolean;
  minimap: boolean;
  newCapture: 'tab' | 'replace';
  expert: boolean;
  memoryMb: number;
  updates: boolean;
  recent: string[];
}

export interface EngineState {
  state: 'starting' | 'running' | 'restarting' | 'failed';
  reason?: string;
  restarts?: number;
}

export interface McpStatus {
  port: number | null;
  error: string | null;
}

export interface Env {
  packaged: boolean;
  logFile: string | null;
}

export interface LogicaBridge {
  call(command: string, input: unknown): Promise<unknown>;
  onEvent(listener: (event: unknown) => void): () => void;
  launchedAt(): number;
  ready(coldStartMs: number): void;
  failed(message: string): void;
  chooseFiles(): Promise<string[]>;
  /** A firmware file for an analyser, asked of the person. */
  chooseFirmware(): Promise<string | null>;
  /** A path to save to, asked of the person; `kind` sets the dialog's file type. */
  chooseSave(suggested: string, kind?: 'lacap' | 'csv'): Promise<string | null>;
  pathOf(file: File): string;
  opened(file: string): void;
  getSettings(): Promise<Settings>;
  setSettings(s: Settings): Promise<Settings>;
  onSettings(l: (s: Settings) => void): () => void;
  onMcp(l: (m: McpStatus) => void): () => void;
  /** Whether the app keeps the computer awake, which it does while a capture is under way. */
  onAwake(l: (awake: boolean) => void): () => void;
  onOpenFiles(l: (files: string[]) => void): () => void;
  onMenu(l: (id: string) => void): () => void;
  onStartedByAgent(l: () => void): () => void;
  onEnv(l: (e: Env) => void): () => void;
  onEngine(l: (s: EngineState) => void): () => void;
  restartEngine(): void;
  log(level: 'info' | 'warn' | 'error', message: string): void;
  provideUnsaved(f: () => { titles: string[]; capturing: string[] }): void;
  onUpdate(l: (u: { version: string }) => void): () => void;
  onReleases(l: (news: FirmwareNews) => void): () => void;
  /** Asks GitHub now; says what is known afterwards. */
  checkReleases(): Promise<FirmwareNews>;
  downloadFirmware(model: string): Promise<Download>;
  platform: string;
}

declare global {
  interface Window {
    logica: LogicaBridge;
  }
}

export const bridge = (): LogicaBridge => window.logica;

export const client = new Client({ call: (command, input) => window.logica.call(command, input) });

/** "Ctrl" or "⌘" for shortcuts shown to the person. */
export const mod = (): string => (window.logica?.platform === 'darwin' ? '⌘' : 'Ctrl');

// The firmware package main downloaded and checked (ADR 0025). The window asks for it by a name,
// and the engine process puts the path in its place once the file still has the SHA-256 that the
// maintainer signed, so the window never learns where it is.
import { createHash } from 'node:crypto';
import { readFileSync, rmSync } from 'node:fs';
import { DOWNLOADED } from './released.ts';

export interface DownloadedFile {
  name: string;
  path: string;
  sha256: string;
}

/** The input of `command` with the downloaded file in place of its name; an error when it cannot be used. */
export function withDownloaded(command: string, input: unknown, files: ReadonlyMap<string, DownloadedFile>): unknown {
  const path = (input as { path?: unknown } | null)?.path;
  if (!command.startsWith('firmware.') || typeof path !== 'string' || !path.startsWith(DOWNLOADED)) return input;
  const file = files.get(path.slice(DOWNLOADED.length));
  let bytes: Buffer | null = null;
  try {
    if (file) bytes = readFileSync(file.path);
  } catch {
    // gone
  }
  if (!file || !bytes) throw new Error('The downloaded firmware is not there any more. Download it again.');
  if (createHash('sha256').update(bytes).digest('hex') !== file.sha256) {
    rmSync(file.path, { force: true });
    throw new Error('The downloaded firmware was changed on this computer after it was checked, so it was deleted. Download it again.');
  }
  return { ...(input as object), path: file.path };
}

// The firmware update dialog's states and wording (FirmwareUpdate.tsx), without the window.

export interface Part {
  name: string;
  label?: string | null;
  bytes: number;
  installed: boolean;
}

export interface Plan {
  state: string;
  parts: Part[];
  notes: string[];
  /** What the person has to tick before the engine writes the file. */
  confirm?: { warning: string; tick: string } | null;
}

export interface Progress {
  step: string;
  done: number;
  total: number;
}

/** Where the dialog is. */
export type Stage =
  | { at: 'choose'; problem?: string }
  | { at: 'downloading'; version: string }
  | { at: 'reading'; path: string }
  | { at: 'plan'; path: string; plan: Plan; confirmed: boolean }
  | { at: 'running'; path: string; plan: Plan; progress: Progress | null }
  | { at: 'done'; summary: string }
  | { at: 'failed'; path: string; plan: Plan; reason: string };

export const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;

/** "48 KB", "740 KB", "1.2 MB": sizes of firmware images. */
export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  const kb = bytes / 1024;
  if (kb < 1000) return `${Math.round(kb)} KB`;
  return `${(kb / 1024).toFixed(1)} MB`;
}

/** Whether the update writes anything, or only starts what the analyser holds. */
export const writes = (plan: Plan): boolean => plan.parts.some((p) => !p.installed);

/** What happens to one image, said in the table. */
export const fate = (part: Part): string => (part.installed ? 'Already in the analyser, not written again' : 'Will be written');

/** Whether the button that goes ahead works: the engine refuses the file without the tick too. */
export const mayGo = (plan: Plan, confirmed: boolean): boolean => !plan.confirm || confirmed;

/** The button that goes ahead says what it does. */
export const goLabel = (plan: Plan): string => (writes(plan) ? 'Update the firmware' : 'Start the firmware');

/** From 0 to 1; an update that writes nothing is at the end as soon as it reports. */
export function fraction(progress: Progress | null): number {
  if (!progress) return 0;
  if (progress.total <= 0) return 1;
  return Math.min(1, Math.max(0, progress.done / progress.total));
}

/** The engine's summary ("wrote ..., started the firmware") as a sentence about the analyser. */
export function doneText(model: string, summary: string): string {
  const s = summary.trim();
  return s ? `Logica ${s}. The ${model} restarts and is listed again as soon as it answers.` : `The ${model} restarts with its firmware.`;
}

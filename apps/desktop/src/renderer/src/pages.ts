// A list that is read a page at a time (the decoded table).

export interface Paged<T> {
  frames: T[];
  total: number;
  /** Where the next page starts; null: there is none. */
  next: number | null;
}

/**
 * The list with a page that was asked for at `cursor` (null: from the start, which replaces it).
 * A next page is added only where the list ends. The same page can be asked for twice, and the
 * list can be read again from its start while a page is on its way: adding such an answer would
 * show frames twice, or leave some out.
 */
export function addPage<T, P extends Paged<T>>(old: P | null, cursor: number | null, page: P): P | null {
  if (cursor === null) return page;
  if (old?.next !== cursor) return old;
  return { ...page, frames: [...old.frames, ...page.frames] };
}

/** The most frames one read of the engine gives (decoder.frames). */
const MOST = 1000;

/**
 * How many to ask for when the same list is read again from its start: as many as were read, so
 * that a decoder that decodes again does not send the reader back to the first page.
 */
export const againLimit = (read: number, page: number): number => Math.min(MOST, Math.max(page, read));

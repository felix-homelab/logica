// Which stacked decoders a decoder is offered (ADR 0015): when the engine has to be asked again,
// and which of its answers the window shows without being asked. No window code here, so it is
// tested on its own; workbench/stacks.ts asks the engine.
import type { Output } from '@logica/api';

export type StackOption = Output<'decoder.stacks'>['stacks'][number];
/** A decoder as far as the question depends on it. */
export interface StackedOn {
  id: string;
  frames: number;
  packets: number;
  config: { protocol: string; roles: unknown; settings: unknown; input?: string | null | undefined };
}

/**
 * What the answer for a decoder depends on: what it decoded, how it is set, and which decoders
 * read it. The same text means the engine need not be asked again.
 */
export function stacksKey(d: StackedOn, all: readonly StackedOn[]): string {
  const readers = all.filter((x) => x.config.input === d.id).map((x) => `${x.id}:${x.config.protocol}`);
  return JSON.stringify([d.id, d.frames, d.packets, d.config.protocol, d.config.roles, d.config.settings, readers]);
}

/** The options still to add that the data reads as: what the window offers without being asked. */
export const suggested = (options: readonly StackOption[] | undefined): StackOption[] => (options ?? []).filter((o) => o.found && !o.decoder);

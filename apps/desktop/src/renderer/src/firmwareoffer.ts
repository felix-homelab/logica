// When the firmware that comes with the app is offered for an analyser, and what is said about
// it (ADR 0019). The question is "is it this one?", never "is it newer?" (ADR 0022). No window
// code here, so it is tested on its own.
import { ownFirmware } from './deviceabout.ts';
import type { Plan } from './firmwareupdate.ts';

/** The path the window gives for the app's own package; the engine process knows the real one (src/main/bundled.ts). */
export const BUNDLED = 'logica:bundled-firmware';

/** The firmware package this build of the app carries. */
export interface Package {
  model: string;
  version: string;
}

/** What the window knows of an analyser whose firmware may be written. */
export interface Target {
  id: string;
  driver: string;
  model: string;
  firmware?: string | null;
  waiting?: string | null;
  needsFirmware?: boolean;
  updatable?: boolean;
}

export interface Offer {
  /**
   * `offered`: the analyser has other firmware, or cannot capture without firmware. `same`: it
   * has this version already. `none`: there is nothing to offer, and `text` says why.
   */
  is: 'offered' | 'same' | 'none';
  /** The analyser cannot capture without it: said even when this version was dismissed. */
  urgent: boolean;
  text: string;
}

const short = (model: string): string => model.replace(/^FNIRSI /, '');

/** What the app offers for `info`, or null for an analyser it has never firmware for. */
export function offerFor(info: Target, pack: Package | null): Offer | null {
  if (info.driver !== 'fnirsi-dla' || !(info.updatable || info.needsFirmware)) return null;
  const none = (text: string): Offer => ({ is: 'none', urgent: false, text });
  if (!pack) return none('This build of Logica comes without firmware of its own for the analyser, so it has none to offer. You can choose a firmware file yourself.');
  if (info.model !== pack.model) {
    const known = /^FNIRSI DLA-\d+ Plus$/.test(info.model);
    return none(
      `The firmware that comes with this app is for the ${short(pack.model)} only, and ${known ? `this is a ${short(info.model)}` : 'Logica does not know which model this is'}. So it is not offered here.`,
    );
  }
  const name = `Logica ${pack.version}`;
  const own = ownFirmware(info);
  if (info.needsFirmware) {
    return { is: 'offered', urgent: true, text: `This app comes with firmware for this analyser: ${name}. It writes the MCU firmware and the FPGA design together.` };
  }
  if (own?.version === pack.version) return { is: 'same', urgent: false, text: `This analyser runs ${name}, the version that comes with this app.` };
  return {
    is: 'offered',
    urgent: false,
    text: own
      ? `This app comes with ${name} for this analyser, which runs Logica ${own.version}.`
      : `This app comes with ${name}, firmware for this analyser that can replace FNIRSI's. It is experimental.`,
  };
}

/**
 * The models whose owners Logica tells about new firmware by itself. The DLA-16 Plus is not here
 * until one owner has reported that the firmware works on it; adding 'FNIRSI DLA-16 Plus' is all it
 * takes then. Every notice about firmware asks this list. A file can be chosen for either model.
 */
export const TOLD_BY_ITSELF: readonly string[] = ['FNIRSI DLA-32 Plus'];

/** Whether to show the offer by itself: only for a model in `TOLD_BY_ITSELF`, and not again for a version the person dismissed, unless it is urgent. */
export const shown = (offer: Offer, pack: Package | null, dismissed: string | null): boolean =>
  offer.is === 'offered' && TOLD_BY_ITSELF.includes(pack?.model ?? '') && (offer.urgent || dismissed !== pack?.version);

/**
 * What Logica's bootloader costs, for an analyser on FNIRSI's firmware. Logica does not install it
 * and cannot stop who does, so it says this where it offers firmware that needs it.
 */
export const BOOTLOADER_FACTS = [
  "Installing it erases FNIRSI's bootloader for good. FNIRSI's own updater does not work on this analyser again; FNIRSI's firmware is put back with Logica, from FNIRSI's file.",
  'The case has to be opened, and two settings of the chip have to be right (64 KB + 64 KB of memory, download pin PA13). If they are not, the firmware does not start, or starts late.',
  'It has been tried on one analyser only, and there is no warranty.',
  'It is for the DLA-32 Plus only.',
];

/** Whether the plan writes firmware of Logica's: the driver names both images after it. */
export const installsOurs = (plan: Plan): boolean => plan.parts.some((p) => /^Logica \d+\.\d+\.\d+/.test(p.label ?? ''));

const writesDesign = (plan: Plan): boolean => plan.parts.some((p) => p.name === 'FPGA image' && !p.installed);

/** How far the firmware was tried. For a DLA-16 Plus the driver's note in the plan says it. */
const experimental = (plan: Plan): string =>
  plan.notes.some((note) => note.startsWith('On a DLA-16 Plus'))
    ? 'It is experimental.'
    : 'It is experimental and has run on one DLA-32 Plus only.';

/** What is missing and what to know before Logica's firmware replaces FNIRSI's; empty when it does not. */
export function beforeOurs(target: Target, plan: Plan): string[] {
  if (!installsOurs(plan) || ownFirmware(target) || !plan.parts.some((p) => !p.installed)) return [];
  return [
    // where the plan asks for a tick, its warning says more than this
    ...(plan.confirm ? [] : [experimental(plan)]),
    'It has no Buffer mode: a capture is sent to the computer while it runs.',
    'It captures on USB 3 only. On a USB 2 port the analyser cannot capture.',
    'The threshold can be chosen on a DLA-32 Plus only, from -5.1 V to +5.1 V.',
    "FNIRSI's own software does not work with it.",
    "The way back is FNIRSI's firmware file for your model. Download it from FNIRSI's site before you start.",
  ];
}

/** From what to what, where the driver cannot name FNIRSI's version. */
export function replaces(target: Target, plan: Plan): string | null {
  const to = plan.parts.map((p) => /^Logica \d+\.\d+\.\d+/.exec(p.label ?? '')?.[0]).find(Boolean);
  return to && target.firmware && !ownFirmware(target) ? `This replaces FNIRSI's firmware ${target.firmware} with ${to}.` : null;
}

/** What to know while anything is written: how long, the cable, and the way back. */
export function whileWriting(plan: Plan): string[] {
  if (!plan.parts.some((p) => !p.installed)) return [];
  const design = writesDesign(plan);
  return [
    design
      ? "Writing the FPGA image into an analyser's flash has not been tried on any analyser yet. It may take a few minutes; that is an estimate."
      : 'It takes a few seconds.',
    'Keep the analyser plugged in until the update has finished.',
    ...(installsOurs(plan) ? ["To go back to FNIRSI's firmware later, choose FNIRSI's firmware file for your model here. FNIRSI's FPGA image goes back with it."] : []),
  ];
}

/** For a file the person chose: nothing in it proves who made it. */
export const UNSIGNED = 'Logica cannot tell who made a file you choose yourself: it checks no signature. Install it only if you trust where it came from.';

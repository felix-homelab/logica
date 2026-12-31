// When new DLA firmware from GitHub is offered for an analyser, and what is said about it
// (ADR 0025). Both models are told. An analyser with our firmware is told of a higher version
// only; one with FNIRSI's is never told by itself, since ours needs the case opened first. No
// window code here, so it is tested on its own.
import type { FirmwareNews } from '../../main/released.ts';
import { compare } from '../../main/released.ts';
import { ownFirmware } from './deviceabout.ts';
import type { Plan } from './firmwareupdate.ts';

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
   * `offered`: there is a release this analyser should be told of. `same`: it has that version
   * already. `none`: nothing to tell it by itself, and `text` says what stands.
   */
  is: 'offered' | 'same' | 'none';
  /** The analyser cannot capture without firmware: said even when this version was dismissed. */
  urgent: boolean;
  text: string;
}

const short = (model: string): string => model.replace(/^FNIRSI /, '');

/** What is said about the newest firmware release for `info`, or null for an analyser that takes no firmware. */
export function offerFor(info: Target, news: FirmwareNews | null): Offer | null {
  if (info.driver !== 'fnirsi-dla' || !(info.updatable || info.needsFirmware)) return null;
  const none = (text: string): Offer => ({ is: 'none', urgent: false, text });
  const release = news?.firmware;
  if (!news || !release) return none('Logica knows of no firmware release to offer. You can choose a firmware file yourself.');
  const known = /^FNIRSI DLA-\d+ Plus$/.test(info.model);
  const it = known ? `this ${short(info.model)}` : 'this analyser, whose model Logica does not know';
  const model = release.models.find((m) => m.model === info.model);
  const { version } = release;
  if (!model) return none(`Firmware ${version} has no package for ${it}.`);
  const own = ownFirmware(info);
  const urgent = !!info.needsFirmware || (!!info.waiting && !own);
  const stock = !own && !urgent;
  if (own && compare(own.version, version) > 0) return none(`This analyser has firmware ${own.version}, newer than the newest release, ${version}.`);
  if (own && !urgent && compare(own.version, version) === 0) return { is: 'same', urgent: false, text: `This analyser runs Logica ${version}, the newest firmware release.` };
  const tooOld = model.tooOld ? ` It needs Logica ${model.needsLogica} or later; this is ${news.logica}. Update Logica first.` : '';
  if (stock) return none(`Logica's firmware ${version} can replace FNIRSI's on this analyser.${tooOld}`);
  const said = urgent
    ? `This analyser cannot capture without firmware. Firmware ${version} is available for ${it}.`
    : `Firmware ${version} is available for ${it}. It has ${own?.version}.`;
  return { is: 'offered', urgent, text: said + tooOld };
}

/** The version the person can download for `info`, or null: no package for its model, or none this Logica reads. */
export function downloadable(info: Target, news: FirmwareNews | null): string | null {
  const model = news?.firmware?.models.find((m) => m.model === info.model);
  return offerFor(info, news) && model && !model.tooOld ? news!.firmware!.version : null;
}

/** Whether to tell by itself: not again for a version the person dismissed, unless it is urgent. */
export const shown = (offer: Offer, news: FirmwareNews | null, dismissed: string | null): boolean =>
  offer.is === 'offered' && (offer.urgent || dismissed !== news?.firmware?.version);
/**
 * What Logica's bootloader costs, for an analyser on FNIRSI's firmware. Logica does not install it
 * and cannot stop who does, so it says this where it offers firmware that needs it.
 */
export const BOOTLOADER_FACTS = [
  "Installing it erases FNIRSI's bootloader for good. FNIRSI's own updater does not work on this analyser again; FNIRSI's firmware is put back with Logica, from FNIRSI's file.",
  'The case has to be opened, and two settings of the chip have to be right (64 KB + 64 KB of memory, download pin PA13). If they are not, the firmware does not start, or starts late.',
  'One file for the DLA-16 Plus and the DLA-32 Plus. So far it has been installed on a DLA-32 Plus.',
];

/** Whether the plan writes firmware of Logica's: the driver names both images after it. */
export const installsOurs = (plan: Plan): boolean => plan.parts.some((p) => /^Logica \d+\.\d+\.\d+/.test(p.label ?? ''));

const writesDesign = (plan: Plan): boolean => plan.parts.some((p) => p.name === 'FPGA image' && !p.installed);

/** How far the firmware was tried. For a DLA-16 Plus the driver's note in the plan says it. */
const tried = (plan: Plan): string[] =>
  plan.notes.some((note) => note.startsWith('On a DLA-16 Plus')) ? [] : ['It has run on one DLA-32 Plus only.'];

/** What is missing and what to know before Logica's firmware replaces FNIRSI's; empty when it does not. */
export function beforeOurs(target: Target, plan: Plan): string[] {
  if (!installsOurs(plan) || ownFirmware(target) || !plan.parts.some((p) => !p.installed)) return [];
  return [
    // where the plan asks for a tick, its warning says more than this
    ...(plan.confirm ? [] : tried(plan)),
    'It has no Buffer mode: a capture is sent to the computer while it runs.',
    'It captures on USB 3 only. On a USB 2 port the analyser cannot capture.',
    'The threshold can be chosen, from -5.1 V to +5.1 V.',
    "FNIRSI's own software does not work with it.",
    "The way back is FNIRSI's firmware file for your model. Download it from FNIRSI's site before you start.",
  ];
}

/** From what to what, where the driver cannot name FNIRSI's version. */
export function replaces(target: Target, plan: Plan): string | null {
  const to = plan.parts.map((p) => /^Logica \d+\.\d+\.\d+/.exec(p.label ?? '')?.[0]).find(Boolean);
  return to && target.firmware && !ownFirmware(target) ? `This replaces FNIRSI's firmware ${target.firmware} with Logica's firmware ${to.replace('Logica ', '')}.` : null;
}

/** What to know while anything is written: how long, the cable, and the way back. */
export function whileWriting(plan: Plan): string[] {
  if (!plan.parts.some((p) => !p.installed)) return [];
  const design = writesDesign(plan);
  return [
    design
      ? "Writing the FPGA image is the longest part of the update. In a test on a DLA-32 Plus, the bootloader wrote one in 18 seconds."
      : 'It takes a few seconds.',
    'Keep the analyser plugged in until the update has finished.',
    ...(installsOurs(plan) ? ["To go back to FNIRSI's firmware later, choose FNIRSI's firmware file for your model here. FNIRSI's FPGA image goes back with it."] : []),
  ];
}

/** For a file the person chose: nothing in it proves who made it. */
export const UNSIGNED = 'Logica cannot tell who made a file you choose yourself: it checks no signature. Install it only if you trust where it came from.';

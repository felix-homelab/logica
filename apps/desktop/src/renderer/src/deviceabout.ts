// What an analyser says about itself and what it can do, as the rows of "About this analyser"
// (docs/development/ui.md). Everything comes from what the driver reported; a value a device
// does not report is said so, never guessed. No window code here, so it is tested on its own.
import { longTime, type Caps } from './captureplan.ts';

export interface AboutInfo {
  id: string;
  driver: string;
  model: string;
  serial?: string | null;
  firmware?: string | null;
  port?: string | null;
  linkSpeed?: string | null;
  channels: number;
}

export interface AboutCaps extends Caps {
  outputs?: number;
}

export interface Fact {
  label: string;
  value: string;
  /** Why the value is what it is, or what it means. */
  note?: string;
}

const DRIVERS: Record<string, string> = {
  'fnirsi-dla': 'FNIRSI DLA (USB)',
  vla: 'Virtual analyser (network)',
  synthetic: 'Synthetic (built in, for tests)',
};

const count = (n: number): string => n.toLocaleString('en-US');
const plural = (n: number, one: string): string => `${count(n)} ${one}${n === 1 ? '' : 's'}`;
const volts = (v: number): string => `${v > 0 ? '+' : v < 0 ? '−' : ''}${Math.abs(v)} V`;

/** What the firmware field says for an analyser that runs Logica's own firmware: "Logica 0.1.0". */
const OWN_FIRMWARE = /^Logica (\d+\.\d+\.\d+)$/;

/**
 * The version of Logica's own firmware when the analyser runs it, else null. The DLA's driver
 * reports its firmware field as "Logica 0.1.0" for ours and as the vendor's own number ("1.3") for
 * the stock firmware; no other driver has firmware of ours.
 */
export function ownFirmware(info: Pick<AboutInfo, 'driver' | 'firmware'>): { version: string } | null {
  const m = info.driver === 'fnirsi-dla' && info.firmware ? OWN_FIRMWARE.exec(info.firmware) : null;
  return m?.[1] ? { version: m[1] } : null;
}

/**
 * What the window says for an analyser that cannot capture as it is: it waits in its bootloader
 * for firmware ("firmware"), it runs Logica's own firmware without an FPGA design that fits it
 * ("design"), something else stands in the way, such as a USB 2 port ("other"), or it can capture
 * (null). The first two are helped by writing firmware.
 */
export function incapable(info: Pick<AboutInfo, 'driver' | 'firmware'> & { waiting?: string | null; needsFirmware?: boolean }): 'firmware' | 'design' | 'other' | null {
  if (!info.waiting) return null;
  if (!ownFirmware(info)) return 'firmware';
  return info.needsFirmware ? 'design' : 'other';
}

/** The same in a few words. */
export const INCAPABLE = { firmware: 'Waits for firmware', design: 'Needs a firmware update', other: 'Cannot capture yet' };

/** What the badge on an analyser says and what it means, or null when it has none. */
export function firmwareBadge(info: Pick<AboutInfo, 'driver' | 'firmware'>): { text: string; meaning: string } | null {
  const own = ownFirmware(info);
  return own
    ? {
        text: `Logica ${own.version}`,
        meaning: `This analyser runs Logica's own firmware ${own.version}, not FNIRSI's. It is the firmware that Logica's capture designs for the analyser are made for.`,
      }
    : null;
}

/** A length of time as people say it, in days from two days on and in years from two years on. */
function span(seconds: number): string {
  if (seconds >= 2 * 365 * 86_400) return `${Number((seconds / (365 * 86_400)).toPrecision(2))} years`;
  return seconds >= 2 * 86_400 ? `${Math.round(seconds / 86_400)} days` : longTime(seconds);
}

/** A serial of one repeated or counting digit run is a placeholder the maker never set. */
export function isPlaceholderSerial(serial: string): boolean {
  // 1337: what Logica's bootloader, and its firmware before it read the chip's ID, report
  return serial === '1337' || /^(\d)\1+$/.test(serial) || '0123456789'.startsWith(serial) || '1234567890'.startsWith(serial);
}

/** The most samples per channel in `mode`, from the fewest channels to all of them. */
function memory(c: AboutCaps, mode: 'buffer' | 'stream'): Fact | null {
  const shared = c.limits.filter((l) => l.maxSamples != null && (!l.modes?.length || l.modes.includes(mode)));
  const cap = (n: number) => (c.maxSamples != null ? Math.min(n, c.maxSamples) : n);
  if (shared.length) {
    const most = cap(shared[0]!.maxSamples!);
    const least = cap(shared.at(-1)!.maxSamples!);
    return most === least
      ? { label: 'Memory', value: `${count(most)} samples per channel` }
      : {
          label: 'Memory',
          value: `${count(least)} to ${count(most)} samples per channel`,
          note: `The channels share it: the most with ${plural(shared[0]!.maxChannels, 'channel')}, the least with ${shared.at(-1)!.maxChannels}.`,
        };
  }
  return c.maxSamples != null ? { label: 'Longest capture', value: `${count(c.maxSamples)} samples per channel` } : null;
}

/** Who the analyser is: what identifies this one device. */
export function identityFacts(info: AboutInfo): Fact[] {
  const out: Fact[] = [
    { label: 'Model', value: info.model },
    {
      label: 'Firmware',
      value: info.firmware ?? 'Not reported',
      ...(ownFirmware(info)
        ? { note: "Logica's own firmware, not FNIRSI's." }
        : info.firmware && info.driver === 'fnirsi-dla'
          ? { note: "FNIRSI's own firmware (stock)." }
          : info.firmware
            ? {}
            : { note: 'This analyser does not say which firmware it runs.' }),
    },
  ];
  if (info.serial) {
    out.push({
      label: 'Serial number',
      value: info.serial,
      ...(isPlaceholderSerial(info.serial) ? { note: 'A placeholder the maker left in: it does not tell two of these analysers apart. Logica uses the USB port for that.' } : {}),
    });
  } else {
    out.push({ label: 'Serial number', value: 'Not reported' });
  }
  if (info.linkSpeed) out.push({ label: 'Connection', value: info.linkSpeed });
  if (info.port) out.push({ label: 'USB port', value: info.port, note: 'The bus and the hub ports it is plugged into.' });
  out.push({ label: 'Driver', value: DRIVERS[info.driver] ?? info.driver });
  out.push({ label: 'Id', value: info.id, note: 'What agents and the command line call this analyser.' });
  return out;
}

/** What the analyser can do, as its driver reported it. */
export function abilityFacts(info: AboutInfo, c: AboutCaps, rate: (sps: number) => string): Fact[] {
  const out: Fact[] = [{ label: 'Channels', value: count(c.channels.length || info.channels) }];
  if (c.ratesHz.length) {
    const lo = Math.min(...c.ratesHz);
    const hi = Math.max(...c.ratesHz);
    const slower = c.limits.filter((l) => l.maxRateHz < hi);
    out.push({
      label: 'Sample rate',
      value: lo === hi ? rate(lo) : `${rate(lo)} to ${rate(hi)}`,
      ...(slower.length ? { note: 'The fastest rate depends on the mode and on how many channels are on.' } : {}),
    });
  }
  out.push({ label: 'Modes', value: c.modes.map((m) => (m === 'buffer' ? 'Buffer' : 'Stream')).join(', ') });
  for (const mode of c.modes) {
    const m = memory(c, mode);
    const before = out.length;
    if (m && mode === 'buffer') out.push(m);
    else if (m && !out.some((f) => f.label === m.label)) out.push(c.modes.length > 1 ? { ...m, label: 'Longest stream' } : m);
    // a count that is the only limit: how long it lasts at the rates the window offers
    if (m && out.length > before && !m.note && mode === 'stream' && c.maxSamples != null && c.ratesHz.length) {
      const f = out.at(-1);
      const lo = Math.min(...c.ratesHz);
      const hi = Math.max(...c.ratesHz);
      if (f && f.label.startsWith('Longest')) {
        f.note = lo === hi ? `That is ${span(c.maxSamples / lo)} at ${rate(lo)}.` : `That is ${span(c.maxSamples / lo)} at ${rate(lo)}, the slowest rate offered, and ${span(c.maxSamples / hi)} at ${rate(hi)}.`;
      }
    }
  }
  out.push(
    c.threshold
      ? { label: 'Threshold', value: `${volts(c.threshold[0])} to ${volts(c.threshold[1])}`, note: `In steps of ${c.threshold[2]} V.` }
      : { label: 'Threshold', value: 'Fixed', note: 'The voltage at which a signal counts as high cannot be changed.' },
  );
  out.push({ label: 'Trigger', value: c.triggerLevels ? `Hardware, up to ${plural(c.triggerLevels, 'level')}` : 'None' });
  out.push({ label: 'Outputs', value: c.outputs ? `${plural(c.outputs, 'PWM output')}` : 'None' });
  return out;
}

/** Everything as plain text, to paste into a report. */
export function aboutText(info: AboutInfo, c: AboutCaps, rate: (sps: number) => string): string {
  // A real serial number identifies this one piece of hardware: it stays in the window.
  return [...identityFacts(info), ...abilityFacts(info, c, rate)]
    .map((f) => {
      const value = f.label === 'Serial number' && info.serial && !isPlaceholderSerial(info.serial) ? 'Reported, left out of copied text' : f.value;
      return `${f.label}: ${value}`;
    })
    .join('\n');
}

/** For outputs that went off without the person switching them off here. */
export function wentOffText(outputs: number[]): string {
  const which = outputs.length === 1 ? `Output ${outputs[0]} is` : `Outputs ${outputs.join(', ')} are`;
  return `${which} off without being switched off here. The analyser switches its outputs off when nothing reaches it for 5 seconds, as while the computer sleeps, and after an error. Nothing switches them on again by itself.`;
}

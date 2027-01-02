// What the window says about inputs the analyser holds HIGH (#449).

type Name = (channel: number) => string;

const list = (channels: readonly number[], name: Name): string => {
  const names = channels.map(name);
  return names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : names.join('');
};

const are = (n: number): string => (n === 1 ? 'is' : 'are');

/** The accessible name of a channel's button, which has room only for the number and a mark. */
export function chipName(channel: number, name: string, held: boolean): string {
  return `${channel} ${name}${held ? ', held HIGH' : ''}`;
}

export function heldText(held: readonly number[], name: Name): string {
  return `${list(held, name)} ${are(held.length)} held HIGH: the analyser reads HIGH there whatever the wire does, so a HIGH in a capture says nothing. This can happen when a wire is HIGH while the analyser gets its power. Or the signal is above 9 V. Take the wire off or set it LOW first, then reload the FPGA.`;
}

export function beforeReloadText(held: readonly number[], name: Name, outputsOn: boolean): string {
  const outputs = outputsOn
    ? 'Reloading switches the PWM outputs off, and they stay off until you switch them on again.'
    : 'Reloading also switches every PWM output off.';
  return `Take the wire off ${list(held, name)} or set it LOW first: an input whose wire stays HIGH may stay held. ${outputs} It takes about 3 seconds.`;
}

export function afterReloadText(before: readonly number[], held: readonly number[], name: Name): string {
  const free = before.filter((ch) => !held.includes(ch));
  if (held.length === 0) return `Looked again: ${list(free, name)} ${are(free.length)} free.`;
  const freed = free.length > 0 ? `${list(free, name)} ${are(free.length)} free. ` : '';
  return `Looked again: ${freed}${list(held, name)} ${are(held.length)} still held HIGH. Take the wire off or set it LOW, then reload again; or the signal is above 9 V.`;
}

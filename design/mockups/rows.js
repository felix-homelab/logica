// Logica mockups: the signal rows. There is no label column: each trace carries a small coloured
// tag at its left end. Channels are separate blocks with a gap between them; the channels a
// decoder reads form one group with the decoder's name on top and its decoded data inside, and a
// time scale with grid lines runs through everything.
// Loaded before mock.js; SIGNALS, frames and ic come from there.

const DIVS = 10; // major divisions across the view; each is 400 µs in the picture

function annotations(opts) {
  return `
    <div class="trig" style="left:12%"><b>T</b></div>
    ${opts.cursors ? `
    <div class="span" style="left:15.6%;width:28.2%"></div>
    <div class="cursor" style="left:15.6%"><b>A</b></div>
    <div class="cursor" style="left:43.8%"><b>B</b></div>
    <div class="mark top" style="left:89.6%"><b>1</b></div>` : ''}`;
}

function signalRows() {
  // one channel: its tag and its trace, with the high and low lines drawn by mock.js
  const channel = (n) => `<div class="vrow"><span class="vtag" style="--c:var(--ch-${n})">${n} · ${SIGNALS[n].name}</span><div class="trace" data-sig="${n}"></div></div>`;
  // what a decoder read from the channels above it
  const decoded = (n, what) => `<div class="vband"><span class="vwhat">${what}</span>${frames(SIGNALS[n].dec)}</div>`;
  const analog = `<div class="vrow ana"><span class="vtag" style="--c:var(--ch-4)">Fan duty</span><div class="trace" data-ana></div></div>`;
  // a decoder and its channels; `weight` is its number of channel rows and `fixed` the height of
  // its header and decoded lines, so every channel in the window gets the same height
  const group = (c, name, note, weight, fixed, inner) => `<div class="vgroup" style="--c:var(--ch-${c});flex:${weight} 1 ${fixed}px">
      <div class="vgh"><b>${name}</b><span>${note}</span>${ic('chev')}</div>${inner}</div>`;
  const solo = (n) => `<div class="vsolo">${channel(n)}</div>`;
  return group(1, 'I²C', '100 kHz · SCL on 0, SDA on 1', 2, 52, channel(0) + channel(1) + decoded(1, 'I²C'))
    + group(2, 'UART', '115200 8N1 · TX on 2, RX on 3', 2, 81, channel(2) + decoded(2, 'TX') + channel(3) + decoded(3, 'RX'))
    + group(4, 'PWM', '6.94 kHz · on 4, duty cycle as a curve', 3.2, 23, channel(4) + analog)
    + solo(5) + solo(6) + solo(7);
}

function waveformRows(opts) {
  // the scale: a label at every division, four minor ticks between, and the same divisions as
  // grid lines through every row
  const labels = Array.from({ length: DIVS }, (_, i) => `<span style="left:${(i * 100) / DIVS}%">${(i * 0.4).toFixed(1)} ms</span>`).join('');
  return `
  <div class="wave v">
    <div class="mini" data-mini><div class="view" style="left:22%;width:31%"></div></div>
    <div class="ruler scale">${labels}</div>
    ${opts.cursors ? '<div class="readout"><span>A <b>0.624 ms</b></span><span>B <b>1.752 ms</b></span><span>B − A <b>1.128 ms</b></span></div>' : ''}
    <div class="rows vrows">${signalRows()}<div class="vgrid"></div><div class="overlay">${annotations(opts)}</div></div>
  </div>`;
}

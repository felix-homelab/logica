// Logica mockups: builds the static pictures. Not application code.
// A page sets window.SCREEN = { side, insp, bottom, ... } and loads this file.
// ?theme=light switches the theme.

const theme = new URLSearchParams(location.search).get('theme') ?? 'dark';
document.documentElement.dataset.theme = theme;

const ICONS = {
  device: 'M3 6h14v8H3zM6 14v3M14 14v3M6 9h2M10 9h2',
  channels: 'M2 6h4V3h4v3h4V3h4M2 14h3v-3h5v3h3v-3h5',
  decoders: 'M3 5h14M3 10h9M3 15h12',
  search: 'M9 3a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM14 14l4 4',
  analysis: 'M3 17V9M8 17V4M13 17v-6M18 17V7',
  activity: 'M2 10h4l2-6l4 12l2-6h4',
  settings: 'M10 7a3 3 0 1 0 0 6a3 3 0 0 0 0-6zM10 2v2M10 16v2M2 10h2M16 10h2M4.5 4.5l1.4 1.4M14.1 14.1l1.4 1.4M4.5 15.5l1.4-1.4M14.1 5.9l1.4-1.4',
  play: 'M6 4l10 6l-10 6z',
  file: 'M5 2h7l4 4v12H5zM12 2v4h4',
  plus: 'M10 4v12M4 10h12',
  x: 'M5 5l10 10M15 5L5 15',
  agent: 'M10 2l2.2 5.8L18 10l-5.8 2.2L10 18l-2.2-5.8L2 10l5.8-2.2z',
  person: 'M10 3a3 3 0 1 0 0 6a3 3 0 0 0 0-6zM4 17c0-3 3-5 6-5s6 2 6 5',
  chev: 'M6 8l4 4l4-4',
  zoomin: 'M9 3a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM14 14l4 4M9 6v6M6 9h6',
  zoomout: 'M9 3a6 6 0 1 0 0 12a6 6 0 0 0 0-12zM14 14l4 4M6 9h6',
  fit: 'M3 7V3h4M17 7V3h-4M3 13v4h4M17 13v4h-4',
  marker: 'M5 18V3h10l-3 4l3 4H5',
  warn: 'M10 3l8 14H2zM10 8v4M10 14.5v.5',
  ok: 'M4 10l4 4l8-9',
  save: 'M4 3h10l3 3v11H4zM7 3v5h6V3M7 17v-5h6v5',
  eye: 'M2 10s3-5 8-5s8 5 8 5s-3 5-8 5s-8-5-8-5zM10 8a2 2 0 1 0 0 4a2 2 0 0 0 0-4z',
  stop: 'M5 5h10v10H5z',
  export: 'M10 13V3M6 7l4-4l4 4M4 13v4h12v-4',
  usb: 'M10 2v13M10 15a2 2 0 1 0 0 3a2 2 0 0 0 0-3zM7 5l3-3l3 3M5 8v3l5 2M15 7v3l-5 2',
};
const ic = (n) => `<svg class="ic" viewBox="0 0 20 20"><path d="${ICONS[n]}"/></svg>`;
const MARK = '<svg viewBox="0 0 64 64"><path d="M14 10v40h14v-18h13v18h9" fill="none" stroke="currentColor" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/></svg>';

// ---------- signals: time runs 0..1000; a signal is a start level and a list of toggle times ----------
function clockFrom(t0, half, n) { const e = []; for (let i = 0; i < n; i++) e.push(t0 + i * half); return e; }
function i2c(t0, bytes, nack) {
  const half = 8; const scl = []; const sda = []; const frames = [];
  sda.push(t0); scl.push(t0 + 5); // start: SDA falls while SCL high, then SCL falls
  frames.push({ a: t0 - 3, b: t0 + 7, text: 'S', kind: 'ctl' });
  let t = t0 + 5; let level = 0;
  bytes.forEach((byte, k) => {
    const start = t + 3;
    const bits = [...byte.v.toString(2).padStart(8, '0')].map(Number);
    bits.push(nack && k === bytes.length - 1 ? 1 : 0);
    bits.forEach((bit) => {
      if (bit !== level) { sda.push(t + 3); level = bit; }
      scl.push(t + half); scl.push(t + 2 * half); t += 2 * half;
    });
    const bad = nack && k === bytes.length - 1;
    frames.push({ a: start, b: t - 15, text: byte.t, kind: bad ? 'bad' : '' });
    frames.push({ a: t - 14, b: t + 1, text: bad ? 'N' : 'A', kind: bad ? 'bad' : 'ctl' });
  });
  if (level !== 0) sda.push(t + 3);
  scl.push(t + half); sda.push(t + half + 5); // stop
  frames.push({ a: t + half + 2, b: t + half + 12, text: 'P', kind: 'ctl' });
  return { scl, sda, frames, end: t + half + 12 };
}
function uart(t0, text, bit) {
  const e = []; const frames = []; let t = t0;
  for (const ch of text) {
    const code = ch.charCodeAt(0); let level = 1;
    const bits = [0, ...[...code.toString(2).padStart(8, '0')].reverse().map(Number), 1];
    bits.forEach((b, i) => { if (b !== level) { e.push(t + i * bit); level = b; } });
    const label = code === 13 ? '\\r' : code === 10 ? '\\n' : ch === ' ' ? '␠' : ch;
    frames.push({ a: t + bit, b: t + 9 * bit, text: label });
    t += 10 * bit + bit;
  }
  return { e, frames };
}
const A = i2c(120, [{ v: 0x90, t: '0x48 W' }, { v: 0x20, t: '0x20' }, { v: 0x57, t: '0x57' }]);
const B = i2c(660, [{ v: 0x91, t: '0x48 R' }, { v: 0xff, t: '0xFF' }], true);
const TX = uart(40, 'T=23.5', 5.2); const TX2 = uart(560, 'ERR 7\r\n', 5.2);
const RX = uart(430, 'ok', 5.2);
const SIGNALS = [
  { n: 0, name: 'SCL', init: 1, e: [...A.scl, ...B.scl] },
  { n: 1, name: 'SDA', init: 1, e: [...A.sda, ...B.sda], dec: { name: 'I²C', frames: [...A.frames, ...B.frames], c: 1 } },
  { n: 2, name: 'UART TX', init: 1, e: [...TX.e, ...TX2.e], dec: { name: 'UART 115200 8N1', frames: [...TX.frames, ...TX2.frames], c: 2 } },
  { n: 3, name: 'UART RX', init: 1, e: RX.e, dec: { name: 'UART 115200 8N1', frames: RX.frames, c: 3 } },
  { n: 4, name: 'FAN PWM', init: 0, e: clockFrom(6, 0, 0).concat(...Array.from({ length: 28 }, (_, i) => [6 + i * 36, 6 + i * 36 + (i < 14 ? 11 : 24)])) },
  { n: 5, name: 'IRQ', init: 1, e: [402, 418, 884, 930] },
  { n: 6, name: 'RESET', init: 1, e: [] },
  { n: 7, name: 'D7', init: 0, e: [] },
];

function tracePath(sig, w, h) {
  const hi = 3; const lo = h - 3; const x = (t) => (t / 1000) * w;
  let level = sig.init; let d = `M0 ${level ? hi : lo}`;
  for (const t of [...sig.e].sort((a, b) => a - b)) { d += `H${x(t).toFixed(1)}`; level = 1 - level; d += `V${level ? hi : lo}`; }
  return `${d}H${w}`;
}
function drawTraces(root) {
  root.querySelectorAll('[data-sig]').forEach((el) => {
    const sig = SIGNALS[+el.dataset.sig]; const w = el.clientWidth; const h = el.clientHeight;
    // the two levels a digital signal can have, as reference lines with their names at the right end
    const hi = 3; const lo = h - 3;
    el.innerHTML = `<svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none"><path class="level" d="M0 ${hi}H${w}M0 ${lo}H${w}"/><path d="${tracePath(sig, w, h)}" fill="none" stroke="var(--ch-${sig.n})" stroke-width="1.6"/></svg>`
      + `<span class="lv" style="top:${hi - 6}px">1</span><span class="lv" style="top:${lo - 6}px">0</span>`;
  });
  root.querySelectorAll('[data-ana]').forEach((el) => {
    const w = el.clientWidth; const h = el.clientHeight; let d = '';
    for (let px = 0; px <= w; px += 3) { const t = (px / w) * 1000; const v = t < 510 ? 0.3 : 0.3 + 0.37 * (1 - Math.exp(-(t - 510) / 60)); d += `${px ? 'L' : 'M'}${px} ${(h - 8 - v * (h - 16)).toFixed(1)}`; }
    // an analog row has a value scale: a reference line and its value at 0, 25, 50, 75 and 100 %
    const y = (v) => h - 8 - v * (h - 16);
    const steps = [0, 0.25, 0.5, 0.75, 1];
    el.innerHTML = `<svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none"><path class="level" d="${steps.map((v) => `M0 ${y(v).toFixed(1)}H${w}`).join('')}"/><path d="${d}" fill="none" stroke="var(--ch-4)" stroke-width="1.6"/></svg>`
      + steps.filter((v) => v !== 0.25 && v !== 0.75).map((v) => `<span class="lv" style="top:${(y(v) - 6).toFixed(1)}px">${v * 100} %</span>`).join('');
  });
  root.querySelectorAll('[data-mini]').forEach((el) => {
    const w = el.clientWidth; const h = el.clientHeight; let d = '';
    for (let i = 0; i < 160; i++) { const v = (Math.sin(i * 12.9898) * 43758.5453) % 1; const a = Math.abs(v) * (i % 23 < 9 ? 1 : 0.15); d += `M${(i / 160) * w} ${h - 3}v${-a * (h - 7)}`; }
    el.insertAdjacentHTML('afterbegin', `<svg viewBox="0 0 ${w} ${h}" style="position:absolute;inset:0;width:100%;height:100%"><path d="${d}" stroke="var(--text-3)" stroke-width="1.5"/></svg>`);
  });
  root.querySelectorAll('[data-thumb]').forEach((el, k) => {
    const sig = SIGNALS[[1, 2, 4, 0][k % 4]];
    el.innerHTML = `<svg viewBox="0 0 96 30" preserveAspectRatio="none"><path d="${tracePath({ ...sig, e: sig.e.filter((t) => t < 420).map((t) => t * 2.3) }, 96, 30)}" fill="none" stroke="var(--ch-${sig.n})" stroke-width="1.2"/></svg>`;
  });
}

// ---------- pieces ----------
const frames = (dec) => dec.frames.map((f) => `<div class="frame ${f.kind ?? ''} ${f.text === '0x57' ? 'on' : ''}" style="--c:var(--ch-${dec.c});left:${f.a / 10}%;width:${(f.b - f.a) / 10}%">${f.text}</div>`).join('');

// The waveform. Its label column is the channel list: there is no second list beside it.
function waveform(opts = {}) {
  return waveformRows(opts);
  const rows = SIGNALS.map((s) => `
    <div class="wrow"><div class="lab" style="--c:var(--ch-${s.n})"><span class="n">${s.n}</span><span class="sw"></span>${s.name}</div><div class="trace" data-sig="${s.n}"></div></div>
    ${s.dec ? `<div class="wrow dec"><div class="lab">${s.dec.name}</div><div class="trace">${frames(s.dec)}</div></div>` : ''}
    ${s.n === 4 ? '<div class="wrow ana"><div class="lab" style="--c:var(--ch-4)"><span class="n">~</span><span class="sw"></span>Fan duty<span class="v">%</span></div><div class="trace" data-ana></div></div>' : ''}`).join('');
  const ticks = Array.from({ length: 10 }, (_, i) => `<span style="left:${i * 10}%">${(i * 0.4).toFixed(1)} ms</span>`).join('');
  return `
  <div class="wave">
    <div class="mini" data-mini><div class="view" style="left:22%;width:31%"></div></div>
    <div class="ruler">${ticks}</div>
    <div class="rows">${rows}
      <div class="wrow more"><div class="lab">${ic('plus')} Add decoder</div><div class="trace"></div></div>
      <div class="overlay">
        <div class="trig" style="left:12%"><b>T</b></div>
        ${opts.cursors ? `
        <div class="span" style="left:15.6%;width:28.2%"></div>
        <div class="cursor" style="left:15.6%"><b>A</b></div>
        <div class="cursor" style="left:43.8%"><b>B</b></div>
        <div class="spanlab" style="left:29.7%">Δ 1.128 ms · SCL 100.2 kHz</div>
        <div class="mark" style="left:89.6%"><span><i>Claude</i> · Device did not acknowledge</span></div>` : ''}
        ${opts.popover ? `
        <div class="pop" style="left:37.4%;top:92px"><b>I²C write to 0x48</b>
          <div class="dim">Register 0x20 set to <span class="mono">0x57</span> (87). Acknowledged.</div>
          <div class="links"><span>Why I²C?</span><span>Show in table</span><span>Add marker</span></div></div>` : ''}
      </div>
    </div>
  </div>`;
}

const toolbar = `<div class="tools">
    <span class="btn primary">${ic('play')} Capture</span>
    <span class="btn ghost">DLA-32 Plus · 250 MS/s · 4 ms ${ic('chev')}</span>
    <span class="grow"></span>
    <span class="mono faint">400 µs / div</span>
    <span class="btn ghost">${ic('zoomout')}</span><span class="btn ghost">${ic('zoomin')}</span><span class="btn ghost">${ic('fit')}</span>
    <span class="sep"></span>
    <span class="btn ghost">${ic('marker')}</span><span class="btn ghost">${ic('export')}</span>
  </div>`;

const sideDevice = `
  <div class="phead">FNIRSI DLA-32 Plus<span class="grow"></span><span class="state"><i class="led"></i>Ready</span></div>
  <div class="pbody">
    <div class="sec"><h4>Capture<span class="grow"></span><span class="act">I²C sensor bus ▾</span></h4>
      <div class="field"><label>Mode</label><span class="seg"><span class="on">Buffer</span><span>Stream</span></span></div>
      <div class="field"><label>Sample rate</label><div class="input"><span class="grow mono">250</span><span class="unit">MS/s ▾</span></div></div>
      <div class="field"><label>Duration</label><div class="input"><span class="grow mono">4</span><span class="unit">ms</span></div></div>
      <div class="field"><label>Threshold</label><div class="input"><span class="grow mono">1.65</span><span class="unit">V · 3.3 V logic ▾</span></div></div>
      <div class="field"><label>Channels</label><div class="input"><span class="grow">0 to 7</span><span class="unit">8 of 32 ▾</span></div></div>
    </div>
    <div class="sec"><h4>Trigger<span class="grow"></span><span class="act">Add step</span></h4>
      <div class="step"><span class="k">1</span><span><b>SDA</b> falls while <b>SCL</b> is high</span>${ic('x')}</div>
      <div class="step"><span class="k">2</span><span>then <b>IRQ</b> falls</span>${ic('x')}</div>
      <div class="field" style="margin-top:10px"><label>Position</label><div><div class="slider"><i style="width:12%"></i><b style="left:12%"></b></div></div></div>
      <div class="note">Keeps 0.48 ms before the trigger and 3.52 ms after it.</div>
    </div>
    <div class="sec"><h4>Outputs<span class="grow"></span><span class="act">Set up</span></h4>
      <div class="note">All four PWM outputs are off.</div>
    </div>
    <div style="margin-top:auto"><span class="btn primary big">${ic('play')} Capture <kbd>Ctrl R</kbd></span></div>
  </div>`;

const sideActivity = `
  <div class="phead">Activity<span class="grow"></span><span class="btn agent">${ic('stop')} Stop agent actions</span></div>
  <div class="pbody"><div class="feed">
    <div class="ev agent">${ic('agent')}<span>Added a marker: <b>Device did not acknowledge</b></span><span class="t">14:02:11</span><span class="undo">Undo · Show</span></div>
    <div class="ev agent">${ic('agent')}<span>Searched I²C for <span class="mono">NACK</span>: 1 result</span><span class="t">14:02:10</span></div>
    <div class="ev agent">${ic('agent')}<span>Added decoder <b>I²C</b> on SCL, SDA</span><span class="t">14:02:07</span><span class="undo">Undo</span></div>
    <div class="ev agent">${ic('agent')}<span>Captured 4 ms from <b>DLA-32 Plus</b></span><span class="t">14:02:04</span></div>
    <div class="ev">${ic('person')}<span>Renamed channel 4 to <b>FAN PWM</b></span><span class="t">14:01:40</span><span class="undo">Undo</span></div>
    <div class="ev">${ic('person')}<span>Set threshold to 1.65 V</span><span class="t">14:01:22</span><span class="undo">Undo</span></div>
  </div>
  <div class="note" style="margin-top:auto">The violet star marks what Claude Code did. Agents can never switch an output on.</div></div>`;

const inspInspect = `
  <div class="phead">Inspect<span class="grow"></span><span class="btn ghost">${ic('x')}</span></div>
  <div class="pbody">
    <div class="sec"><h4>Cursors</h4><dl class="kv">
      <dt>A</dt><dd>0.624 ms</dd><dt>B</dt><dd>1.752 ms</dd><dt>B − A</dt><dd>1.128 ms</dd></dl></div>
    <div class="sec"><h4>SCL between cursors</h4><dl class="kv">
      <dt>Frequency</dt><dd>100.2 kHz</dd><dt>Duty cycle</dt><dd>49.8 %</dd><dt>Shortest pulse</dt><dd>4.96 µs</dd></dl></div>
    <div class="why"><b>Why Logica reads this as I²C</b>
      <ul><li>Channel 0 is a steady 100 kHz clock in bursts.</li><li>Channel 1 changes only while the clock is low, except at starts and stops.</li></ul></div>
  </div>`;

const inspStats = `
  <div class="phead">Measurements<span class="grow"></span><span class="btn ghost">${ic('x')}</span></div>
  <div class="pbody">
    <div class="sec"><h4>SCL period<span class="grow"></span><span class="act">Whole capture ▾</span></h4>
      <div class="hist">${[2, 4, 9, 22, 41, 38, 19, 8, 3, 1, 0, 1].map((v) => `<i style="height:${v * 2.4}%"></i>`).join('')}</div>
      <dl class="kv" style="margin-top:10px"><dt>Mean</dt><dd>9.98 µs</dd><dt>Minimum</dt><dd>9.92 µs</dd><dt>Maximum</dt><dd>10.36 µs</dd><dt>Standard deviation</dt><dd>0.06 µs</dd></dl>
      <div class="note warnnote">${ic('warn')}<span>One period is 10.36 µs: the device held the clock low before byte 2.</span></div></div>
    <div class="sec"><h4>Between markers</h4><dl class="kv">
      <dt>Trigger → write ends</dt><dd>1.288 ms</dd><dt>Write ends → IRQ falls</dt><dd>0.320 ms</dd><dt>IRQ falls → NACK</dt><dd>1.976 ms</dd></dl></div>
  </div>`;

const strip = (on, extra) => `<div class="btabs"><a class="${on === 0 ? 'on' : ''}">Decoded data</a><a class="${on === 1 ? 'on' : ''}">I²C transactions</a><a>UART terminal</a><a>Search</a><span class="grow"></span>${extra ?? ''}</div>`;
const bottomClosed = strip(-1, `<span class="res bad">${ic('warn')} 1 problem</span><span class="btn ghost" style="transform:rotate(180deg)">${ic('chev')}</span>`);
const bottomDecoded = `${strip(0, `<div class="input" style="width:200px">${ic('search')}<span class="faint grow">Filter</span></div><span class="btn ghost">${ic('chev')}</span>`)}
  <table><tr><th class="r" style="width:100px">Time</th><th style="width:130px">Decoder</th><th style="width:190px">Value</th><th>In words</th></tr>
    <tr><td class="m r">0.160 ms</td><td><span class="tag" style="--c:var(--ch-2)"></span>UART TX</td><td class="m">T=23.5</td><td class="dim">Text, 6 bytes</td></tr>
    <tr><td class="m r">0.480 ms</td><td><span class="tag" style="--c:var(--ch-1)"></span>I²C</td><td class="m">0x48 ← 20 57</td><td class="dim">Write: register 0x20 set to 0x57</td></tr>
    <tr class="on"><td class="m r">1.388 ms</td><td><span class="tag" style="--c:var(--ch-1)"></span>I²C</td><td class="m">0x57</td><td class="dim">Second data byte of the write</td></tr>
    <tr><td class="m r">1.720 ms</td><td><span class="tag" style="--c:var(--ch-3)"></span>UART RX</td><td class="m">ok</td><td class="dim">Text, 2 bytes</td></tr>
    <tr class="bad"><td class="m r">2.640 ms</td><td><span class="tag" style="--c:var(--ch-1)"></span>I²C</td><td class="m">0x48 → FF</td><td><span class="res bad">${ic('warn')} Read not acknowledged</span></td></tr>
  </table>`;
const bottomI2c = `${strip(1, `<span class="btn ghost">${ic('export')}</span><span class="btn ghost">${ic('chev')}</span>`)}
  <table><tr><th class="r" style="width:100px">Start</th><th style="width:90px">Address</th><th style="width:90px">Direction</th><th style="width:150px">Data</th><th>Result</th></tr>
    <tr><td class="m r">0.480 ms</td><td class="m">0x48</td><td>Write</td><td class="m">20 57</td><td class="dim">Acknowledged</td></tr>
    <tr class="bad on"><td class="m r">2.640 ms</td><td class="m">0x48</td><td>Read</td><td class="m">FF</td><td><span class="res bad">${ic('warn')} Not acknowledged after byte 1</span></td></tr>
    <tr class="detail"><td></td><td colspan="4"><b>Why this is marked.</b> The read ended after one byte with a NACK, and the byte is 0xFF: SDA stayed high, so the device may not have driven the bus at all. UART TX reports <span class="mono">ERR 7</span> 0.4 ms earlier.</td></tr>
  </table>`;

function shell(s) {
  const rail = ['device', 'search', 'analysis', 'activity']
    .map((k) => `<a class="${s.side === k || (k === 'analysis' && s.insp === 'stats') ? 'on' : ''}">${ic(k)}${k === 'activity' && !s.start ? '<span class="badge">4</span>' : ''}</a>`).join('');
  const sides = { device: sideDevice, activity: sideActivity };
  const insps = { inspect: inspInspect, stats: inspStats };
  const bottoms = { decoded: bottomDecoded, i2c: bottomI2c };
  const tabs = s.start
    ? `<div class="tab on">Start</div>`
    : `<div class="tab on">sensor-board.lacap<span class="x">${ic('x')}</span></div><div class="tab">fan-startup.lacap</div>`;
  const body = s.start ? startScreen() : `
      <div class="side" ${s.side ? '' : 'style="border:0"'}>${sides[s.side] ?? ''}</div>
      <div class="centre" style="--bottom:${s.bottom ? (s.bottomHeight ?? 214) : 33}px">${toolbar}${waveform(s)}
        <div class="bottom">${bottoms[s.bottom] ?? bottomClosed}</div></div>
      <div class="insp" ${s.insp ? '' : 'style="border:0"'}>${insps[s.insp] ?? ''}</div>`;
  document.body.innerHTML = `
  <div class="app">
    <div class="top"><div class="brand">${MARK}</div><div class="tabs">${tabs}<div class="tab plus">${ic('plus')}</div></div>
      <span class="grow"></span><div class="palette">${ic('search')} Search commands<kbd>Ctrl K</kbd></div><span class="grow"></span>
      <div class="topright">${s.start ? '' : `<span class="state agentstate"><i class="led agent"></i>Claude Code</span>`}</div></div>
    <div class="main" style="--side:${s.side ? 288 : 0}px;--insp:${s.insp ? 272 : 0}px">
      <div class="rail">${rail}<span class="grow"></span><a>${ic('settings')}</a></div>${body}
    </div>
    <div class="status"><span><i class="led"></i>DLA-32 Plus ready</span>${s.start ? '' : '<span>250 MS/s · 4 ms · 8 channels</span>'}
      <span class="grow"></span>${s.start ? '' : '<span>Saved</span>'}</div>
  </div>`;
  drawTraces(document.body);
}

function startScreen() {
  const recents = [['sensor-board.lacap', 'I²C, UART, PWM · 4 ms at 250 MS/s', 'Today 14:02'], ['fan-startup.lacap', 'PWM · 2 s at 1 MS/s', 'Today 11:37'],
    ['bootlog.sr', 'UART · from sigrok', 'Yesterday'], ['spi-flash-read.lacap', 'SPI · 120 ms at 50 MS/s', '28 November']]
    .map(([n, d, t]) => `<div class="recent"><div class="thumb" data-thumb></div><div><b>${n}</b><div class="note">${d}</div></div><span class="faint" style="font-size:var(--size-1)">${t}</span></div>`).join('');
  return `<div class="start">
    <div><h1>${MARK} Logica</h1>
      <div class="tiles">
        <div class="tile pri">${ic('play')}<b>Capture</b><span class="note">From the DLA-32 Plus, with your last settings.</span></div>
        <div class="tile">${ic('file')}<b>Open a file</b><span class="note">Or drop one here.</span></div>
        <div class="tile">${ic('channels')}<b>Try without hardware</b><span class="note">Sample UART, I²C and SPI signals.</span></div>
      </div>
      <h3>Recent</h3>${recents}
    </div>
    <div>
      <h3 style="margin-top:8px">Analysers</h3>
      <div class="dev"><div class="grow"><b>FNIRSI DLA-32 Plus</b><div class="note">32 channels · up to 1 GS/s</div></div><span class="state"><i class="led"></i>Ready</span></div>
      <div class="dev"><div class="grow"><b>Virtual analyser</b><div class="note">Not running</div></div><span class="btn">Start</span></div>
      <h3>Work with an AI agent</h3>
      <div class="note">An agent such as Claude Code works in this window with you. You see every step and can undo it.</div>
      <pre class="cmd">claude mcp add logica -- logica mcp</pre>
    </div></div>`;
}

shell(window.SCREEN);

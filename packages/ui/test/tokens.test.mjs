// The token set meets WCAG AA in both themes (docs/development/ui.md, "Accessibility"): text
// 4.5:1 on every surface it sits on, control outlines 3:1, channel colours readable on the
// waveform. It also keeps one meaning per colour: the agents' colour is not the accent.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '..', 'src', 'tokens.css'), 'utf8');

/** The custom properties declared in the rule whose selector ends with `selector`. */
function block(selector) {
  const at = css.indexOf(`${selector} {`);
  assert.ok(at >= 0, `${selector} is missing`);
  const body = css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at));
  return Object.fromEntries([...body.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
}

const themes = { dark: block(':root[data-theme="dark"]'), light: block(':root[data-theme="light"]') };

const lum = (hex) => {
  const [r, g, b] = [1, 3, 5]
    .map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
const hue = (hex) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  if (d === 0) return 0;
  const h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return (h * 60 + 360) % 360;
};

const surfaces = ['--bg-0', '--bg-1', '--bg-2', '--bg-3'];
const channels = Array.from({ length: 8 }, (_, i) => `--ch-${i}`);

test('both themes define the same tokens', () => {
  assert.deepEqual(Object.keys(themes.light).sort(), Object.keys(themes.dark).sort());
});

for (const [name, t] of Object.entries(themes)) {
  const check = (fg, bg, min) => {
    const r = ratio(t[fg], t[bg]);
    assert.ok(r >= min, `${name}: ${fg} on ${bg} is ${r.toFixed(2)}, needs ${min}`);
  };

  test(`${name}: text and state colours meet 4.5:1 on every surface`, () => {
    for (const fg of ['--text', '--text-2', '--text-3', '--accent', '--warn', '--bad', '--agent']) {
      for (const bg of surfaces) check(fg, bg, 4.5);
    }
    check('--accent-text', '--accent', 4.5);
  });

  test(`${name}: control outlines meet 3:1`, () => {
    for (const bg of ['--bg-0', '--bg-1', '--bg-2']) check('--outline', bg, 3);
  });

  test(`${name}: channel colours are readable on the waveform and in the panels`, () => {
    for (const c of channels) {
      check(c, '--bg-0', 4.5);
      check(c, '--bg-1', 4.5);
    }
  });

  test(`${name}: the agents' colour is not the accent`, () => {
    const d = Math.abs(hue(t['--accent']) - hue(t['--agent']));
    assert.ok(Math.min(d, 360 - d) >= 60, `${name}: --accent and --agent are ${Math.min(d, 360 - d).toFixed(0)} degrees apart`);
  });
}

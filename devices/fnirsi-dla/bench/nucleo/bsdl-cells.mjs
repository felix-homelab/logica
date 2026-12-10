#!/usr/bin/env node
// Says which FPGA pin a boundary-scan cell is, from Pango's description of the part.
//
//   node bsdl-cells.mjs <file.bsm> cells <n> [<n> ...]   the pad and the pin of each cell
//   node bsdl-cells.mjs <file.bsm> sample <bits>         every pin of a `JTAG SAMPLE` reply
//
// The description file (PGL22G_MBG324.bsm) comes with Pango Design Suite. It is Pango's and
// is not in this repository: pass the path of your own copy. Nothing here needs a package.

import { readFileSync } from 'node:fs';

/** Reads the cells and the pad-to-pin map out of a BSDL text. */
export function parseBsdl(text) {
  const code = text
    .split(/\r?\n/)
    .filter((line) => !line.trimStart().startsWith('--'))
    .join('\n');

  const length = /attribute\s+BOUNDARY_LENGTH\s+of\s+\w+\s*:\s*entity\s+is\s+(\d+)/i.exec(code);
  if (!length) throw new Error('the file has no BOUNDARY_LENGTH: is it a BSDL file?');

  // "493 (BC_7, R0_PAD0, bidir, X, 492, 1, Z)," and "492 (BC_2, *, control, 1),"
  const cells = new Map();
  const cell = /"\s*(\d+)\s*\(\s*\w+\s*,\s*([\w*]+)\s*,\s*(\w+)\s*,\s*[\w]+\s*(?:,\s*(\d+)\s*,\s*([01])\s*,\s*\w+\s*)?\)/g;
  for (const match of code.matchAll(cell)) {
    cells.set(Number(match[1]), {
      pad: match[2] === '*' ? null : match[2],
      kind: match[3].toLowerCase(),
      control: match[4] === undefined ? null : Number(match[4]),
      offWhen: match[5] === undefined ? null : Number(match[5]),
    });
  }
  if (cells.size !== Number(length[1])) {
    throw new Error(`the file says ${length[1]} cells but ${cells.size} could be read`);
  }

  // "R0_PAD16 : B15," inside the PIN_MAP_STRING; supply pins are in brackets and are skipped.
  const pins = new Map();
  const map = /PIN_MAP_STRING\s*:=([\s\S]*?);/i.exec(code);
  if (!map) throw new Error('the file has no PIN_MAP_STRING');
  for (const match of map[1].matchAll(/"?\s*(\w+)\s*:\s*([A-Z]+\d+)\s*,?\s*"/g)) {
    pins.set(match[1], match[2]);
  }
  return { cells, pins };
}

function describe(bsdl, number) {
  const cell = bsdl.cells.get(number);
  if (!cell) return `cell ${number}: the part has cells 0 to ${bsdl.cells.size - 1}`;
  if (cell.pad) {
    return `cell ${number}: pad ${cell.pad}, pin ${bsdl.pins.get(cell.pad) ?? 'not in the pin map'}`;
  }
  if (cell.kind === 'control') {
    const of = [...bsdl.cells.values()].find((other) => other.control === number && other.pad);
    return `cell ${number}: the output switch of pad ${of?.pad ?? '?'}, pin ${
      (of && bsdl.pins.get(of.pad)) ?? '?'
    } (not the pin's level)`;
  }
  return `cell ${number}: inside the part, no pin`;
}

function describeSample(bsdl, bits) {
  if (!/^[01]+$/.test(bits) || bits.length !== bsdl.cells.size) {
    throw new Error(`a sample is ${bsdl.cells.size} characters 0 or 1; this one has ${bits.length}`);
  }
  const lines = [];
  for (const [number, cell] of [...bsdl.cells].sort((a, b) => a[0] - b[0])) {
    if (!cell.pad) continue;
    const level = bits[number];
    let drives = '';
    if (cell.control !== null && cell.control !== number) {
      drives = Number(bits[cell.control]) === cell.offWhen ? 'input' : 'driven by the FPGA';
    }
    lines.push(
      `${(bsdl.pins.get(cell.pad) ?? '?').padEnd(4)} ${cell.pad.padEnd(10)} ${level}  ${drives}  (cell ${number})`,
    );
  }
  return lines.sort().join('\n');
}

function main(argv) {
  const [file, mode, ...rest] = argv;
  if (!file || !['cells', 'sample'].includes(mode) || rest.length === 0) {
    console.error('usage: bsdl-cells.mjs <file.bsm> cells <n> [<n> ...]');
    console.error('       bsdl-cells.mjs <file.bsm> sample <bits>');
    return 2;
  }
  const bsdl = parseBsdl(readFileSync(file, 'latin1'));
  if (mode === 'cells') {
    for (const text of rest) {
      const number = Number(text);
      if (!Number.isInteger(number)) throw new Error(`"${text}" is not a cell number`);
      console.log(describe(bsdl, number));
    }
  } else {
    console.log(describeSample(bsdl, rest[0]));
  }
  return 0;
}

if (process.argv[1] && import.meta.url.endsWith(process.argv[1].replace(/\\/g, '/').split('/').pop())) {
  try {
    process.exitCode = main(process.argv.slice(2));
  } catch (error) {
    console.error(`error: ${error.message}`);
    process.exitCode = 1;
  }
}

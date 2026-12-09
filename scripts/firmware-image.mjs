#!/usr/bin/env node
// Says how large a firmware image is, and writes it as the plain bytes a flash holds.
//
//   node scripts/firmware-image.mjs <elf> [--limit <bytes>] [--bin <file>] [--symbols]
//
// <elf> is what `cargo build --target riscv32imac-unknown-none-elf` leaves in target/. The image
// is every byte the file loads, from the lowest load address to the highest; --limit fails when
// it is larger, --bin writes it (gaps filled with 0xFF, as erased flash reads), --symbols lists
// the functions and constants by size. It reads the ELF itself, so the pinned toolchain needs no
// extra component for it.
import { readFileSync, writeFileSync } from 'node:fs';

function fail(message) {
  console.error(`error: ${message}`);
  process.exit(1);
}

const args = process.argv.slice(2);
let file;
let limit;
let bin;
let symbols = false;
while (args.length > 0) {
  const a = args.shift();
  if (a === '--limit') limit = Number(args.shift());
  else if (a === '--bin') bin = args.shift();
  else if (a === '--symbols') symbols = true;
  else if (file === undefined && !a.startsWith('-')) file = a;
  else fail(`unexpected argument '${a}'`);
}
if (file === undefined) fail('usage: firmware-image.mjs <elf> [--limit <bytes>] [--bin <file>] [--symbols]');
if (limit !== undefined && !Number.isInteger(limit)) fail('--limit needs a number of bytes');

const elf = readFileSync(file);
if (elf.length < 52 || elf.readUInt32BE(0) !== 0x7f454c46) fail(`${file} is not an ELF file`);
if (elf[4] !== 1 || elf[5] !== 1) fail(`${file} is not a 32-bit little-endian ELF file`);

// Program headers: what is loaded, and where.
const PT_LOAD = 1;
const phoff = elf.readUInt32LE(28);
const phentsize = elf.readUInt16LE(42);
const phnum = elf.readUInt16LE(44);
const loads = [];
for (let i = 0; i < phnum; i += 1) {
  const at = phoff + i * phentsize;
  const filesz = elf.readUInt32LE(at + 16);
  if (elf.readUInt32LE(at) === PT_LOAD && filesz > 0) {
    loads.push({ offset: elf.readUInt32LE(at + 4), address: elf.readUInt32LE(at + 12), size: filesz });
  }
}
if (loads.length === 0) fail(`${file} loads nothing`);
const start = Math.min(...loads.map((l) => l.address));
const end = Math.max(...loads.map((l) => l.address + l.size));
const image = Buffer.alloc(end - start, 0xff);
for (const l of loads) elf.copy(image, l.address - start, l.offset, l.offset + l.size);

const hex = (n) => `0x${n.toString(16)}`;
console.log(`image: ${image.length} bytes (${hex(start)} to ${hex(end)})`);
if (limit !== undefined) {
  const left = limit - image.length;
  console.log(
    left >= 0
      ? `limit: ${limit} bytes, ${left} left (${((100 * image.length) / limit).toFixed(1)} % used)`
      : `limit: ${limit} bytes, ${-left} too many`,
  );
}

if (symbols) {
  // Section headers: find the symbol table and its names.
  const SHT_SYMTAB = 2;
  const shoff = elf.readUInt32LE(32);
  const shentsize = elf.readUInt16LE(46);
  const shnum = elf.readUInt16LE(48);
  const section = (i) => {
    const at = shoff + i * shentsize;
    return {
      type: elf.readUInt32LE(at + 4),
      offset: elf.readUInt32LE(at + 16),
      size: elf.readUInt32LE(at + 20),
      link: elf.readUInt32LE(at + 24),
    };
  };
  const text = (table, at) => elf.toString('utf8', table.offset + at, elf.indexOf(0, table.offset + at));
  const found = [];
  for (let i = 0; i < shnum; i += 1) {
    const s = section(i);
    if (s.type !== SHT_SYMTAB) continue;
    const names = section(s.link);
    for (let at = s.offset; at < s.offset + s.size; at += 16) {
      const size = elf.readUInt32LE(at + 8);
      const kind = elf[at + 12] & 0x0f; // 1 is data, 2 is code
      const address = elf.readUInt32LE(at + 4);
      if (size > 0 && (kind === 1 || kind === 2) && address >= start && address < end) {
        found.push({ address, size, kind: kind === 2 ? 'code' : 'data', name: text(names, elf.readUInt32LE(at)) });
      }
    }
  }
  if (found.length === 0) console.log('symbols: none (the file is stripped)');
  found.sort((a, b) => b.size - a.size);
  for (const s of found) console.log(`${String(s.size).padStart(6)}  ${hex(s.address).padEnd(8)} ${s.kind}  ${s.name}`);
  const named = found.reduce((sum, s) => sum + s.size, 0);
  console.log(`${String(named).padStart(6)}  in ${found.length} symbols; the rest is start-up code, constants and padding`);
}

if (bin !== undefined) {
  writeFileSync(bin, image);
  console.log(`wrote ${bin}`);
}
if (limit !== undefined && image.length > limit) process.exit(1);

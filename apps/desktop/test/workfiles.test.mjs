// Which working files are cleared at a start: a ring capture's, and nothing else.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { clearRingLeftovers } from '../src/main/workfiles.ts';

test('the segments of ring captures are cleared with their first file, nothing else', () => {
  const dir = mkdtempSync(join(tmpdir(), 'logica-work-'));
  assert.deepEqual(clearRingLeftovers(join(dir, 'none')), []);
  mkdirSync(join(dir, 'kept'));
  for (const f of ['c1.lacap', 'c1.lacap.1', 'c1.lacap.2', 'c2.lacap', 'c3.lacap.7', 'c4.lacap.old', 'my.lacap', 'my.lacap.1']) {
    writeFileSync(join(dir, f), '');
  }
  assert.deepEqual(clearRingLeftovers(dir).sort(), ['c1.lacap', 'c1.lacap.1', 'c1.lacap.2', 'c3.lacap.7']);
  assert.deepEqual(readdirSync(dir).sort(), ['c2.lacap', 'c4.lacap.old', 'kept', 'my.lacap', 'my.lacap.1']);
});

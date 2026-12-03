import test from 'node:test';
import assert from 'node:assert/strict';
import { nextMarkerLabel } from '../src/renderer/src/markerlabel.ts';

test('the first marker is M1 and each further one counts on', () => {
  assert.equal(nextMarkerLabel([]), 'M1');
  assert.equal(nextMarkerLabel(['M1', 'M2']), 'M3');
});

test('a label that is taken is skipped, whoever set it', () => {
  // an agent named its marker M2; one of the person's was removed since
  assert.equal(nextMarkerLabel(['glitch', 'M2']), 'M3');
  assert.equal(nextMarkerLabel(['M2', 'M3', 'M4']), 'M5');
});

test('other names only count towards the number', () => {
  assert.equal(nextMarkerLabel(['start', 'stop']), 'M3');
});

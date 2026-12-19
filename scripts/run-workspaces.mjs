// Runs an npm script in every workspace that has it. With no package at all it says so and
// succeeds, where npm itself fails with "No workspaces found".
import { existsSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

const script = process.argv[2];
if (!script) {
  console.error('Usage: node scripts/run-workspaces.mjs <script>');
  process.exit(2);
}
const found = ['packages', 'apps'].flatMap((dir) =>
  existsSync(dir) ? readdirSync(dir).filter((name) => existsSync(join(dir, name, 'package.json'))) : [],
);
if (found.length === 0) {
  console.log(`No npm packages; nothing to ${script}.`);
  process.exit(0);
}
// A test run never looks for or opens a USB analyser that is plugged into the machine (the
// engine's `LOGICA_USB=0`); the analyser belongs to the person or the bench that uses it.
const env = script === 'test' ? { ...process.env, LOGICA_USB: '0' } : process.env;
const result = spawnSync('npm', ['run', script, '--workspaces', '--if-present'], { stdio: 'inherit', shell: process.platform === 'win32', env });
process.exit(result.status ?? 1);

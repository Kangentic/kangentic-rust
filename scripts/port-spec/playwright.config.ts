/**
 * How `scripts/port-spec.mjs` plays the tests of the app. It is not `playwright.config.ts` of the original, whose
 * global setup and teardown end every Electron program of a test they find on this computer.
 *
 * The script starts the servers and says in the environment what to play.
 */
import fs from 'node:fs';
import path from 'node:path';
import { defineConfig } from 'playwright/test';

const root = path.resolve(__dirname, '..', '..');

function fromScript(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is missing. Start this through scripts/port-spec.mjs.`);
  return value;
}

// Paths from the root. This file cannot load `files.mjs`: the reporter does, and one of the two would not find its exports.
// A file, because the names of all specs are too long for a variable on Windows.
const files = JSON.parse(fs.readFileSync(fromScript('PORT_SPEC_FILES'), 'utf8')) as string[];
const outputDir = fromScript('PORT_SPEC_OUTPUT');

export default defineConfig({
  testDir: path.join(root, 'tests', 'app'),
  testMatch: files.map((file) => `**/${file}`),
  outputDir: path.join(outputDir, 'artifacts'),
  tsconfig: path.join(__dirname, 'tsconfig.json'),
  retries: 0,
  // A forgotten `test.only` would leave out the rest of its file.
  forbidOnly: true,
  // At most three, so the user can work while a run goes on.
  workers: Math.min(3, Number(fromScript('PORT_SPEC_WORKERS'))),
  reporter: [[path.join(__dirname, 'reporter.mjs'), { results: path.join(outputDir, 'cases.jsonl') }]],
  // The times of the original's own projects.
  projects: [
    {
      name: 'ui',
      testDir: path.join(root, 'tests', 'app', 'screens'),
      timeout: 15_000,
      use: { browserName: process.env.PORT_SPEC_BROWSER === 'webkit' ? 'webkit' : 'chromium', headless: true },
    },
    {
      name: 'electron',
      testDir: path.join(root, 'tests', 'app', 'end-to-end'),
      workers: 1,
      timeout: 45_000,
    },
  ],
});

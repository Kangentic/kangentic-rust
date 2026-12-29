/** How `scripts/port-page-tests.mjs` plays the page tests of the parts. The script builds and serves the pages first. */
import os from 'node:os';
import path from 'node:path';
import { defineConfig } from 'playwright/test';

const root = path.resolve(__dirname, '..', '..');

function fromScript(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is missing. Start this through scripts/port-page-tests.mjs.`);
  return value;
}

const parts = JSON.parse(fromScript('PORT_PAGE_PARTS')) as string[];

export default defineConfig({
  testDir: path.join(root, 'crates', 'libraries'),
  testMatch: parts.map((part) => `**/libraries/${part}/tests/page/*.spec.ts`),
  outputDir: fromScript('PORT_PAGE_OUTPUT'),
  tsconfig: path.join(root, 'scripts', 'port-spec', 'tsconfig.json'),
  retries: 0,
  forbidOnly: true,
  // A file with long drags held up all others. A recording is played one by one, because each test writes into the file of its answers.
  fullyParallel: !process.env.PORT_PAGE_RECORDS,
  // A quarter of the processors, so the owner can work meanwhile. The page server of the library builds a page while it answers.
  workers: process.env.PORT_PAGE_RECORDS ? 1 : Math.min(6, Math.max(2, Math.floor(os.availableParallelism() / 4))),
  timeout: process.env.PORT_PAGE_RECORDS ? 60_000 : 20_000,
  reporter: [['line']],
  // A part asks the browser which system it is on, and takes its keys from that. The library answered as on Windows.
  use: { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36', browserName: 'chromium', headless: true, viewport: { width: 1000, height: 700 }, deviceScaleFactor: 1, locale: 'en-US', timezoneId: 'UTC', colorScheme: 'dark' },
});

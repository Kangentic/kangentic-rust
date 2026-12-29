/**
 * How the tests and the posters of the web demo are played (`npm run test:demo`, `npm run demo:posters`).
 *
 * It is not the `playwright.config.ts` at the top of the repo. That one starts Vite over `src/`, which the demo does
 * without, and its global setup ends every Electron program of a test it finds on this computer.
 * Each spec starts a server of its own over the finished build (`demo/static-server.mjs`). `npm run capture` stays with the
 * other one, because the video and the walkthrough open the page that its Vite serves.
 */
import path from 'node:path';
import { defineConfig } from '@playwright/test';

const repoRoot = path.resolve(__dirname, '..');

export default defineConfig({
  outputDir: path.join(repoRoot, 'test-results', 'demo'),
  retries: process.env.CI ? 1 : 0,
  forbidOnly: true,
  use: { browserName: 'chromium', headless: true, trace: 'on-first-retry', screenshot: 'only-on-failure' },
  reporter: [['list']],
  projects: [
    {
      name: 'captures',
      testDir: path.join(repoRoot, 'tests', 'captures'),
      testMatch: '**/*.capture.ts',
      timeout: 60_000,
      // One at a time: a held gesture is a row of pointer moves played frame by frame, and a page that waits for the
      // processor drops frames that the drag reads.
      workers: 1,
    },
    {
      name: 'demo',
      testDir: path.join(repoRoot, 'tests', 'demo'),
      testMatch: '**/*.spec.ts',
      timeout: 30_000,
      fullyParallel: true,
      // One at a time on a computer that somebody works on.
      workers: process.env.CI ? 3 : 1,
      // The size every terminal recording was made for (demo/README.md, geometry).
      use: { viewport: { width: 1600, height: 1000 } },
    },
  ],
});

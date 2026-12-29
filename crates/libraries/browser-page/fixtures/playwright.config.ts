/** Runs `record.spec.ts` in parts and puts them together. See its head. */
import path from 'node:path';
import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: __dirname,
  testMatch: 'record.spec.ts',
  outputDir: path.join(__dirname, '../../../../target/browser-page-answers'),
  globalTeardown: path.join(__dirname, 'join.ts'),
  fullyParallel: true,
  workers: 4,
  timeout: 90_000,
  reporter: 'line',
});

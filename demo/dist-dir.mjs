/**
 * Which build of the demo a script or a test opens: `dist/demo`, or the folder that KANGENTIC_DEMO_DIST names,
 * such as the original's (`npm run build:demo -- --original` writes `dist/demo-original`).
 *
 * No `import.meta` here: the tests load it, and Playwright compiles what a test loads to CommonJS.
 */
import path from 'node:path';

/**
 * @param {string} repoRoot
 * @returns {string}
 */
export function demoDistDir(repoRoot) {
  return path.resolve(repoRoot, process.env.KANGENTIC_DEMO_DIST || path.join('dist', 'demo'));
}

// Builds a page into the folder it is told.
//
//   node scripts/port-ci/page.mjs tests dist/port-ci/page             the one of the screen tests, with the tools for developers
//   node scripts/port-ci/page.mjs app dist/port-ci/app-page/screens   the one the program shows
//
// A program of its own, because port-spec.mjs waits for the build without letting anything else run, the meter of the job included.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pageFor } from '../port-spec.mjs';
import { buildAppPage } from '../port-spec/build-page.mjs';

const [which, target] = process.argv.slice(2);
if (!['tests', 'app'].includes(which) || !target) throw new Error('Say tests or app, and the folder for the page');
if (which === 'app') {
  const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  buildAppPage(process.cwd(), JSON.parse(metadata).target_directory, path.resolve(target));
} else {
  const built = pageFor(false, true);
  fs.rmSync(path.resolve(target), { recursive: true, force: true });
  fs.cpSync(built, path.resolve(target), { recursive: true });
}

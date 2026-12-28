// Builds the page of the screen tests, with the tools for developers, and copies it to the folder it is told.
//
//   node scripts/port-ci/page.mjs dist/port-ci/page
//
// A program of its own, because port-spec.mjs waits for the build without letting anything else run, the meter of the job included.
import fs from 'node:fs';
import path from 'node:path';
import { pageFor } from '../port-spec.mjs';

const target = process.argv[2];
if (!target) throw new Error('Name the folder for the page');
const built = pageFor(false, true);
fs.rmSync(path.resolve(target), { recursive: true, force: true });
fs.cpSync(built, path.resolve(target), { recursive: true });

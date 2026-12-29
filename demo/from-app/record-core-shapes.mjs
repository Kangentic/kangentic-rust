/**
 * Writes `core-shapes.json`: what the app's page needs in each answer and push, and a recorded row can lack
 * (`scripts/port-spec/shapes.mjs` reads it from the types in `src/`). The demo's build takes the file, because it has to
 * work without `src/`. `tests/unit/port-demo-core.test.ts` holds it equal.
 *
 * Usage: node demo/from-app/record-core-shapes.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildShapes } from '../../scripts/port-spec/shapes.mjs';
import { readTable } from '../../scripts/port-spec/table.mjs';

const folder = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(folder, '..', '..');
// `stores` is for what a spec writes into a store, and `takes` for what it gives the original's own bridge.
const { types, answers, pushes, missing } = buildShapes(repoRoot, readTable(repoRoot));
const file = path.join(folder, 'core-shapes.json');
fs.writeFileSync(file, `${JSON.stringify({ types, answers, pushes, missing })}\n`);
console.log(`${file}: ${Math.round(fs.statSync(file).size / 1024)} KB`);

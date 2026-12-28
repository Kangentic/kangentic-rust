/**
 * The programs the end to end specs start: the original's build in `.vite/build`, and the port's window with its
 * screens inside. In the folder `--vm` wrote, both are there already. In the test container the original is built, and
 * `scripts/port-box/inside.mjs` built the port before, because its page comes from outside.
 */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { FROM_A_COPY } from '../port-run-copy.mjs';
import { isTestBox } from './box.mjs';
import { VM_MARK } from './end-to-end.mjs';
import { helpersOf } from './files.mjs';

const NAME = process.platform === 'win32' ? 'kangentic-app.exe' : 'kangentic-app';
/** The rig's own scripts a program is played with. */
const PLAYED_WITH = ['playwright-shim.ts', 'electron-launcher.ts', 'page-bridge.mjs', 'page-fill.mjs', 'shapes.mjs', 'table.mjs', 'box.mjs', 'box-page.mjs'];

function run(program, args, root, environment = {}) {
  const { status, error } = spawnSync(program, args, {
    cwd: root, env: { ...process.env, ...environment }, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true,
  });
  if (error) throw new Error(`${program} did not start: ${error.message}`);
  if (status !== 0) throw new Error(`${program} ${args.join(' ')} ended with ${status}`);
}

/** `scripts/dev.js` writes its own build to the same place, and that one opens a server a spec then looks for. */
function isDevelopmentBuild(entry) {
  return fs.readFileSync(entry, 'utf8').includes('preview.lock');
}

/**
 * The original's main process. `tests/app/end-to-end/helpers.ts` wants it there for the port as well, so both need it. One with
 * the tools for developers is built each time, because `scripts/dev.js` leaves another that has them too.
 */
export function buildOriginalProgram(root, { withTools = false } = {}) {
  const entry = path.join(root, '.vite', 'build', 'index.js');
  if (withTools) {
    run(process.execPath, [path.join('scripts', 'build.js')], root, { KANGENTIC_BUILD_DEV: '1' });
    return entry;
  }
  if (!fs.existsSync(entry) || isDevelopmentBuild(entry)) run(process.execPath, [path.join('scripts', 'build.js')], root);
  return entry;
}

/** The port's program. Its screens are built each time, and the rest only when it changed. */
export function buildPortProgram(root, targetFolder, { withTools = false } = {}) {
  if (fs.existsSync(path.join(root, VM_MARK))) return path.join(root, 'port-program', NAME);
  const program = () => path.join(targetFolder(), 'debug', NAME);
  if (isTestBox()) return program();
  const features = withTools ? ['--features', 'devtools'] : [];
  run('cargo', ['run', ...FROM_A_COPY, '-p', 'kangentic-app', ...features, '--', 'screens'], root);
  run('cargo', ['build', '-p', 'kangentic-app', ...features], root);
  return program();
}

function keyOf(root, program) {
  const hash = createHash('sha256').update(fs.readFileSync(program));
  for (const name of PLAYED_WITH) hash.update(fs.readFileSync(path.join(root, 'scripts', 'port-spec', name)));
  for (const file of helpersOf(root, 'e2e')) hash.update(fs.readFileSync(file));
  return hash.digest('hex').slice(0, 16);
}

/** Builds a program when it has to, and says in the environment what `electron-launcher.ts` starts. */
export async function programFor(root, { isOriginal, targetFolder, withTools = false }) {
  const entry = buildOriginalProgram(root, { withTools });
  const tools = withTools ? { PORT_SPEC_TOOLS: '1' } : {};
  if (isOriginal) {
    const electron = createRequire(path.join(root, 'package.json'))('electron');
    return { key: keyOf(root, entry), environment: { ...tools, PORT_SPEC_PROGRAM: 'original', PORT_SPEC_EXECUTABLE: electron } };
  }
  const executable = buildPortProgram(root, targetFolder, { withTools });
  return { key: keyOf(root, executable), environment: { ...tools, PORT_SPEC_PROGRAM: 'port', PORT_SPEC_EXECUTABLE: executable } };
}

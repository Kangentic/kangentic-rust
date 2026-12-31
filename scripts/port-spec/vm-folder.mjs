/**
 * Writes the folder a clean Windows needs to play the end to end files in TypeScript: both programs, Node, Git, the tests with
 * their mock agents, and real copies of the modules. `start.cmd` in it plays them and writes one results file. The files in Rust start
 * their program in the test container only, so there each of their cases says that it was not played.
 *
 *   start.cmd             the port
 *   start.cmd --original  the original
 *
 * The folder holds the mark that `end-to-end.mjs` looks for. On a computer that does not say it is virtual, the mark
 * alone changes nothing, and the files that start agents are refused there too.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { liveDataFolders, refuseLiveFolder } from '../port-bench/programs.mjs';
import { VM_MARK } from './end-to-end.mjs';
import { buildOriginalProgram, buildPortProgram } from './programs.mjs';
import { RUST_FOLDERS } from './rust-screens.mjs';

/** What the specs, the rig and the original's program read. `crates` has only what they read there. */
export const COPIED = [
  'package.json',
  'tsconfig.json',
  'src',
  'packages/protocol',
  'tests/app',
  'tests/captures/helpers',
  'tests/fixtures',
  'scripts/port-spec.mjs',
  'scripts/port-spec',
  'scripts/port-actions',
  'scripts/port-bench',
  'scripts/port-chromium/ready.mjs',
  'scripts/lib/build-environment.mjs',
  'scripts/port-libraries.mjs',
  'scripts/port-run-copy.mjs',
  'crates/shared/window-api/fixtures',
  // The list of all files is read from here too.
  ...Object.values(RUST_FOLDERS),
  '.vite/build',
];

/** What runs the specs, beside the original's own `dependencies`. */
const MODULES = ['electron', '@playwright/test', 'playwright', 'ws', '@modelcontextprotocol/sdk'];

/** The C++ runtime. A clean Windows has none, and the native modules ask for it. */
const RUNTIME = ['vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll'];

const START = `@echo off
setlocal
set "PATH=%~dp0node;%~dp0git\\cmd;%SystemRoot%\\System32;%SystemRoot%;%SystemRoot%\\System32\\WindowsPowerShell\\v1.0"
set "PLAYED=port"
for %%A in (%*) do if "%%~A"=="--original" set "PLAYED=original"
cd /d "%~dp0app"
if exist "dist\\port-spec\\%PLAYED%\\cases.txt" del "dist\\port-spec\\%PLAYED%\\cases.txt"
node scripts\\port-spec.mjs e2e %*
if not exist "dist\\port-spec\\%PLAYED%\\cases.txt" (
  echo The run ended before it had results.
  exit /b 2
)
copy /y "dist\\port-spec\\%PLAYED%\\cases.txt" "%~dp0results-%PLAYED%.txt" >nul
echo The results are in %~dp0results-%PLAYED%.txt
`;

/** The folders of some packages and of all they need, as they stand below `node_modules`. */
function packageFolders(root, names) {
  const found = new Set();
  const add = (name, from) => {
    for (let folder = from; ; folder = path.dirname(folder)) {
      const candidate = path.join(folder, 'node_modules', name);
      const manifest = path.join(candidate, 'package.json');
      if (fs.existsSync(manifest)) {
        const relative = path.relative(root, candidate);
        if (found.has(relative)) return;
        found.add(relative);
        const { dependencies, optionalDependencies, peerDependencies } = JSON.parse(fs.readFileSync(manifest, 'utf8'));
        for (const needed of Object.keys({ ...dependencies, ...optionalDependencies, ...peerDependencies })) add(needed, candidate);
        return;
      }
      // One for another system, or one that nobody installed because it is optional.
      if (path.dirname(folder) === folder) return;
    }
  };
  for (const name of names) add(name, root);
  return [...found];
}

function refuseTarget(root, target) {
  refuseLiveFolder(target, liveDataFolders());
  const relative = path.relative(root, target);
  if (!relative.startsWith('..') && !path.isAbsolute(relative)) throw new Error(`${target} is inside this checkout`);
  if (fs.existsSync(target) && fs.readdirSync(target).length > 0) throw new Error(`${target} is not empty`);
}

function copy(from, to, options = {}) {
  fs.mkdirSync(path.dirname(to), { recursive: true });
  fs.cpSync(from, to, { recursive: true, dereference: true, ...options });
}

export async function writeVmFolder(root, target, { targetFolder }) {
  if (process.platform !== 'win32') throw new Error('The folder is for a Windows computer, and is written on one');
  refuseTarget(root, target);
  buildOriginalProgram(root);
  const portProgram = buildPortProgram(root, targetFolder);

  const app = path.join(target, 'app');
  console.log('Copying the tests and both programs...');
  for (const name of COPIED) copy(path.join(root, name), path.join(app, name));
  copy(portProgram, path.join(app, 'port-program', path.basename(portProgram)));

  console.log('Copying the modules...');
  const { dependencies } = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
  for (const folder of packageFolders(root, [...Object.keys(dependencies), ...MODULES])) {
    const from = path.join(root, folder);
    // A package's own `node_modules` holds only what the list names by itself.
    copy(from, path.join(app, folder), { filter: (file) => path.relative(from, file) !== 'node_modules' });
  }

  console.log('Copying Node and Git...');
  copy(process.execPath, path.join(target, 'node', 'node.exe'));
  const git = execFileSync('where.exe', ['git'], { encoding: 'utf8' }).split(/\r?\n/)
    .find((file) => path.basename(path.dirname(file)).toLowerCase() === 'cmd');
  if (!git) throw new Error('Git for Windows is not installed here, so there is none to copy');
  copy(path.dirname(path.dirname(git)), path.join(target, 'git'));
  const places = [path.join(target, 'node'), path.join(app, 'port-program'), path.join(app, 'node_modules', 'electron', 'dist')];
  for (const file of RUNTIME) {
    for (const place of places) copy(path.join(process.env.SystemRoot, 'System32', file), path.join(place, file));
  }

  fs.writeFileSync(path.join(app, VM_MARK), `${JSON.stringify({ writtenAt: new Date().toISOString() })}\n`);
  fs.writeFileSync(path.join(target, 'start.cmd'), START.replaceAll('\n', '\r\n'));
  checkFolder(target, app);
  console.log(`${target} is whole. Copy it to the virtual machine and run start.cmd there.`);
}

/** Lets the folder's own Node read every file, with nothing of this computer in its path. It starts no program. */
function checkFolder(target, app) {
  const { status, stdout, stderr } = spawnSync(path.join(target, 'node', 'node.exe'), [
    path.join('scripts', 'port-spec.mjs'), 'e2e', '--report',
  ], {
    cwd: app,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
    windowsHide: true,
    env: {
      SystemRoot: process.env.SystemRoot,
      TEMP: process.env.TEMP,
      APPDATA: process.env.APPDATA,
      USERPROFILE: process.env.USERPROFILE,
      Path: [path.join(target, 'node'), path.join(target, 'git', 'cmd'), path.join(process.env.SystemRoot, 'System32')].join(';'),
    },
  });
  if (status !== 0 || !/ needs the VM/.test(stdout)) {
    throw new Error(`The folder is not whole:\n${stdout.slice(-2000)}\n${stderr.slice(-4000)}`);
  }
  // Its report says "needs the VM" for every case, and must not be taken for one of the virtual machine.
  fs.rmSync(path.join(app, 'dist'), { recursive: true, force: true });
}

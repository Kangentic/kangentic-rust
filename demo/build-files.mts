/** What `demo/build.mts` does with the disk: it finds the optimizer, keeps what that made, and writes the finished folder. */
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import type { PlannedAsset } from './assets.mts';

/** Where `dx` keeps the tools it fetches, by its own rule: `tools_of_dx` in `crates/app/src/tooling/live.rs` has the same one. */
export function dxToolsFolder(environment: NodeJS.ProcessEnv, platform: NodeJS.Platform, home: string): string {
  if (environment.DX_HOME) return path.join(environment.DX_HOME, 'tools');
  const base = platform === 'win32' || platform === 'darwin' ? home : environment.XDG_DATA_HOME || path.join(home, '.local', 'share');
  return path.join(base, '.dx', 'tools');
}

/** The newest optimizer in that folder. `cargo run -p kangentic-app -- screens --small` makes `dx` fetch one. */
export function findOptimizer(tools = dxToolsFolder(process.env, process.platform, os.homedir())): string {
  const versions = existsSync(tools) ? readdirSync(tools).filter((name) => name.startsWith('binaryen-')) : [];
  versions.sort((first, second) => first.localeCompare(second, 'en', { numeric: true }));
  const program = process.platform === 'win32' ? 'wasm-opt.exe' : 'wasm-opt';
  const found = versions.map((version) => path.join(tools, version, 'bin', program)).findLast((file) => existsSync(file));
  if (!found) throw new Error(`[demo] wasm-opt is missing in ${tools}. Run "cargo run -p kangentic-app -- screens --small" once, which fetches it, or build with --quick.`);
  return found;
}

/** The name under which an optimized program is kept: by the program, the optimizer and its options. */
export function optimizedName(program: Uint8Array, optimizer: string, options: string[]): string {
  return createHash('sha256').update(JSON.stringify([optimizer, options])).update(program).digest('hex').slice(0, 16);
}

/** Only a folder that holds an earlier build, or nothing, may be emptied. */
export function refuseOtherFolder(folder: string): void {
  if (existsSync(folder) && readdirSync(folder).length > 0 && !existsSync(path.join(folder, 'scenes.json'))) {
    throw new Error(`[demo] ${folder} holds something other than a web demo, so it is left alone`);
  }
}

/** Puts the build in the place of the last one. `scenes.json` goes first, so that a build that was cut off can be replaced. */
export function writeBuild(folder: string, files: PlannedAsset[]): void {
  refuseOtherFolder(folder);
  rmSync(folder, { recursive: true, force: true });
  const isList = (file: PlannedAsset): boolean => file.fileName === 'scenes.json';
  for (const file of [...files.filter(isList), ...files.filter((file) => !isList(file))]) {
    const place = path.join(folder, file.fileName);
    mkdirSync(path.dirname(place), { recursive: true });
    writeFileSync(place, file.source);
  }
}

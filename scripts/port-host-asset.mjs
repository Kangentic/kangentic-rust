#!/usr/bin/env node
/**
 * Packs the port's program for an SSH host the way `scripts/build-host.mjs` packs 0.74.0's: one archive and the
 * `manifest.json` that the app reads.
 *
 *   node scripts/port-host-asset.mjs <kangentic-host> <folder> [x64|arm64]
 *
 * The program stands where 0.74.0 has Node, and a text stands where it has its script. The app installs, starts and
 * replaces a program on a host by these two paths, and a host can still hold one that 0.74.0 put there.
 *
 * The app looks for the folder `host` beside its own program first.
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { packDirectoryToFile } from './lib/deterministic-tar.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const IN_PLACE_OF_THE_SCRIPT = 'This file is not read. The program is ../node/bin/node, and the path of this file tells its version.\n';

/** Writes the archive and its manifest to `folder`, and gives the archive's entry. */
export function packHostProgram({ program, folder, arch = 'x64' }) {
  const { version } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'port-host-asset-'));
  try {
    fs.mkdirSync(path.join(work, 'node', 'bin'), { recursive: true });
    fs.mkdirSync(path.join(work, 'app'));
    fs.copyFileSync(program, path.join(work, 'node', 'bin', 'node'));
    fs.writeFileSync(path.join(work, 'app', 'host.js'), IN_PLACE_OF_THE_SCRIPT);
    fs.mkdirSync(folder, { recursive: true });
    const file = `kangentic-host-${version}-linux-${arch}.tar.gz`;
    const bytes = packDirectoryToFile(work, path.join(folder, file));
    const asset = { arch, file, sha256: createHash('sha256').update(bytes).digest('hex'), size: bytes.length };
    fs.writeFileSync(path.join(folder, 'manifest.json'), `${JSON.stringify({ version, assets: [asset] }, null, 2)}\n`);
    return asset;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [program, folder, arch] = process.argv.slice(2);
  if (!program || !folder || !['x64', 'arm64', undefined].includes(arch)) {
    console.error('usage: node scripts/port-host-asset.mjs <kangentic-host> <folder> [x64|arm64]');
    process.exit(2);
  }
  const { file, size } = packHostProgram({ program, folder, arch });
  console.log(`${file}: ${(size / 1e6).toFixed(1)} MB`);
}

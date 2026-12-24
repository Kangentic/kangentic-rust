// A project's folder in the recorder's memory, which moves no folder by itself. `crates/artifact-store` proves the
// real one. It takes as many random numbers as the original does, because the ids of artifacts come from them too.
import fs from 'node:fs/promises';
import path from 'node:path';
import { randomBytes } from 'node:crypto';

const ARTIFACTS_FOLDER = 'artifacts';
const memory = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer>; folders: Set<string> } }).portRecordFiles;
const key = (file: string) => file.replaceAll('\\', '/').replace(/\/+$/, '');

export const stagingName = (base: string, nowMs = Date.now()) => `.${base}.staging-${nowMs.toString(16)}-${randomBytes(5).toString('hex')}`;
export const ABANDONED_STAGING_MS = 24 * 60 * 60 * 1000;
export function isAbandonedStaging(name: string, nowMs = Date.now()): boolean {
  const match = /^\..*\.staging-([0-9a-f]+)-[0-9a-f]+$/.exec(name);
  return match !== null && nowMs - parseInt(match[1], 16) > ABANDONED_STAGING_MS;
}
export async function mapInBatches<Item, Result>(items: readonly Item[], _limit: number, work: (item: Item) => Promise<Result>): Promise<Result[]> {
  const results: Result[] = [];
  for (const item of items) results.push(await work(item));
  return results;
}
export function isInsideRoot(root: string, candidate: string, pathApi: typeof path.posix = path): boolean {
  const relative = pathApi.relative(root, candidate);
  return relative !== '' && !pathApi.isAbsolute(relative) && relative !== '..' && !relative.startsWith(`..${pathApi.sep}`);
}

export function localArtifactFs(projectPath: string, folder: string = ARTIFACTS_FOLDER) {
  const root = path.join(projectPath, '.kangentic', folder);
  const guard = (target: string) => {
    if (!isInsideRoot(root, target)) throw new Error(`Refused a path outside the ${folder} folder: ${path.basename(target)}`);
  };
  const stored = (filePath: string) => { guard(filePath); return memory().files.get(key(filePath)); };
  const writeThroughStaging = async (filePath: string, bytes: Buffer) => {
    guard(filePath);
    await fs.mkdir(path.dirname(filePath), { recursive: true });
    randomBytes(4);
    globalThis.recordedCalls.mayWrite(key(filePath));
    await fs.writeFile(filePath, bytes);
  };
  const moved = (entry: string, from: string, to: string) => (entry === from || entry.startsWith(`${from}/`) ? `${to}${entry.slice(from.length)}` : entry);
  return {
    location: 'local' as const,
    root,
    join: (...parts: string[]) => path.join(...parts),
    async readFile(filePath: string, maxBytes: number) {
      const bytes = stored(filePath);
      if (bytes && bytes.length > maxBytes) throw new Error(`${path.basename(filePath)} is ${bytes.length} bytes, over the ${maxBytes}-byte limit.`);
      return bytes ? Buffer.from(bytes) : null;
    },
    async openRead(filePath: string) {
      const bytes = stored(filePath);
      return bytes ? { size: bytes.length, modifiedMs: Date.UTC(2026, 0, 1), read: async (start: number, length: number) => bytes.subarray(start, start + length), close: async () => {} } : null;
    },
    writeFile: writeThroughStaging,
    async copyIn(filePath: string, source: { place: string; path: string }) {
      const bytes = await fs.readFile(source.path);
      await writeThroughStaging(filePath, bytes);
      return bytes.length;
    },
    async listDir(folderPath: string) {
      guard(folderPath);
      const entries = await fs.readdir(folderPath, { withFileTypes: true }).catch(() => null);
      return entries && entries.map((entry) => ({ name: entry.name, isDirectory: entry.isDirectory() }));
    },
    async treeBytes(folderPath: string) {
      guard(folderPath);
      return [...memory().files].reduce((total, [file, bytes]) => total + (file.startsWith(`${key(folderPath)}/`) ? bytes.length : 0), 0);
    },
    async renameFolder(fromPath: string, toPath: string) {
      guard(fromPath);
      guard(toPath);
      await fs.mkdir(path.dirname(toPath), { recursive: true });
      const disk = memory();
      const [files, folders] = [[...disk.files], [...disk.folders]];
      disk.files.clear();
      disk.folders.clear();
      for (const [file, bytes] of files) disk.files.set(moved(file, key(fromPath), key(toPath)), bytes);
      for (const entry of folders) disk.folders.add(moved(entry, key(fromPath), key(toPath)));
    },
    async removeTree(folderPath: string) {
      guard(folderPath);
      await fs.rm(folderPath, { recursive: true, force: true });
    },
  };
}

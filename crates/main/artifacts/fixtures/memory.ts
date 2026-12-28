/** The folder in memory the recordings share. `MemoryFs` in tests/recordings/support.rs has the same rules. */
import path from 'node:path';
import type { ArtifactCopySource, ArtifactFs } from '../../../../src/main/artifacts/local/artifact-fs';

export const ROOT = '/p/.kangentic/artifacts';

/** A folder in memory. `failAt` names calls that fail, such as `renameFolder:/v2`, or `renameFolder:/v2:once`. */
export class MemoryFs implements ArtifactFs {
  readonly location = 'local' as const;
  readonly root = ROOT;
  readonly files = new Map<string, Buffer>();
  readonly folders = new Set<string>();
  readonly failAt = new Set<string>();

  join(...parts: string[]): string {
    return path.posix.join(...parts);
  }

  private check(call: string, target: string): void {
    for (const failure of this.failAt) {
      const [name, end, once] = failure.split(':');
      if (name !== call || !target.endsWith(end)) continue;
      if (once) this.failAt.delete(failure);
      throw new Error(`no ${call}`);
    }
  }

  private beneath(folder: string): string[] {
    return [...this.files.keys()].filter((file) => file.startsWith(`${folder}/`));
  }

  async readFile(filePath: string, maxBytes: number): Promise<Buffer | null> {
    const bytes = this.files.get(filePath);
    if (!bytes) return null;
    if (bytes.length > maxBytes) throw new Error('too large');
    return bytes;
  }

  async openRead(filePath: string) {
    const bytes = this.files.get(filePath);
    if (!bytes) return null;
    return {
      size: bytes.length,
      modifiedMs: 1,
      read: async (start: number, length: number) => bytes.subarray(start, start + length),
      close: async () => undefined,
    };
  }

  async writeFile(filePath: string, bytes: Buffer): Promise<void> {
    this.check('writeFile', filePath);
    this.files.set(filePath, bytes);
  }

  async copyIn(filePath: string, source: ArtifactCopySource): Promise<number> {
    this.check('copyIn', filePath);
    this.files.set(filePath, Buffer.from(`copy of ${source.path}`));
    return source.size;
  }

  async listDir(folderPath: string) {
    const names = new Map<string, boolean>();
    for (const file of this.beneath(folderPath)) {
      const [name, ...rest] = file.slice(folderPath.length + 1).split('/');
      names.set(name, rest.length > 0);
    }
    if (names.size === 0) return null;
    return [...names].sort(([left], [right]) => (left < right ? -1 : 1)).map(([name, isDirectory]) => ({ name, isDirectory }));
  }

  async treeBytes(folderPath: string): Promise<number> {
    return this.beneath(folderPath).reduce((total, file) => total + (this.files.get(file)?.length ?? 0), 0);
  }

  async renameFolder(fromPath: string, toPath: string): Promise<void> {
    this.check('renameFolder', toPath);
    for (const file of this.beneath(fromPath)) {
      const bytes = this.files.get(file);
      this.files.delete(file);
      if (bytes) this.files.set(`${toPath}${file.slice(fromPath.length)}`, bytes);
    }
  }

  async removeTree(folderPath: string): Promise<void> {
    this.check('removeTree', folderPath);
    for (const file of this.beneath(folderPath)) this.files.delete(file);
  }

  tree(): Record<string, string> {
    return Object.fromEntries([...this.files].sort(([left], [right]) => (left < right ? -1 : 1)).map(([file, bytes]) => [file, bytes.toString('utf8')]));
  }
}

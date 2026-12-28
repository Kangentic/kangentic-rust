// A default branch by hand. The real one starts git.
interface Head { ref: string; sha: string }
interface Branch { head: Head | null; log: string; files: { path: string; blob: string; size: number; text: string }[] }

const NONE: Branch = { head: null, log: '', files: [] };
let branch = NONE;
let ask: (question: unknown[]) => void = () => undefined;

export function useBranch(next: Branch | null, asked: (question: unknown[]) => void): void {
  branch = next ?? NONE;
  ask = asked;
}

export function readIndexedHead(meta: { getMeta(key: string): string | undefined }, key: string) {
  return JSON.parse(meta.getMeta(key) ?? 'null') as (Head & { version: number }) | null;
}

export function writeIndexedHead(meta: { setMeta(key: string, value: string): void }, key: string, { ref, sha }: Head, version: number): void {
  meta.setMeta(key, JSON.stringify({ ref, sha, version }));
}

export async function readBranchHead(path: string, base: string) { ask(['head', path, base]); return branch.head; }

export async function runGit(path: string, [command]: string[]) { ask([command, path]); return branch.log; }

export async function listTree(path: string, commit: string) { ask(['tree', path, commit]); return branch.files.map(({ path: file, blob, size }) => ({ path: file, blob, size })); }

export async function readBlobs(path: string, blobs: string[]) {
  ask(['blobs', path, blobs.length]);
  return new Map(branch.files.filter(({ blob }) => blobs.includes(blob)).map(({ blob, text }) => [blob, Buffer.from(text)]));
}

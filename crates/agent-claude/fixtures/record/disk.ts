import os from 'node:os';

/** The home folder of every recording. The recorder refuses one that holds this computer's own. */
export const HOME = '/home/dev';

interface RecordedFiles { files: Map<string, Buffer>; folders: Set<string> }
const recorded = () => (globalThis as unknown as { portRecordFiles: RecordedFiles }).portRecordFiles;

const START = Date.UTC(2026, 0, 1);
/** When each file changed, in seconds after the start of 2026. The recorder itself gives every file that start. */
const changedAt = new Map<string, number>();
let lastAsked = '';

/** The files and the times of change. The recorder keeps only the text of a file. */
export const timesOfChange = (): Record<string, number> => Object.fromEntries([...recorded().files.keys()].sort().map((file) => [file, changedAt.get(file) ?? 0]));

const missing = (file: string) => Object.assign(new Error(`ENOENT: no such file or directory, open '${file}'`), { code: 'ENOENT' });
/** One answer for `openSync` and for `await open`: a handle that is its own descriptor. */
const openInMemory = (file: string) => {
  const bytes = recorded().files.get(file.replaceAll('\\', '/'));
  if (!bytes) throw missing(file);
  const copy = (buffer: Buffer, offset: number, length: number, position: number) => bytes.copy(buffer, offset, position, position + length);
  return { copy, stat: async () => ({ size: bytes.length }), read: async (...where: Parameters<typeof copy>) => ({ bytesRead: copy(...where) }), close: async () => undefined };
};
const copyFolder = (from: string, to: string) => {
  for (const [file, bytes] of [...recorded().files]) {
    const target = file.startsWith(`${from}/`) ? to + file.slice(from.length) : null;
    if (target && !recorded().files.has(target)) recorded().files.set(target, bytes);
  }
};
/** What the recorder's files in memory lack. Its calls are plain objects, so they find these on the prototype. */
const lacking = {
  open: openInMemory,
  read: (handle: ReturnType<typeof openInMemory>, ...where: Parameters<ReturnType<typeof openInMemory>['copy']>) => handle.copy(...where),
  close: () => undefined,
  cp: async (from: string, to: string) => copyFolder(from.replaceAll('\\', '/'), to.replaceAll('\\', '/')),
  utimes: async (file: string, _accessed: Date, modified: Date) => { changedAt.set(file.replaceAll('\\', '/'), (modified.getTime() - START) / 1000); },
};

export const put = (file: string, text: string, seconds = 0): void => {
  recorded().files.set(file, Buffer.from(text));
  changedAt.set(file, seconds);
};
export const append = (file: string, text: string, seconds = 0): void => put(file, `${recorded().files.get(file)?.toString() ?? ''}${text}`, seconds);
export const remove = (file: string): void => { recorded().files.delete(file); };

export type Step = ['put' | 'append', string, string, number] | ['remove', string];
/** One change of the disk. The Rust side has the same three. */
export const apply = (step: Step): void => {
  if (step[0] === 'remove') remove(step[1]);
  else (step[0] === 'put' ? put : append)(step[1], step[2], step[3]);
};

/** Runs the original over the recorder's files in memory, with what those lack: `open`, an inode, and a time of
 *  change for each file. `os` answers for the made-up computer. */
export const onDisk = <Values extends unknown[], Result>(call: (...values: Values) => Result | Promise<Result>) => async (...values: Values): Promise<Result> => {
  const utc = Date.UTC;
  const { homedir, tmpdir } = os;
  changedAt.clear();
  const { files } = recorded();
  files.has = (file) => { lastAsked = file; return Map.prototype.has.call(files, file); };
  for (const [name, value] of Object.entries(lacking)) Object.defineProperty(Object.prototype, name, { configurable: true, writable: true, value });
  Object.defineProperty(Object.prototype, 'ino', { configurable: true, get: () => 1 });
  Date.UTC = () => START + (changedAt.get(lastAsked) ?? 0) * 1000;
  os.homedir = () => (process.platform === 'win32' ? 'C:\\Users\\dev' : HOME);
  os.tmpdir = () => (process.platform === 'win32' ? 'C:\\Temp' : '/tmp');
  try {
    return await call(...values);
  } finally {
    Date.UTC = utc;
    Object.assign(os, { homedir, tmpdir });
    for (const name of Object.keys(lacking)) Reflect.deleteProperty(Object.prototype, name);
    Reflect.deleteProperty(Object.prototype, 'ino');
  }
};

/** The value with these keys last, in this order. The shared types of the port fix one order for each type, and the
 *  originals build some of them in another. */
export const withLast = (value: object, ...keys: string[]): Record<string, unknown> => {
  const members = Object.entries(value).filter(([, member]) => member !== undefined);
  return Object.fromEntries([...members.filter(([key]) => !keys.includes(key)), ...keys.flatMap((key) => members.filter(([name]) => name === key))]);
};
/** A conversation's entries in the order of the shared type. */
export const inTypeOrder = <Entry extends object>(entries: Entry[]): unknown[] => entries.map((entry) => withLast(entry, 'subtype', 'text', 'blocks', 'origin', 'interrupt', 'earlierHistory'));

export const each = <Value>(values: readonly Value[]): [Value][] => values.map((value) => [value]);

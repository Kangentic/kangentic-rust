// Runs the original file tail, hook watcher and JSON patcher over one scripted disk and clock.
// `tests/helper_files.rs` runs the port through the same steps on the same disk (`tests/support/`).
import { promises as fs } from 'node:fs';
import { mock } from 'node:test';
import { crc32 } from 'node:zlib';
import { FileTail, type FileTailOptions } from '../../../../../src/main/remote/helper/file-tail';
import { HookWatcher } from '../../../../../src/main/remote/helper/hook-watcher';
import { patchJsonFile, type JsonPatchRequest } from '../../../../../src/main/remote/helper/json-patch';
import type { HostFileSearch } from '../../../../../src/main/remote/protocol/messages';

const START_MS = 1_000_000;

interface DiskEntry {
  kind: 'file' | 'folder' | 'link';
  bytes: Buffer;
  identity: number;
  modifiedMs: number;
  mode: number;
  leadsTo?: string;
}

/** What happens on the disk by someone else's hand. A path's folders are made on the way. */
export type DiskStep =
  | { do: 'write'; path: string; text: string; mode?: number }
  | { do: 'fill'; path: string; bytes: number }
  | { do: 'append'; path: string; text: string }
  | { do: 'replace'; path: string; text: string }
  | { do: 'folder'; path: string; ageMs?: number }
  | { do: 'link'; path: string; to: string }
  | { do: 'remove'; path: string }
  /** From now on this call fails for this path. */
  | { do: 'fail'; call: string; path: string; code: string };

export type Step =
  | DiskStep
  | { do: 'advance'; ms: number }
  /** Take these steps when this call is next made for this path, before it answers. */
  | { do: 'during'; call: string; path: string; steps: Step[] }
  | { do: 'watch'; session: string; files: Array<{ key: string; path: string }>; searches?: HostFileSearch[] }
  | { do: 'unwatch'; session: string }
  | { do: 'sizes'; session: string }
  | { do: 'detach' }
  | { do: 'resume'; lost: { from: number; to: number } | null }
  /** How many more events the link has room for. */
  | { do: 'room'; events: number | null }
  | { do: 'dispose' }
  | { do: 'watchHooks'; session: string; directory: string; statusFile?: string }
  | { do: 'unwatchHooks'; session: string }
  | { do: 'hold'; held: boolean }
  | { do: 'resend' }
  | { do: 'patch'; request: JsonPatchRequest };

const TEXTS: Record<string, string> = {
  EACCES: 'permission denied',
  EPERM: 'operation not permitted',
  EEXIST: 'file already exists',
  EISDIR: 'illegal operation on a directory',
  ENOENT: 'no such file or directory',
  ENOTDIR: 'not a directory',
  ENOTEMPTY: 'directory not empty',
};

function failure(code: string, call: string, path: string): Error {
  return Object.assign(new Error(`${code}: ${TEXTS[code]}, ${call} '${path}'`), { code });
}

export class Disk {
  readonly entries = new Map<string, DiskEntry>();
  readonly log: string[] = [];
  private readonly failing = new Map<string, string>();
  private during: Array<{ key: string; steps: Step[] }> = [];
  private identities = 0;

  constructor(private readonly run: (step: Step) => void = () => undefined) {}

  private add(path: string, kind: DiskEntry['kind'], bytes: Buffer, mode: number, ageMs = 0): DiskEntry {
    const entry = { kind, bytes, mode, identity: (this.identities += 1), modifiedMs: Date.now() - ageMs };
    this.entries.set(path, entry);
    return entry;
  }

  private addFolders(path: string): void {
    const names = path.split('/').slice(1);
    for (let count = 1; count <= names.length; count += 1) {
      const folder = `/${names.slice(0, count).join('/')}`;
      if (!this.entries.has(folder)) this.add(folder, 'folder', Buffer.alloc(0), 0o755);
    }
  }

  private put(path: string, bytes: Buffer, mode: number | undefined): void {
    const existing = this.entries.get(path);
    if (existing) {
      existing.bytes = bytes;
      existing.modifiedMs = Date.now();
      if (mode !== undefined) existing.mode = mode;
      return;
    }
    this.addFolders(path.slice(0, path.lastIndexOf('/')));
    this.add(path, 'file', bytes, mode ?? 0o644);
  }

  apply(step: DiskStep): void {
    switch (step.do) {
      case 'write': return this.put(step.path, Buffer.from(step.text), step.mode);
      case 'fill': return this.put(step.path, Buffer.from(Array.from({ length: step.bytes }, (_, index) => index % 251)), undefined);
      case 'append': return this.put(step.path, Buffer.concat([this.entries.get(step.path)?.bytes ?? Buffer.alloc(0), Buffer.from(step.text)]), undefined);
      case 'replace':
        this.entries.delete(step.path);
        return this.put(step.path, Buffer.from(step.text), undefined);
      case 'folder':
        this.addFolders(step.path);
        this.entries.get(step.path)!.modifiedMs = Date.now() - (step.ageMs ?? 0);
        return;
      case 'link':
        this.addFolders(step.path.slice(0, step.path.lastIndexOf('/')));
        this.add(step.path, 'link', Buffer.alloc(0), 0o777).leadsTo = step.to;
        return;
      case 'remove':
        for (const path of [...this.entries.keys()]) if (path === step.path || path.startsWith(`${step.path}/`)) this.entries.delete(path);
        return;
      case 'fail':
        this.failing.set(`${step.call} ${step.path}`, step.code);
    }
  }

  expect(call: string, path: string, steps: Step[]): void {
    this.during.push({ key: `${call} ${path}`, steps });
  }

  private called(call: string, path: string): void {
    const key = `${call} ${path}`;
    const index = this.during.findIndex((expected) => expected.key === key);
    if (index !== -1) for (const step of this.during.splice(index, 1)[0].steps) this.run(step);
    const code = this.failing.get(key);
    if (code) throw failure(code, call, path);
  }

  private follow(call: string, path: string): { path: string; entry: DiskEntry } {
    const entry = this.entries.get(path);
    if (!entry) throw failure('ENOENT', call, path);
    return entry.leadsTo === undefined ? { path, entry } : this.follow(call, entry.leadsTo);
  }

  private stats(entry: DiskEntry): Record<string, unknown> {
    return {
      dev: 1, ino: entry.identity, size: entry.bytes.length, mtimeMs: entry.modifiedMs, mode: entry.mode,
      isFile: () => entry.kind === 'file', isDirectory: () => entry.kind === 'folder', isSymbolicLink: () => entry.kind === 'link',
    };
  }

  private note(text: string): void {
    this.log.push(text.replace(/\.(kangentic-\d+-\d+|\d+\.\d+)\.tmp/g, '.staging'));
  }

  /** Put it in place of the file system the originals import. Gives what puts that back. */
  install(): () => void {
    const memory = fs as unknown as Record<string, unknown>;
    const before = Object.keys(this.calls).map((name) => [name, name in memory ? memory[name] : undefined] as const);
    for (const [name, call] of Object.entries(this.calls)) memory[name] = async (...values: never[]) => (call as (...values: never[]) => unknown)(...values);
    // The calls that do not wait read the recorder's own files.
    const holder = globalThis as unknown as { portRecordFiles: unknown };
    const recorderFiles = holder.portRecordFiles;
    const reached = (path: string, kind: DiskEntry['kind']): DiskEntry | undefined => {
      const entry = this.entries.get(path);
      if (entry?.leadsTo !== undefined) return reached(entry.leadsTo, kind);
      return entry?.kind === kind ? entry : undefined;
    };
    holder.portRecordFiles = {
      files: { has: (path: string) => reached(path, 'file') !== undefined, get: (path: string) => reached(path, 'file')?.bytes, keys: () => this.entries.keys() },
      folders: { has: (path: string) => reached(path, 'folder') !== undefined, [Symbol.iterator]: () => [][Symbol.iterator]() },
    };
    return () => {
      for (const [name, call] of before) if (call === undefined) delete memory[name]; else memory[name] = call;
      holder.portRecordFiles = recorderFiles;
    };
  }

  left(): unknown[] {
    return [...this.entries].filter(([, entry]) => entry.kind !== 'link' && entry.bytes.length <= 1000)
      .map(([path, entry]) => [path, entry.kind === 'folder' ? null : `${entry.mode.toString(8)} ${entry.bytes.toString('utf8')}`]);
  }

  readonly calls = {
    stat: (path: string) => {
      this.called('stat', path);
      return this.stats(this.follow('stat', path).entry);
    },
    open: (path: string) => {
      this.called('open', path);
      const { entry } = this.follow('open', path);
      const bytes = (): Buffer => entry.bytes;
      return {
        stat: async () => this.stats(entry),
        read: async (buffer: Buffer, start: number, length: number, offset: number) => {
          this.called('read', path);
          return { bytesRead: bytes().copy(buffer, start, offset, offset + length) };
        },
        close: async () => undefined,
      };
    },
    lstat: (path: string) => {
      this.called('lstat', path);
      const entry = this.entries.get(path);
      if (!entry) throw failure('ENOENT', 'lstat', path);
      return this.stats(entry);
    },
    access: (path: string) => {
      this.called('access', path);
      this.follow('access', path);
    },
    chmod: (path: string, mode: number) => {
      this.called('chmod', path);
      this.note(`chmod ${path} ${mode.toString(8)}`);
      this.follow('chmod', path).entry.mode = mode;
    },
    link: (from: string, to: string) => {
      this.called('link', to);
      if (this.entries.has(to)) throw failure('EEXIST', 'link', from);
      this.note(`link ${from} ${to}`);
      this.entries.set(to, this.follow('link', from).entry);
    },
    unlink: (path: string) => {
      this.called('unlink', path);
      if (!this.entries.has(path)) throw failure('ENOENT', 'unlink', path);
      this.note(`unlink ${path}`);
      this.entries.delete(path);
    },
    readFile: (path: string, encoding?: string) => {
      this.called('readFile', path);
      const { entry } = this.follow('open', path);
      if (entry.kind === 'folder') {
        // Node names no path here, because it reads what it has opened.
        throw Object.assign(new Error(`EISDIR: ${TEXTS.EISDIR}, read`), { code: 'EISDIR' });
      }
      return encoding ? entry.bytes.toString('utf8') : Buffer.from(entry.bytes);
    },
    readdir: (path: string, options?: { withFileTypes?: boolean }) => {
      this.called('readdir', path);
      if (this.follow('scandir', path).entry.kind !== 'folder') throw failure('ENOTDIR', 'scandir', path);
      const inside = [...this.entries].filter(([other]) => other.startsWith(`${path}/`) && !other.includes('/', path.length + 1));
      return inside.map(([other, entry]) => {
        const name = other.slice(path.length + 1);
        return options?.withFileTypes ? { name, ...this.stats(entry) } : name;
      });
    },
    realpath: (path: string) => {
      this.called('realpath', path);
      return this.follow('realpath', path).path;
    },
    mkdir: (path: string, options?: { recursive?: boolean }) => {
      this.called('mkdir', path);
      if (options?.recursive) return this.addFolders(path);
      if (this.entries.has(path)) throw failure('EEXIST', 'mkdir', path);
      this.note(`mkdir ${path}`);
      this.add(path, 'folder', Buffer.alloc(0), 0o755);
    },
    rmdir: (path: string) => {
      this.called('rmdir', path);
      if (!this.entries.has(path)) throw failure('ENOENT', 'rmdir', path);
      if ([...this.entries.keys()].some((other) => other.startsWith(`${path}/`))) throw failure('ENOTEMPTY', 'rmdir', path);
      this.note(`rmdir ${path}`);
      this.entries.delete(path);
    },
    writeFile: (path: string, text: string, options: { mode: number }) => {
      this.called('writeFile', path);
      this.note(`write ${path} ${options.mode.toString(8)}`);
      this.put(path, Buffer.from(text), options.mode);
    },
    rename: (from: string, to: string) => {
      this.called('rename', to);
      const entry = this.entries.get(from);
      if (!entry) throw failure('ENOENT', 'rename', from);
      this.note(`rename ${from} ${to}`);
      this.entries.delete(from);
      this.entries.set(to, entry);
    },
    rm: (path: string) => {
      if (this.entries.delete(path)) this.note(`rm ${path}`);
    },
  };
}

interface Told { at: number; event?: { sessionId: string }; [fact: string]: unknown }

/** Two sessions work side by side, so what they tell in one millisecond is sorted by session. */
function inOrder(told: Told[]): Told[] {
  return told.sort((left, right) => left.at - right.at || (left.event?.sessionId ?? '').localeCompare(right.event?.sessionId ?? ''));
}

export async function runDiskScript(limits: Partial<FileTailOptions> & { maxContentJsonBytes?: number }, steps: Step[]): Promise<unknown> {
  const told: Told[] = [];
  const tell = (fact: Record<string, unknown>): void => {
    told.push({ at: Date.now() - START_MS, ...fact });
  };
  let room: number | null = null;
  let emitted = 0;
  const emit = (type: string) => (event: { data?: string }): void => {
    emitted += 1;
    if (room !== null) room -= 1;
    const { data } = event;
    const summary = data !== undefined && data.length > 200 ? { data: `${data.length} #${crc32(data).toString(16)}` } : {};
    tell({ event: { type, ...event, ...summary } });
  };
  const run = (step: Step): void => {
    switch (step.do) {
      case 'advance': throw new Error('time only passes between steps');
      case 'during': return disk.expect(step.call, step.path, step.steps);
      case 'watch': return tail.watch(step.session, step.files, step.searches);
      case 'unwatch': return void tail.unwatch(step.session).then(() => tell({ unwatched: step.session, watching: tail.isWatching(step.session) }));
      case 'sizes': return void tail.sizes(step.session).then((sizes) => tell({ sizes }));
      case 'detach': return tail.markDetached();
      case 'resume': return tail.resumeDetached(step.lost);
      case 'room': room = step.events; return;
      case 'dispose': tail.dispose(); return hooks.dispose();
      case 'watchHooks': return hooks.watch(step.session, step.directory, step.statusFile ?? null);
      case 'unwatchHooks': return void hooks.unwatch(step.session).then(() => tell({ unwatchedHooks: step.session, left: hooks.watchedCount }));
      case 'hold': return hooks.setHeld(step.held);
      case 'resend': return hooks.resendUnclaimed();
      case 'patch': return void patchJsonFile(step.request).then((patched) => tell({ patched }), (error: Error) => tell({ failed: error.message }));
      default: return disk.apply(step);
    }
  };
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  // A step on the very millisecond a timer fires has no order the port could be held to.
  let firedAt = 0;
  for (const name of ['setTimeout', 'setInterval'] as const) {
    const start = globalThis[name] as unknown as (work: () => void, ms: number) => unknown;
    globalThis[name] = ((work: () => void, ms: number) => start(() => { firedAt = Date.now(); work(); }, ms)) as never;
  }
  const disk = new Disk(run);
  const putBack = disk.install();
  const tail = new FileTail({ emit: emit('fileChunk'), maySend: () => room === null || room > 0, streamOffset: () => emitted * 1000, ...limits });
  const hooks = new HookWatcher({ emit: emit('hookFile'), maxContentJsonBytes: limits.maxContentJsonBytes });
  // Real, because only the timers are mocked: every promise that can settle has settled after it.
  const settle = (): Promise<void> => new Promise((resolve) => { setImmediate(resolve); });
  try {
    for (const step of steps) {
      if (step.do !== 'advance') {
        if (firedAt === Date.now()) throw new Error(`a timer fired as this step began: ${JSON.stringify(step)}`);
        run(step);
      }
      for (let passed = 0; passed < (step.do === 'advance' ? step.ms : 1); passed += 1) {
        await settle();
        mock.timers.tick(1);
      }
      await settle();
    }
  } finally {
    tail.dispose();
    hooks.dispose();
    putBack();
    mock.timers.reset();
  }
  return { told: inOrder(told), log: disk.log, left: disk.left() };
}

type Script = [Parameters<typeof runDiskScript>[0], Step[]];

const LOG = '/home/dev/.agent/log.jsonl';
const watch = (path = LOG, key = 'transcript', session = 'session-one'): Step => ({ do: 'watch', session, files: [{ key, path }] });
const write = (text: string, path = LOG): Step => ({ do: 'write', path, text });
const advance = (ms: number): Step => ({ do: 'advance', ms });
const search = (over: Partial<HostFileSearch> = {}): HostFileSearch => ({ key: 'transcript', directory: '/home/dev/.agent', fileName: '^rollout-.*-abc\\.jsonl$', depth: 2, ...over });
const searching = (over: Partial<HostFileSearch> = {}): Step => ({ do: 'watch', session: 'session-one', files: [], searches: [search(over)] });

export const TAIL_SCRIPTS: Script[] = [
  // Growth, and nothing sent twice.
  [{}, [watch(), advance(300), write('one\n'), advance(300), { do: 'append', path: LOG, text: 'two\n' }, advance(600), { do: 'unwatch', session: 'session-one' }, advance(300)]],
  // Two chunks a scan, the rest later. What a character's middle is does not matter to bytes.
  [{ chunkBytes: 4 }, [write('caf\u00e9 \u{1f600} abcdefghijk'), watch(), advance(1000)]],
  [{}, [{ do: 'fill', path: LOG, bytes: 310_000 }, watch(), advance(600)]],
  // Cut shorter, then replaced by a longer file, then emptied.
  [{}, [write('first version'), watch(), advance(255), write('short'), advance(255), { do: 'replace', path: LOG, text: 'a longer second version' }, advance(255), write(''), advance(255), write('again'), advance(255)]],
  [{}, [write('gone soon'), watch(), advance(255), { do: 'remove', path: LOG }, advance(255), write('back, longer'), advance(255), { do: 'unwatch', session: 'session-one' }, advance(5)]],
  // Swapped between the look and the open.
  [{}, [write('before'), watch(), { do: 'during', call: 'open', path: LOG, steps: [{ do: 'replace', path: LOG, text: 'after the swap' }] }, advance(600)]],
  [{ chunkBytes: 4 }, [write('abcdefghijklmnop'), watch(), { do: 'during', call: 'read', path: LOG, steps: [write('ab')] }, advance(600)]],
  // No room: the scan leaves it, and the last pass waits for it, then gives up.
  [{ chunkBytes: 4, finalWaitMs: 300 }, [write('abcdefgh'), watch(), { do: 'room', events: 1 }, advance(600), { do: 'unwatch', session: 'session-one' }, advance(100), { do: 'room', events: 1 }, advance(60), { do: 'room', events: 0 }, advance(400)]],
  [{ chunkBytes: 4, finalWaitMs: 300 }, [write('abcdefghijkl'), watch(), { do: 'room', events: 0 }, advance(300), { do: 'unwatch', session: 'session-one' }, advance(500)]],
  [{ chunkBytes: 4 }, [write('abcdefghijkl'), watch(), { do: 'room', events: 0 }, { do: 'unwatch', session: 'session-one' }, advance(100), { do: 'dispose' }, advance(200)]],
  [{ chunkBytes: 2, finalChunks: 3 }, [write('abcdefghijkl'), watch(), { do: 'unwatch', session: 'session-one' }, advance(5), { do: 'unwatch', session: 'session-one' }, { do: 'sizes', session: 'session-one' }]],
  // The app leaves. The same one comes back with nothing lost, then with some of it, then with the reset lost.
  [{}, [write('one'), watch(), advance(255), { do: 'detach' }, { do: 'append', path: LOG, text: 'two' }, advance(600), { do: 'resume', lost: null }, advance(255)]],
  [{}, [write('one'), watch(), advance(255), { do: 'detach' }, { do: 'resume', lost: { from: 0, to: 500 } }, advance(255), write('on'), advance(255), { do: 'resume', lost: { from: 1000, to: 1500 } }, advance(255), { do: 'resume', lost: { from: 2000, to: 2001 } }, advance(255)]],
  // Another app: a watch after the drop starts over, with a reset.
  [{}, [write('one'), watch(), advance(255), { do: 'detach' }, watch(), advance(255), watch(), advance(255)]],
  [{}, [watch(), write(''), advance(255), { do: 'detach' }, watch(), advance(600)]],
  [{}, [write('one'), watch(), advance(255), { do: 'resume', lost: { from: 5000, to: 6000 } }, watch(), advance(255)]],
  // A drop that lost bytes while a chunk was being read.
  [{ chunkBytes: 4 }, [write('abcdefghijkl'), watch(), advance(255), { do: 'during', call: 'read', path: LOG, steps: [{ do: 'resume', lost: { from: 0, to: 1 } }] }, advance(600)]],
  // Files named again: one kept, one dropped, one new, and the same key at another path.
  [{}, [
    write('A', '/a'), write('B', '/b'), write('C', '/c'),
    { do: 'watch', session: 'session-one', files: [{ key: 'a', path: '/a' }, { key: 'b', path: '/b' }] }, advance(255),
    { do: 'watch', session: 'session-one', files: [{ key: 'c', path: '/c' }, { key: 'a', path: '/a' }, { key: 'b', path: '/c' }] }, advance(255),
    { do: 'append', path: '/b', text: 'B' }, { do: 'append', path: '/a', text: 'A' }, advance(255),
    { do: 'sizes', session: 'session-one' },
  ]],
  // A watch during the last pass goes on after it.
  [{}, [write('one'), watch(), { do: 'during', call: 'open', path: LOG, steps: [watch()] }, { do: 'unwatch', session: 'session-one' }, advance(300), { do: 'append', path: LOG, text: 'two' }, advance(300)]],
  // The sizes come first, and hold the session's sending.
  [{}, [write('one'), write('three', '/b'), { do: 'watch', session: 'session-one', files: [{ key: 'a', path: LOG }, { key: 'none', path: '/none' }, { key: 'folder', path: '/home' }, { key: 'b', path: '/b' }] }, { do: 'sizes', session: 'session-one' }, { do: 'sizes', session: 'other' }, advance(255)]],
  // Two sessions, and one that fails beside one that does not.
  [{}, [
    write('A', '/a'), write('B', '/b'), { do: 'fail', call: 'open', path: '/a', code: 'EACCES' },
    { do: 'watch', session: 'session-one', files: [{ key: 'a', path: '/a' }, { key: 'b', path: '/b' }] }, watch('/b', 'other', 'session-two'),
    advance(255), { do: 'unwatch', session: 'session-one' }, { do: 'append', path: '/b', text: 'B' }, advance(255),
  ]],
  // A folder is no file.
  [{}, [{ do: 'folder', path: LOG }, watch(), advance(255), { do: 'unwatch', session: 'session-one' }]],
  // Searches: the newest name, a deeper folder, a link that is not followed, and the growing wait.
  [{}, [write('old', '/home/dev/.agent/2026/01/rollout-1-abc.jsonl'), write('new', '/home/dev/.agent/2026/02/rollout-2-abc.jsonl'), write('no', '/home/dev/.agent/2026/02/rollout-3-abd.jsonl'), searching(), advance(255), searching(), { do: 'sizes', session: 'session-one' }, advance(255)]],
  [{}, [write('deep', '/home/dev/.agent/a/b/c/rollout-1-abc.jsonl'), searching(), advance(255), searching({ depth: 3 }), advance(255)]],
  [{}, [write('x', '/elsewhere/rollout-1-abc.jsonl'), { do: 'link', path: '/home/dev/.agent/z', to: '/elsewhere' }, { do: 'link', path: '/home/dev/.agent/rollout-9-abc.jsonl', to: '/elsewhere/rollout-1-abc.jsonl' }, searching(), advance(255), { do: 'unwatch', session: 'session-one' }]],
  [{}, [searching(), advance(400), write('late', '/home/dev/.agent/rollout-1-abc.jsonl'), advance(2000)]],
  [{ searchDelayMs: 300, searchMaxDelayMs: 700 }, [searching(), advance(3200), write('later', '/home/dev/.agent/rollout-1-abc.jsonl'), advance(1000)]],
  [{}, [searching(), advance(300), write('last pass', '/home/dev/.agent/rollout-1-abc.jsonl'), { do: 'sizes', session: 'session-one' }, { do: 'unwatch', session: 'session-one' }, advance(5)]],
  [{}, [write('kept', '/home/dev/.agent/rollout-1-abc.jsonl'), searching(), advance(255), { do: 'remove', path: '/home/dev/.agent/rollout-1-abc.jsonl' }, write('other', '/home/dev/.agent/rollout-2-abc.jsonl'), advance(600)]],
];

const HOOKS = '/home/dev/.kangentic/hooks/one';
const watchHooks = (statusFile?: string): Step => ({ do: 'watchHooks', session: 'session-one', directory: HOOKS, statusFile });
const record = (name: string, text = `stop\n1\nid\n{"n":"${name}"}`): Step => write(text, `${HOOKS}/${name}`);

export const HOOK_SCRIPTS: Script[] = [
  // In name order, once each, and never one still being written.
  [{}, [record('inbox/20-b.rec'), record('inbox/10-a.rec'), record('inbox/.30-c.rec'), record('inbox/40.txt'), record('requests/1.req'), record('requests/1.rec'), watchHooks(), advance(105), record('inbox/05.rec'), advance(300)]],
  // Claimed, then the same name again.
  [{}, [watchHooks(), record('inbox/1.rec'), advance(105), { do: 'remove', path: `${HOOKS}/inbox/1.rec` }, advance(105), record('inbox/1.rec', 'again'), advance(105)]],
  // Held while no app is there, sent again after a loss.
  [{}, [{ do: 'hold', held: true }, watchHooks('/s/status.json'), record('inbox/1.rec'), write('{"a":1}', '/s/status.json'), advance(305), { do: 'hold', held: false }, advance(105), { do: 'resend' }, advance(105)]],
  // The status file: only a change, and never one that is too large.
  [{ maxContentJsonBytes: 40 }, [watchHooks('/s/status.json'), advance(105), write('{"a":1}', '/s/status.json'), advance(105), write('{"a":1}', '/s/status.json'), advance(105), advance(105), write('x'.repeat(39), '/s/status.json'), advance(105), write('y', '/s/status.json'), advance(105)]],
  [{ maxContentJsonBytes: 80 }, [watchHooks(), record('inbox/1.rec', `a\nb\nc\n{"tool":"${'x'.repeat(100)}","n":1}`), record('inbox/2.rec', `a\nb\nc\n${'x'.repeat(100)}`), advance(105)]],
  // The last look sends what is there, and a record that cannot be read waits.
  [{}, [watchHooks(), record('inbox/1.rec'), record('inbox/2.rec'), { do: 'fail', call: 'readFile', path: `${HOOKS}/inbox/1.rec`, code: 'EACCES' }, { do: 'unwatchHooks', session: 'session-one' }, { do: 'unwatchHooks', session: 'session-one' }, record('inbox/3.rec'), advance(205)]],
  // The original's own bug: a watch that takes the session's place during the last look ends with it.
  [{}, [record('inbox/1.rec'), watchHooks(), { do: 'during', call: 'readdir', path: `${HOOKS}/requests`, steps: [watchHooks()] }, { do: 'unwatchHooks', session: 'session-one' }, record('inbox/2.rec'), advance(205)]],
  [{}, [record('inbox/1.rec'), record('inbox/2.rec'), watchHooks(), { do: 'during', call: 'readFile', path: `${HOOKS}/inbox/2.rec`, steps: [{ do: 'resend' }] }, advance(305), { do: 'dispose' }, record('inbox/3.rec'), advance(205)]],
];

const CONFIG = '/home/dev/.claude.json';
const LOCK = '/home/dev/.claude.json.lock';
const patch = (over: Partial<JsonPatchRequest> = {}): Step => ({ do: 'patch', request: { path: CONFIG, ops: [{ op: 'set', at: ['a', 'b'], value: 1 }], ...over } });

export const PATCH_SCRIPTS: Script[] = [
  [{}, [{ do: 'write', path: CONFIG, text: '{"z":{"y":[1.5,"caf\u00e9"]},"a":{}}', mode: 0o640 }, patch(), patch(), patch({ ops: [] })]],
  [{}, [patch(), patch({ path: '/deep/er/file.json' })]],
  // Through a link, which stays one.
  [{}, [write('{}', '/dotfiles/claude.json'), { do: 'link', path: CONFIG, to: '/dotfiles/claude.json' }, patch()]],
  ...['[]', 'null', '{"a":', '', '\ufeff{}', '"text"'].map((text): Script => [{}, [write(text, CONFIG), patch({ lockDirectory: LOCK })]]),
  [{}, [write('{}', CONFIG), { do: 'fail', call: 'readFile', path: CONFIG, code: 'EACCES' }, patch({ lockDirectory: LOCK })]],
  [{}, [write('{"a":[1]}', CONFIG), patch({ lockDirectory: LOCK }), patch({ ops: [{ op: 'other', at: ['a'] } as never] }), patch({ ops: [{ op: 'set', at: ['b'] } as never] }), patch({ ops: [{ op: 'set', at: [1], value: 1 } as never] })]],
  [{}, [write('{}', CONFIG), { do: 'fail', call: 'rename', path: CONFIG, code: 'EACCES' }, patch({ lockDirectory: LOCK })]],
  [{}, [write('{}', CONFIG), { do: 'fail', call: 'realpath', path: CONFIG, code: 'EACCES' }, { do: 'fail', call: 'stat', path: CONFIG, code: 'EACCES' }, patch()]],
  // The lock: taken in turn, waited for, broken when stale, and given up on.
  [{}, [write('{}', CONFIG), patch({ lockDirectory: LOCK }), patch({ lockDirectory: LOCK, ops: [{ op: 'set', at: ['c'], value: 2 }] })]],
  [{}, [write('{}', CONFIG), { do: 'folder', path: LOCK }, patch({ lockDirectory: LOCK }), advance(500), { do: 'remove', path: LOCK }, advance(900)]],
  [{}, [write('{}', CONFIG), { do: 'folder', path: LOCK, ageMs: 9_900 }, patch({ lockDirectory: LOCK }), advance(1000)]],
  [{}, [write('{}', CONFIG), { do: 'folder', path: LOCK, ageMs: 60_000 }, { do: 'fail', call: 'rmdir', path: LOCK, code: 'ENOTEMPTY' }, patch({ lockDirectory: LOCK }), advance(13_000)]],
  [{}, [write('{}', CONFIG), patch({ lockDirectory: '/none/lock' }), { do: 'fail', call: 'mkdir', path: LOCK, code: 'EACCES' }, patch({ lockDirectory: LOCK })]],
];

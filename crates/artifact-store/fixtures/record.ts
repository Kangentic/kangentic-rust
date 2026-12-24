/** What the originals of this crate answer. `node scripts/port-record.mjs` runs it. */
import path from 'node:path';
import * as hostArtifactFsModule from '../../../src/main/artifacts/local/host-artifact-fs';
import {
  isAbandonedStaging, isInsideRoot, type ArtifactCopySource, type ArtifactFs,
} from '../../../src/main/artifacts/local/artifact-fs';
import { blankCanvasFiles } from '../../../src/main/artifacts/local/blank-canvas';
import {
  allowedBoardWidth, canvasManifestFile, listedBoards, newestCanvasBoards, wireframeBoardsOf,
} from '../../../src/main/artifacts/local/canvas-manifest-file';
import { LocalArtifactStore, checkVersionFiles, type ArtifactFileInput } from '../../../src/main/artifacts/local/local-artifact-store';
import { markupLines } from '../../../src/main/artifacts/local/markup-lines';
import { cropOnPage, pictureSize } from '../../../src/main/artifacts/local/picture-size';
import { micromark } from 'micromark';
import { gfm, gfmHtml } from 'micromark-extension-gfm';
import { files } from './files';
import { MARKDOWN } from './markdown';
import { office } from './office';
import type { HostCommandRequest, HostCommandResult } from '../../../src/main/remote/protocol/messages';

type Hidden = Record<string, unknown>;

const ROOT = '/p/.kangentic/artifacts';

/** A folder in memory. `failAt` names calls that fail, such as `renameFolder:/v2`. */
class MemoryFs implements ArtifactFs {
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
      const [name, end] = failure.split(':');
      if (name === call && target.endsWith(end)) throw new Error(`no ${call}`);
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

type FileInput = [path: string, text: string] | [path: string, from: string, size: number];

function fileInputs(files: FileInput[]): ArtifactFileInput[] {
  return files.map((file) => (file.length === 2
    ? { path: file[0], bytes: Buffer.from(file[1]) }
    : { path: file[0], copyFrom: { place: 'local' as const, path: file[1], size: file[2] } }));
}

const KEY_ORDER = [
  'id', 'taskId', 'number', 'name', 'nameChosen', 'kind', 'url', 'file', 'readable', 'captured', 'provisional', 'standIn', 'original', 'versions', 'nextVersion',
  'pendingPrompt', 'pendingPromptFrom', 'pendingPromptFromUnknown', 'published', 'createdAt', 'updatedAt',
];
const ORIGINAL_ORDER = ['kind', 'url', 'file', 'readable', 'captured', 'provisional', 'standIn', 'bytes', 'savedAt'];
const VERSION_ORDER = ['number', 'savedAt', 'bytes', 'pdf', 'prompt', 'promptFrom', 'promptFromUnknown', 'savedInLane'];

function ordered(value: Hidden, order: string[]): Hidden {
  const place = (key: string): number => (order.includes(key) ? order.indexOf(key) : order.length);
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => place(left) - place(right)));
}

/**
 * An edit of the original puts a key it adds last, and its next read and write puts the key back in its place.
 * The port always writes that place, so the recording is brought to it.
 */
function inReadOrder(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(inReadOrder);
  if (value === null || typeof value !== 'object') return value;
  const held = value as Hidden;
  if (!('taskId' in held && 'versions' in held)) return Object.fromEntries(Object.entries(held).map(([key, member]) => [key, inReadOrder(member)]));
  const versions = (held.versions as Hidden[]).map((version) => ordered(version, VERSION_ORDER));
  const original = held.original ? ordered(held.original as Hidden, ORIGINAL_ORDER) : held.original;
  return ordered({ ...held, versions, original }, KEY_ORDER);
}

/** Only what the store wrote: the records a step puts there are on one line. */
function recordInReadOrder(file: string, text: string): string {
  if (!file.endsWith('/artifact.json') || !text.startsWith('{\n')) return text;
  return `${JSON.stringify(inReadOrder(JSON.parse(text)), null, 2)}\n`;
}

/** `$0` is the id of the first artifact the steps made. */
type Step = [call: string, ...values: unknown[]];

async function runSteps(steps: Step[]): Promise<unknown> {
  const memory = new MemoryFs();
  const store = new LocalArtifactStore(memory);
  const ids: string[] = [];
  const known = (value: unknown): unknown => (typeof value === 'string' ? value.replace(/\$(\d)/g, (_all, index: string) => ids[Number(index)]) : value);
  const run = async ([call, ...given]: Step): Promise<unknown> => {
    const values = given.map(known);
    const text = values as string[];
    switch (call) {
      case 'fail': return void memory.failAt.add(text[0]);
      case 'mend': return void memory.failAt.clear();
      case 'put': return void memory.files.set(`${ROOT}/${text[0]}`, Buffer.from(text[1]));
      case 'saveVersion': {
        const input = values[0] as Record<string, unknown>;
        const saved = await store.saveVersion({ ...input, artifactId: known(input.artifactId), files: fileInputs(input.files as FileInput[]) } as Parameters<typeof store.saveVersion>[0]);
        if (saved.created) ids.push(saved.artifact.id);
        return saved;
      }
      case 'saveOriginal': {
        const input = values[0] as Record<string, unknown>;
        const saved = await store.saveOriginal({ ...input, files: fileInputs(input.files as FileInput[]) } as Parameters<typeof store.saveOriginal>[0]);
        ids.push(saved.id);
        return saved;
      }
      case 'discardOriginal': {
        const input = values[0] as Record<string, unknown>;
        const staged = await store.stageOriginal({ ...input, files: fileInputs(input.files as FileInput[]) } as Parameters<typeof store.saveOriginal>[0]);
        const held = Object.keys(memory.tree()).length;
        await store.discardOriginal(staged);
        return held;
      }
      case 'retakeOriginal': return store.retakeOriginal(text[0], text[1], fileInputs(values[2] as FileInput[]), values[3] as string | undefined ?? undefined, values[4] as boolean);
      case 'addPendingPrompt': return store.addPendingPrompt(text[0], text[1], values[2] as string[], values[3] as 'owner' | undefined ?? undefined);
      case 'dropPendingPrompt': return store.dropPendingPrompt(text[0], text[1], values[2] as string[], values[3] as 'owner' | undefined ?? undefined);
      case 'setPublished': return store.setPublished(text[0], text[1], values[2] as Parameters<typeof store.setPublished>[2]);
      case 'rename': return store.rename(text[0], text[1], text[2]);
      case 'deleteVersions': return store.deleteVersions(text[0], text[1], values[2] as number[]);
      case 'deleteArtifact': return store.deleteArtifact(text[0], text[1]);
      case 'deleteTask': return store.deleteTask(text[0]);
      case 'get': return store.get(text[0], text[1]);
      case 'list': return store.list(text[0]);
      case 'readFile': return (await store.readFile(text[0], text[1], values[2] as number | 'original', text[3]))?.toString('utf8') ?? null;
      case 'versionListing': return store.versionListing(text[0], text[1], values[2] as number);
      case 'contentBytes': return store.contentBytes(text[0], text[1], values[2] as number | 'original');
      case 'newestCanvasBoards': return newestCanvasBoards(store, text[0]);
      default: throw new Error(`no step ${call}`);
    }
  };
  const answers: unknown[] = [];
  for (const step of steps) {
    try {
      answers.push({ ok: inReadOrder((await run(step)) ?? null) });
    } catch (error) {
      answers.push({ error: (error as Error).message, refused: (error as Error).name === 'RefusalError' });
    }
  }
  const tree = Object.fromEntries(Object.entries(memory.tree()).map(([file, held]) => [file, recordInReadOrder(file, held)]));
  return { answers, tree };
}

const TASK = 'task-1';
const page = (text: string): FileInput[] => [['index.html', text]];
const save = (values: Record<string, unknown>): Step => ['saveVersion', { taskId: TASK, ...values }];
const original = (values: Record<string, unknown>): Step => ['saveOriginal', { taskId: TASK, name: 'Copy', kind: 'web', files: page('copy'), ...values }];
const canvas = (boards: unknown[], files: FileInput[] = []): FileInput[] => [['canvas.json', JSON.stringify({ boards })], ...files];
const board = (file: string, more: object = {}) => ({ file, title: `Board ${file}`, width: 800, ...more });
const RECORD = `${TASK}/abcdefghijkl/artifact.json`;
const record = (values: object): string => JSON.stringify({
  id: 'abcdefghijkl', taskId: TASK, name: 'Old', kind: 'page', original: null, versions: [], nextVersion: 1,
  createdAt: '2025-12-01T00:00:00.000Z', updatedAt: '2025-12-01T00:00:00.000Z', ...values,
});
const readBack = (values: object): Step[][] => [[['put', RECORD, record(values)], ['get', TASK, 'abcdefghijkl'], ['list', TASK]]];
const version = (number: unknown, more: object = {}) => ({ number, savedAt: '2025-12-01T00:00:00.000Z', bytes: 4, ...more });
const pdfPage = (name: string): FileInput[] => {
  const hidden = fileOriginals as unknown as { browserDrawnPage: (extension: string, name: string, title: string, size: number) => { body: string } | null };
  return [['index.html', `<body>${hidden.browserDrawnPage('.pdf', name, '', 0)?.body ?? ''}</body>`], [name, '%PDF']];
};

import * as fileOriginals from '../../../src/main/artifacts/local/file-originals';

const STORE_STEPS: Step[][] = [
  [save({ name: 'Plan', files: page('one') }), save({ artifactId: '$0', files: page('two') }), save({ artifactId: '$0', name: '  New   name ', files: page('two') }), ['list', TASK], ['get', TASK, '$0'], ['readFile', TASK, '$0', 2, 'index.html'], ['readFile', TASK, '$0', 2, '../x'], ['readFile', TASK, '$0', 9, 'index.html'], ['versionListing', TASK, '$0', 1], ['versionListing', TASK, '$0', 8], ['contentBytes', TASK, '$0', 1]],
  [save({ name: 'Plan', files: page('one') }), save({ artifactId: '$0', files: page('two') }), ['deleteVersions', TASK, '$0', [2]], save({ artifactId: '$0', files: page('three') }), ['deleteVersions', TASK, '$0', [1, 3, 3]], save({ artifactId: '$0', files: page('four') })],
  [save({ name: 'Plan', files: page('one'), savedInLane: 'lane-1' }), save({ artifactId: '$0', files: page('one b'), replaceVersion: 1, savedInLane: 'lane-2' }), save({ artifactId: '$0', files: page('two'), savedInLane: 'lane-3' }), save({ artifactId: '$0', files: page('late'), replaceVersion: 1 }), save({ artifactId: '$0', name: 'Named', files: page('late'), replaceVersion: 3 })],
  [save({ name: 'Plan', files: page('one') }), ['fail', 'renameFolder:/v1'], save({ artifactId: '$0', files: page('two'), replaceVersion: 1 }), ['mend'], ['readFile', TASK, '$0', 1, 'index.html'], ['fail', 'renameFolder:/v2'], save({ artifactId: '$0', files: page('two') }), ['mend'], ['list', TASK]],
  [['fail', 'writeFile:/index.html'], save({ name: 'Plan', files: page('one') }), ['list', TASK]],
  [['fail', 'writeFile:/artifact.json'], save({ name: 'Plan', files: page('one') }), original({}), ['list', TASK]],
  [save({ name: 'Plan', files: page('one') }), ['addPendingPrompt', TASK, '$0', ['wider', 'blue é 🎨']], ['get', TASK, '$0'], save({ artifactId: '$0', files: page('one b'), replaceVersion: 1 }), save({ artifactId: '$0', files: page('two') }), save({ artifactId: '$0', files: page('three') })],
  [save({ name: 'Plan', files: page('one') }), ['addPendingPrompt', TASK, '$0', ['a', 'b']], ['addPendingPrompt', TASK, '$0', ['a'], 'task_agent'], ['addPendingPrompt', TASK, '$0', ['a', 'b']], ['dropPendingPrompt', TASK, '$0', ['a', 'b']], ['dropPendingPrompt', TASK, '$0', ['a']], ['get', TASK, '$0'], ['dropPendingPrompt', TASK, '$0', ['a'], 'task_agent'], ['dropPendingPrompt', TASK, '$0', ['zzz']], ['get', TASK, '$0'], ['dropPendingPrompt', TASK, '$0', ['b']], ['get', TASK, '$0'], ['addPendingPrompt', TASK, 'bbbbbbbbbbbb', ['a']]],
  [save({ name: 'Plan', files: page('one') }), ['addPendingPrompt', TASK, '$0', ['x'], 'task_agent'], save({ artifactId: '$0', files: page('two') }), ['addPendingPrompt', TASK, '$0', Array.from({ length: 60 }, (_, index) => `n${index}`)], ['get', TASK, '$0'], ['dropPendingPrompt', TASK, '$0', []]],
  [save({ name: 'Plan', files: page('one') }), ['setPublished', TASK, '$0', { url: 'https://claude.ai/a/1', version: 1, form: 'canvas', files: ['a.html'], publishedAt: '2026-01-01T00:00:00.000Z' }], save({ artifactId: '$0', files: page('two') }), ['rename', TASK, '$0', ' Better '], ['rename', TASK, '$0', '  '], ['rename', TASK, 'bbbbbbbbbbbb', 'x'], ['setPublished', TASK, 'bbbbbbbbbbbb', {}]],
  [save({ files: page('one') }), save({ name: ' ', files: page('one') }), save({ name: 'x', files: [] }), save({ name: 'x', files: [['a.html', 'x']] }), save({ name: 'x', taskId: '../x', files: page('one') }), save({ artifactId: 'nope', files: page('one') }), save({ artifactId: 'bbbbbbbbbbbb', files: page('one') }), ['deleteVersions', TASK, 'bbbbbbbbbbbb', [1]], ['deleteVersions', TASK, 'bbbbbbbbbbbb', [0]], ['get', '', 'x'], ['list', 'a/b']],
  [save({ name: 'Plan', files: page('one') }), ['put', `${TASK}/ignored/x`, 'x'], ['put', `${TASK}/bbbbbbbbbbbb/v1/index.html`, 'left'], ['list', TASK]],
  [save({ name: 'Plan', files: page('one') }), ['put', `${TASK}/$0/v7/index.html`, 'x'], ['put', `${TASK}/$0/.v2.staging-1-ab/index.html`, 'x'], ['put', `${TASK}/$0/.v2.staging-19b766c2c00-ab/index.html`, 'x'], ['put', `${TASK}/$0/notes/x`, 'x'], save({ artifactId: '$0', files: page('two') })],
  [['put', `${TASK}/bbbbbbbbbbbb/.save.staging-1-ab/index.html`, 'x'], ['put', `${TASK}/cccccccccccc/.save.staging-1-ab/index.html`, 'x'], ['put', `${TASK}/cccccccccccc/v1/index.html`, 'x'], ['list', TASK]],
  [original({ url: 'https://a.test/' }), ['get', TASK, '$0'], ['retakeOriginal', TASK, '$0', page('again'), 'Page title', false], ['retakeOriginal', TASK, '$0', page('again'), 'Page title', false], ['retakeOriginal', TASK, '$0', page('worse'), 'Sign in', true], ['rename', TASK, '$0', 'Mine'], ['retakeOriginal', TASK, '$0', page('third'), 'Other title', false], ['retakeOriginal', TASK, '$0', [], 'Other title', false], save({ artifactId: '$0', files: page('one') }), ['retakeOriginal', TASK, '$0', page('late'), null, false], ['deleteVersions', TASK, '$0', [1]], ['retakeOriginal', TASK, '$0', page('late'), 'Other', false], ['readFile', TASK, '$0', 'original', 'index.html'], ['contentBytes', TASK, '$0', 'original']],
  [original({ url: 'https://a.test/', provisional: true }), ['retakeOriginal', TASK, '$0', page('still'), 'x', true], ['retakeOriginal', TASK, '$0', page('good'), 'y', false], ['retakeOriginal', TASK, '$0', page('worse'), 'z', true]],
  [original({ url: 'https://a.test/', captured: true }), ['retakeOriginal', TASK, '$0', page('x'), 'x', false], original({}), ['retakeOriginal', TASK, '$1', page('x'), 'x', false], ['retakeOriginal', TASK, 'bbbbbbbbbbbb', page('x'), 'x', false]],
  [original({ files: [], kind: 'figma', url: 'https://figma.com/x' }), original({ name: ' ' }), original({ kind: 'document', files: [['a.docx', 'x'], ['readable.md', '# x']], readable: 'readable.md' }), original({ files: [['a.docx', 'x']], readable: 'gone.md' }), original({ files: [['a/../b', 'x']] }), ['discardOriginal', { taskId: TASK, name: 'Copy', kind: 'web', files: page('copy') }], ['discardOriginal', { taskId: TASK, name: 'Copy', kind: 'web', files: [] }]],
  [original({ files: [['movie.mp4', '/videos/movie.mp4', 900_000_000]] }), ['deleteArtifact', TASK, '$0'], ['list', TASK], save({ name: 'Plan', files: page('one') }), ['put', 'task-2/x', 'kept'], ['deleteTask', TASK], ['deleteTask', 'task-9'], ['list', TASK]],
  [save({ name: 'Doc', files: pdfPage('a b.pdf') }), save({ artifactId: '$0', files: page('one'), replaceVersion: 1 }), save({ name: 'Doc', files: [['index.html', 'x'], ['a.pdf', 'x']] })],
  [save({ name: 'C', files: canvas([board('a.html')], [['a.html', 'a']]) }), save({ artifactId: '$0', files: canvas([board('a.html', { fidelity: 'wireframe' }), board('b.html')], [['a.html', 'a'], ['b.html', 'b']]) }), ['newestCanvasBoards', TASK], save({ name: 'P', files: page('x') }), ['newestCanvasBoards', TASK], ['newestCanvasBoards', 'task-2']],
  [...Array.from({ length: 50 }, (_, index): Step => save({ name: `A${index}`, files: page('x') })), save({ name: 'One too many', files: page('x') }), original({})],
  [['put', RECORD, record({ versions: [version(9_999_999)], nextVersion: 10_000_000 })], save({ artifactId: 'abcdefghijkl', files: page('x') })],
  [['put', RECORD, record({ original: { kind: 'web', url: 'https://a.test/', file: 'index.html', standIn: true, bytes: 3, savedAt: 's' } })], ['retakeOriginal', TASK, 'abcdefghijkl', page('x'), 'x', true]],
  [['put', RECORD, record({ original: { kind: 'web', url: 'https://a.test/', file: 'index.html', standIn: true, bytes: 3, savedAt: 's' } })], ['retakeOriginal', TASK, 'abcdefghijkl', page('x'), 'x', false]],
  ...readBack({ versions: [version(3), version(1), version(0), version('2'), version(1.5), version(10_000_000), 'x', { number: 2 }, version(2, { bytes: '9' })], nextVersion: 2 }),
  ...readBack({ nextVersion: 7 }),
  ...readBack({ nextVersion: 1.5 }),
  ...readBack({ nextVersion: '7' }),
  ...readBack({ id: 'bbbbbbbbbbbb' }),
  ...readBack({ taskId: 'task-2' }),
  ...readBack({ kind: 'video' }),
  ...readBack({ name: 7 }),
  ...readBack({ versions: {} }),
  ...readBack({ createdAt: 5, updatedAt: null, nameChosen: true }),
  ...readBack({ nameChosen: 'yes', extra: 1 }),
  ...readBack({ original: { kind: 'hologram', bytes: 1, savedAt: 's' } }),
  ...readBack({ original: { kind: 'document', url: 5, file: 'a.docx', readable: '../x', captured: 'x', provisional: true, bytes: 'x' } }),
  ...readBack({ original: { kind: 'document', url: 'u', readable: 'readable.md', captured: true, standIn: true, bytes: 5.5, savedAt: 's' } }),
  ...readBack({ versions: [version(1, { prompt: ['a', '', 5, 'b'], promptFrom: ['owner', 'task_agent'], pdf: 'a.pdf', savedInLane: 'l' }), version(2, { prompt: ['a'], promptFrom: ['owner', 'owner'], pdf: '../a.pdf', savedInLane: '' }), version(3, { prompt: ['a'], promptFrom: ['someone'] }), version(4, { prompt: ['a'], promptFrom: ['owner'] }), version(5, { prompt: [], promptFrom: ['x'] }), version(6, { prompt: ['a'], promptFromUnknown: true }), version(7, { prompt: 'a', promptFrom: null }), version(8, { prompt: ['a'], promptFrom: null })] }),
  ...readBack({ pendingPrompt: ['a', 'b'], pendingPromptFrom: ['task_agent', 'owner'] }),
  ...readBack({ pendingPrompt: ['a', 'b'], pendingPromptFrom: 'x' }),
  ...readBack({ published: { url: 'https://claude.ai/a', version: 1, publishedAt: 's', form: 'x', files: ['a', 5] } }),
  ...readBack({ published: { url: 5 } }),
  [['put', RECORD, '{'], ['get', TASK, 'abcdefghijkl']],
  [['put', RECORD, '[]'], ['get', TASK, 'abcdefghijkl']],
  [['put', RECORD, record({ name: 'half \ud83d' })], ['get', TASK, 'abcdefghijkl']],
  [['put', RECORD, record({ pendingPrompt: ['a', 'b'], pendingPromptFrom: 'x' })], ['addPendingPrompt', TASK, 'abcdefghijkl', ['c'], 'task_agent'], save({ artifactId: 'abcdefghijkl', files: page('x') })],
];

const MIXED = 1024 * 1024;
/** Files too large to write out here: a path and a size. */
function checkSizes(files: [path: string, size: number | null][]): string {
  return checkVersionFiles(files.map(([file, size]) => (size === null
    ? { path: file, copyFrom: { place: 'local' as const, path: '/x', size: 1 } }
    : { path: file, bytes: file === 'canvas.json' ? Buffer.from('{"boards":[]}') : Buffer.alloc(size) })));
}

const reply = (values: Partial<HostCommandResult>): Partial<HostCommandResult> => values;
const FOLDER = '/home/dev/project/.kangentic/artifacts';

/** One call on a host that gives the same answer to each command. */
async function onHost(folder: string | null, answer: Partial<HostCommandResult> | string, call: string, ...values: unknown[]): Promise<unknown> {
  const requests: HostCommandRequest[] = [];
  const access = {
    async runCommand(request: HostCommandRequest): Promise<HostCommandResult> {
      requests.push({ ...request, args: request.args.map((argument) => (argument.includes('\n') ? '<script>' : argument)) });
      if (typeof answer === 'string') throw new Error(answer);
      return { code: 0, stdout: '', stderr: '', timedOut: false, ...answer };
    },
  };
  const files = hostArtifactFsModule.hostArtifactFs(access, '/home/dev/project', folder ?? undefined);
  let outcome: unknown;
  try {
    outcome = { ok: (await (files as unknown as Record<string, (...given: unknown[]) => Promise<unknown>>)[call](...values)) ?? null };
  } catch (error) {
    outcome = { error: (error as Error).message, name: (error as Error).name };
  }
  return { outcome, requests };
}

const PAGES = [
  '', 'plain', '<p>one</p>', '<p class="a>b">x</p>', "<p class='a>b'>x</p>", '<br/><img src="x" />', '<!doctype html><html><!-- a > b --><body>', '<!-- open', 'a < b <3 c', '<', '<p', 'x<p class="open',
  '<script>if (a < b) { "</p>" }</script><b>x</b>', '<SCRIPT>a<b</Script ><i>', '<style>a>b{}</style', '<style>a</style\u00a0>b<b>', '<title>a<b</title/>', '<textarea><b></textarea\n><b>', '<plaintext><b></b>', '<script src="x"/><b>', '<?xml version="1"?><x:y-z a="1">', '</p ><//>', 'é<b>🎨</b>\r\n<i\n>', '<noscript><img></noscript><script', '<a/b>x</a/b>',
];

const recordings = {
  'store-steps': { now: '2026-01-02T03:04:05.678Z', call: runSteps, inputs: STORE_STEPS.map((steps) => [steps]) },
  'version-files': {
    call: checkSizes,
    inputs: [
      [[]],
      [[['index.html', 1]]],
      [[['index.html', 26_214_400]]],
      [[['index.html', 26_214_401]]],
      [[['index.html', 25 * MIXED], ['a', 25 * MIXED], ['b', 25 * MIXED], ['c', 5 * MIXED]]],
      [[['index.html', 25 * MIXED], ['a', 25 * MIXED], ['b', 25 * MIXED], ['c', 5 * MIXED + 1]]],
      [[['index.html', 1], ['A.png', 1], ['a.PNG', 1]]],
      [[['index.html', 1], ['É.png', 1], ['é.png', 1]]],
      [[['index.html', null], ['video.mp4', null]]],
      [[['canvas.json', null]]],
      [[['canvas.json', 1]]],
      [[['index.html', 1], ['../a', 1]]],
      [[['a.html', 1]]],
      [Array.from({ length: 400 }, (_, index) => [index === 0 ? 'index.html' : `f${index}`, 1])],
      [Array.from({ length: 401 }, (_, index) => [index === 0 ? 'index.html' : `f${index}`, 1])],
    ],
  },
  'inside-root': {
    call: (root: string, candidate: string) => [isInsideRoot(root, candidate, path.win32), isInsideRoot(root, candidate, path.posix)],
    inputs: [
      ['/r', '/r'], ['/r', '/r/a'], ['/r', '/r/a/b'], ['/r', '/'], ['/r', '/r/../x'], ['/r', '/r/..a'], ['/r', '/ra'], ['C:\\r', 'C:\\r\\a'], ['C:\\r', 'C:\\R\\a'], ['C:\\r', 'D:\\r\\a'], ['C:\\r', 'C:\\r\\..\\..x'], ['C:\\r', 'C:/r/a/../..'],
    ],
  },
  'abandoned-staging': {
    call: isAbandonedStaging,
    inputs: ['.v1.staging-19b7c2c0000-ab', '.v1.staging-1-ab', '.v1.staging-1-AB', 'v1.staging-1-ab', '.staging-1-ab', '..staging-1-ab', '.a.staging-1-b.staging-2-c', '.v1.staging-ffffffffffffffffffff-ab', '.é\n.staging-1-a', ''].flatMap((name) => [[name, 1_767_323_045_678], [name, 86_400_001], [name, 86_400_002]]),
  },
  'markup-lines': { call: markupLines, inputs: PAGES.map((html) => [html]) },
  'blank-canvas': { call: () => blankCanvasFiles().map((file) => [file.path, 'bytes' in file ? file.bytes.toString('utf8') : '']), inputs: [[]] },
  'canvas-boards': {
    call: (text: string | null) => {
      const boards = listedBoards(text === null ? null : Buffer.from(text));
      const manifest = canvasManifestFile({ boards });
      return { boards, wireframes: wireframeBoardsOf(boards), file: [manifest.path, manifest.bytes.toString('utf8')] };
    },
    inputs: [
      [null], [''], ['{"boards":[]}'],
      [JSON.stringify({ boards: [board('a.html', { fidelity: 'wireframe', title: ' É 🎨 ' }), board('b.html', { fidelity: 'real' }), board('c.html', { fidelity: 'wireframe', options: [{ label: 'x', picked: true }, { label: 'y', recommended: true }] })] })],
    ],
  },
  'board-width': { call: allowedBoardWidth, inputs: [0, -5, 319.5, 320, 800.4, 800.5, 3840, 1e9].map((width) => [width]) },
  'picture-size': {
    call: pictureSize,
    inputs: (['card', 'board', 'copy'] as const).flatMap((purpose) => [null, 0, -3, 699.995, 899.995, 900.5, 4000.9, 90_000].flatMap((height) => [null, 0, 390.5, 1280, 2560.4, 9000].map((width) => [purpose, height, width]))),
  },
  'crop-on-page': {
    call: cropOnPage,
    inputs: [
      [{ x: 100, y: 100, width: 50, height: 20 }, { width: 1280, height: 700 }],
      [{ x: 3.2, y: -40, width: 50.5, height: 60.1 }, { width: 1280, height: 700 }],
      [{ x: 1270, y: 690, width: 500, height: 200 }, { width: 1280, height: 700 }],
      [{ x: 1400, y: 10, width: 10, height: 10 }, { width: 1280, height: 700 }],
      [{ x: 10, y: -100, width: 10, height: 10 }, { width: 1280, height: 700 }],
    ],
  },
  ...office,
  ...files,
  'markdown': { call: (source: string) => micromark(source, { extensions: [gfm()], htmlExtensions: [gfmHtml()] }), inputs: MARKDOWN.map((source) => [source]) },
  'host-folder-script': { call: () => (hostArtifactFsModule as unknown as Hidden).FOLDER_SCRIPT, inputs: [[]] },
  'host-files': {
    call: onHost,
    inputs: [
      [null, reply({ stdout: 'KG:dir:v1\r\nKG:file:a b \r\nnoise\nKG:ok\r\n' }), 'listDir', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:missing\n' }), 'listDir', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:ok\n' }), 'listDir', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:refused\n' }), 'listDir', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:error:rename\n', code: 3 }), 'renameFolder', `${FOLDER}/task/a`, `${FOLDER}/task/b`],
      [null, reply({ stdout: 'KG:ok\n', code: 2, stderr: ' boom\n' }), 'listDir', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:ok\n', code: 2 }), 'listDir', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:ok\n', code: null }), 'listDir', `${FOLDER}/task`],
      [null, 'link down', 'listDir', `${FOLDER}/task`],
      [null, reply({ code: null, timedOut: true }), 'listDir', `${FOLDER}/task`],
      [null, reply({ error: 'cannot start' }), 'listDir', `${FOLDER}/task`],
      [null, reply({}), 'removeTree', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:ok\n' }), 'removeTree', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:bytes:15\nKG:ok' }), 'treeBytes', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:bytes:-15\nKG:ok' }), 'treeBytes', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:ok' }), 'treeBytes', `${FOLDER}/task`],
      [null, reply({ stdout: `KG:hash:12:${'a'.repeat(64)}:a:b.html\nKG:hash:3::é/ c\nKG:hash:x::d\nKG:hash:1:abc:e\nKG:ok\n` }), 'hashTree', `${FOLDER}/task`],
      [null, reply({ stdout: 'KG:missing\n' }), 'hashTree', `${FOLDER}/task`],
      [null, reply({}), 'listDir', '/home/dev/project'],
      ['drawings', reply({}), 'listDir', `${FOLDER}/task`],
      [null, reply({}), 'renameFolder', `${FOLDER}/a`, '/elsewhere'],
      [null, reply({}), 'readFile', FOLDER, 5],
      [null, reply({ stdout: 'KG:missing\nKG:ok\n' }), 'readFile', `${FOLDER}/t/a.html`, 5],
      [null, reply({ stdout: 'KG:size:9\nKG:toobig\nKG:ok\n' }), 'readFile', `${FOLDER}/t/a.html`, 5],
      [null, reply({ stdout: 'KG:missing\nKG:ok\n' }), 'openRead', `${FOLDER}/t/a.html`],
    ],
  },
};

export default recordings;

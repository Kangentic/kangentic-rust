// The parts of the Changes panel that draw nothing. Most cases are those of the originals' unit tests.
import { alignDiffLines, buildPickDiff, pickLabel, type LinePick, type PickLineChange } from '../../../../src/renderer/components/dialogs/task-detail/changes/changes-pick-diff';
import { scopeForGroup, stagingPaths, toLiveScope } from '../../../../src/renderer/components/dialogs/task-detail/changes/changes-scope';
import {
  DiffContentCache, EMPTY_DIFF_TEXT, changesFileSeedFrom, diffContentEqual, diffContentFromSeed, diffContentImageBytes, diffScopeKey,
  fetchDiffContent, fetchDocumentImage, imageCompareState, trimImageCache,
  type DiffContent, type DiffContentScope, type DiffImageContent, type DiffImageSide, type ImageCompareMode,
} from '../../../../src/renderer/components/dialogs/task-detail/changes/diff-content';
import { monacoThemeForTheme, selectDiffAlgorithmOptions } from '../../../../src/renderer/components/dialogs/task-detail/changes/diff-render-options';
import { snapshotDiffViewer, type DiffViewerSnapshotState, type SnapshotDiffEditor } from '../../../../src/renderer/components/dialogs/task-detail/changes/diff-viewer-snapshot';
// The original keeps these two to itself.
// @ts-expect-error -- see above
import { deletedLineAt, pickBetween } from '../../../../src/renderer/components/dialogs/task-detail/changes/line-pick';
import { FILE_STATUS_CONFIG } from '../../../../src/renderer/components/dialogs/task-detail/changes/file-status';
import { openChangesFileWindow } from '../../../../src/renderer/components/dialogs/task-detail/changes/open-file-window';
import { CHANGES_FILE_SEED_MAX_CHARS, type PopOutChangesFileParams, type PopOutChangesFileSeed } from '../../../../src/shared/pop-out/pop-out';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { THEME_BASES, type GitDiffStatus, type GitFileContentInput, type GitFileContentResult, type GitImageContentResult, type ThemeMode } from '../../../../src/shared/types';

const original = 'a\nb\nc\nd\ne\n';
const modified = 'a\nB1\nB2\nc\ne\nf\n';
const line = (originalStartLineNumber: number, originalEndLineNumber: number, modifiedStartLineNumber: number, modifiedEndLineNumber: number): PickLineChange =>
  ({ originalStartLineNumber, originalEndLineNumber, modifiedStartLineNumber, modifiedEndLineNumber });
const changes = [line(2, 2, 2, 3), line(4, 4, 4, 0), line(5, 0, 6, 6)];
const crlf = (text: string): string => text.replace(/\n/g, '\r\n');
/** Texts with what changed between them, the last out of order and past the end. */
const pairs: [string, string, PickLineChange[]][] = [
  [original, modified, changes], [crlf(original), crlf(modified), changes], ['', 'x\ny', [line(0, 0, 1, 2)]], ['x\ny\n', '', [line(1, 2, 0, 0)]],
  ['a\n\nb', 'a\n\nb', []], ['old\na\nb', 'a\nb', [line(1, 1, 0, 0)]], [original, modified, [...changes].reverse()], ['a', 'b', [line(1, 3, 1, 4)]], ['a\r\r\nb\n\n', 'a\r\nb\n\n', [line(1, 1, 1, 1)]],
];
const picks: LinePick[] = (['modified', 'original'] as const).flatMap((side) => [[1, 1], [2, 3], [4, 5], [6, 6], [1, 9], [40, 41]].map(([start, end]) => ({ side, start, end })));

/** One text of a viewer: its lines, how far down it is, and what is in view. A text in place of the last is what fails, and `!` is for something thrown that is no error. */
type ViewerSide = [lines: number | null, top: number, visible: [number, number][] | string];
type ViewerState = [split: boolean, language: string, ...flags: boolean[]];

function viewer(changed: number | null, folded: number | null, sides: ViewerSide[]): SnapshotDiffEditor {
  const [first, second] = sides.map(([lines, top, visible]) => ({
    getModel: () => (lines === null ? null : { getLineCount: () => lines }),
    getScrollTop: () => top,
    getScrollHeight: () => 27000,
    getLayoutInfo: () => ({ height: 528 }),
    getVisibleRanges: () => {
      if (typeof visible === 'string') throw visible === '!' ? visible : Object.assign(new Error('Illegal value for lineNumber'), { name: visible });
      return visible.map(([startLineNumber, endLineNumber]) => ({ startLineNumber, endLineNumber }));
    },
    getDomNode: () => ({ closest: () => (folded === null ? null : { querySelectorAll: () => ({ length: folded }) }) }),
  }));
  return { getOriginalEditor: () => first, getModifiedEditor: () => second, getLineChanges: () => (changed === null ? null : Array.from({ length: changed }, () => ({}))) } as unknown as SnapshotDiffEditor;
}

/** Stands for an element beside removed lines, whose top is at 100. */
class StandInElement {
  closest(selector: string) { return selector.includes('lightbulb') ? null : this; }
  getBoundingClientRect() { return { top: 100 }; }
}

const image = (dataUrl: string, size = dataUrl.length, width = 10, height = 20): DiffImageSide => ({ kind: 'image', size, dataUrl, width, height });
const sides: (DiffImageSide | null)[] = [null, image('data:a'), image('data:b'), image('data:a', 9), image('data:a', 6, 1, 1), { kind: 'too-large', size: 1 }, { kind: 'too-large', size: 2 }, { kind: 'lfs-pointer', size: 1 }, { kind: 'undecodable', size: 1 }, { kind: 'unreadable' }];
const pictures = (first: DiffImageSide | null, second: DiffImageSide | null, fingerprints: DiffImageContent['fingerprints'] = {}): DiffContent => ({ text: EMPTY_DIFF_TEXT, image: { original: first, modified: second, fingerprints } });
const text: GitFileContentResult = { original: 'before\n', modified: 'after\n', language: 'typescript' };
const contents: DiffContent[] = [
  { text, image: null }, { text: { ...text, modified: 'c' }, image: null }, { text: { ...text, original: 'c' }, image: null }, { text: { ...text, language: 'xml' }, image: null },
  { text, image: { original: null, modified: null, fingerprints: {} } }, pictures(image('data:a'), null, { original: 'file:4:1:racy' }), pictures(image('data:a'), null, { original: 'file:4:1' }),
];
const weigh = (weight: number): DiffContent => weight ? pictures(null, image('x'.repeat(weight))) : { text, image: null };

const scopes: DiffContentScope[] = [
  { projectPath: '/project', baseBranch: 'main' },
  { projectPath: '/project', baseBranch: 'main', worktreePath: '/project/tree', scope: 'staged' },
  { projectPath: 'C:\\Users\\dev\\"a"', baseBranch: 'é', commitOid: 'abc', range: { base: 'one', head: 'two' }, scope: 'branch' },
];

const seedTexts = { half: 'x'.repeat(CHANGES_FILE_SEED_MAX_CHARS / 2), short: 'before\n' };
type SeedText = keyof typeof seedTexts;

/** What the browser and the core answer, and what was asked of the core. */
function outside(answers: { fileContent?: GitFileContentResult | string; fileImage?: GitImageContentResult | string; open?: boolean | string }) {
  const asked: unknown[] = [];
  const decoded: string[] = [];
  const answer = (name: string, value: unknown) => (...given: unknown[]) => {
    asked.push([name, ...given.filter((one) => one !== undefined)]);
    return typeof value === 'string' ? Promise.reject(new Error(value)) : Promise.resolve(value);
  };
  class StandInReader {
    result: string | null = null;
    onload: (() => void) | null = null;
    readAsDataURL(blob: Blob): void {
      void blob.arrayBuffer().then((buffer) => { this.result = `data:${blob.type};base64,${Buffer.from(buffer).toString('base64')}`; this.onload?.(); });
    }
  }
  /** Its size is in its first two bytes. With none it is no picture. */
  class StandInImage {
    naturalWidth = 0;
    naturalHeight = 0;
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    set src(dataUrl: string) {
      decoded.push(dataUrl);
      const bytes = Buffer.from(dataUrl.slice(dataUrl.indexOf(',') + 1), 'base64');
      queueMicrotask(() => { if (bytes.length < 2) this.onerror?.(); else { [this.naturalWidth, this.naturalHeight] = bytes; this.onload?.(); } });
    }
  }
  const electronAPI = { git: { fileContent: answer('fileContent', answers.fileContent), fileImage: answer('fileImage', answers.fileImage) }, popOut: { open: answer('open', answers.open) } };
  Object.assign(globalThis, { FileReader: StandInReader, Image: StandInImage });
  Object.assign((globalThis as unknown as { window?: object }).window ?? Object.assign(globalThis, { window: {} }).window, { electronAPI });
  return { asked, decoded };
}

const file = (filePath: string, status: GitDiffStatus = 'M'): GitFileContentInput => ({ projectPath: '/project', baseBranch: 'main', filePath, status, scope: 'working' });
const bytes = (values: number[], fingerprint: string) => ({ kind: 'bytes' as const, size: values.length, bytes: new Uint8Array(values), fingerprint });
const held = pictures(image('data:image/png;base64,OLD', 3), image('data:image/png;base64,AQID', 3, 1, 2), { original: 'blob:original', modified: 'file:3:42' });
type Answers = Parameters<typeof outside>[0];
const reads: [GitFileContentInput, boolean, DiffContent | null, Answers][] = [
  [file('assets/font.woff2'), true, null, {}],
  [file('src/index.ts'), false, null, { fileContent: text }],
  [file('src/index.ts'), false, null, { fileContent: 'no such file' }],
  [file('icons/logo.svg'), false, null, { fileContent: text, fileImage: { original: { kind: 'unreadable' }, modified: { kind: 'too-large', size: 99, fingerprint: 'blob:m' } } }],
  [file('icons/logo.svg'), true, null, { fileContent: text, fileImage: { original: { kind: 'unreadable' }, modified: { kind: 'unreadable' } } }],
  [file('icons/logo.svg'), false, null, { fileContent: text, fileImage: 'worktree removed' }],
  [file('icons/logo.svg'), false, null, { fileContent: 'worktree removed', fileImage: { original: null, modified: null } }],
  [file('shots/home.png'), true, null, { fileImage: 'worktree removed' }],
  [file('icons/new.svg', 'A'), false, null, { fileContent: text, fileImage: { original: null, modified: { kind: 'too-large', size: 5, fingerprint: 'file:5:1' } } }],
  [file('shots/home.png'), true, null, { fileImage: { original: { kind: 'too-large', size: 99, fingerprint: 'blob:o' }, modified: { kind: 'lfs-pointer', size: 130, fingerprint: 'file:130:1' } } }],
  [file('shots/new.png', 'A'), true, null, { fileImage: { original: null, modified: { kind: 'unreadable' } } }],
  [file('shots/home.png'), true, held, { fileImage: { original: { kind: 'unchanged', fingerprint: 'blob:original' }, modified: { kind: 'unchanged', fingerprint: 'file:3:42' } } }],
  [file('shots/home.png'), true, held, { fileImage: { original: { kind: 'unchanged', fingerprint: 'blob:other' }, modified: bytes([1, 2, 3], 'file:3:43') } }],
  [file('shots/home.png'), true, pictures({ kind: 'unreadable' }, { kind: 'too-large', size: 99 }, { modified: 'blob:held' }), { fileImage: { original: { kind: 'unreadable' }, modified: { kind: 'unchanged', fingerprint: 'blob:held' } } }],
  [file('shots/home.png'), true, pictures({ kind: 'unreadable' }, null, { original: 'blob:held' }), { fileImage: { original: { kind: 'unchanged', fingerprint: 'blob:held' }, modified: { kind: 'unchanged', fingerprint: 'x' } } }],
  [file('shots/home.jpg'), true, null, { fileImage: { original: bytes([4, 5, 6], 'a'), modified: bytes([], 'b') } }],
  [file('shots/home.ico'), true, held, { fileImage: { original: bytes([0, 5], 'a'), modified: bytes([5, 0], 'b') } }],
];

const params: PopOutChangesFileParams = { taskId: 'task', projectId: 'project', filePath: 'src/a.ts', scope: 'working', projectPath: '/project', baseBranch: 'main', status: 'M', binary: false, taskDisplayId: 7, taskTitle: 'A task' };
const seed: PopOutChangesFileSeed = { filePath: 'src/a.ts', ...text };

export default {
  'align-diff-lines': { call: alignDiffLines, inputs: pairs },
  'build-pick-diff': { call: buildPickDiff, inputs: pairs.flatMap((pair) => picks.map((pick) => [...pair, pick] as const)) },
  'pick-label': { call: pickLabel, inputs: picks.map((pick) => [pick]) },
  'deleted-line': {
    call: (lines: PickLineChange[], after: number, down: number) => {
      Object.assign(globalThis, { HTMLElement: StandInElement });
      const hit = deletedLineAt({ getLineChanges: () => lines }, 18, after, new StandInElement(), down) as { line: number; zoneFirstLine: number } | null;
      return hit && [hit.line, hit.zoneFirstLine];
    },
    // The viewer says 1 for removed lines above the first one, which belong to a change after line 0.
    inputs: [
      ...[1, 2, 3, 4, 5, 6].map((after) => [changes, after, 100]), [[line(1, 2, 0, 0)], 1, 100], [[line(1, 2, 1, 1)], 1, 100], [[line(1, 2, 1, 1), line(5, 6, 2, 3)], 1, 120],
      ...[0, 99.5, 100, 117.99, 118, 135, 136, 500].map((down) => [[line(7, 8, 10, 0)], 10, down]),
    ] as [PickLineChange[], number, number][],
  },
  'pick-between': {
    call: (anchor: number, hit: number) => { const { start, end, anchor: kept } = pickBetween(anchor, { side: 'modified', line: hit, zoneMargin: null, zoneFirstLine: null }) as LinePick & { anchor: number }; return [start, end, kept]; },
    inputs: [[3, 3], [3, 7], [7, 3]],
  },
  'viewer-snapshot': {
    call: (changed: number | null, folded: number | null, first: ViewerSide, second: ViewerSide, [split, language, ...flags]: ViewerState) => {
      const [hideUnchangedRegions, foldReenablePending, foldReenableInProgress, contentMatches] = flags;
      return snapshotDiffViewer(viewer(changed, folded, [first, second]), { viewMode: split ? 'split' : 'inline', language, hideUnchangedRegions, foldReenablePending, foldReenableInProgress, contentMatches } as DiffViewerSnapshotState);
    },
    inputs: [
      [2, 2, [1500, 100, [[1, 10]]], [3000, 200, [[1, 5], [2900, 2930]]], [true, 'typescript', true, false, true, true]],
      [2, 0, [1500, 26982, 'Error'], [3000, 26982, [[1480, 1509]]], [false, 'typescript', false, true, false, false]],
      [2, 0, [1500, 0, '!'], [3000, 0, 'not a name'], [true, 'plaintext', true, false, true, true]],
      [null, null, [null, 0, []], [null, 0, 'BugIndicatingError'], [true, 'typescript', true, false, true, true]],
    ] as [number | null, number | null, ViewerSide, ViewerSide, ViewerState][],
  },
  'to-live-scope': { call: toLiveScope, inputs: [['staged'], ['working'], ['branch'], [undefined]] },
  'scope-for-group': { call: scopeForGroup, inputs: (['working', 'branch'] as const).flatMap((scope) => (['staged', 'changes'] as const).map((group) => [scope, group] as const)) },
  'staging-paths': {
    call: (paths: string[], files: [string, string?][]) => stagingPaths(paths, files.map(([path, oldPath]) => ({ path, ...(oldPath === undefined ? {} : { oldPath }) }))),
    inputs: [[['new', 'edit'], [['new', 'old'], ['edit']]], [['edit', 'gone'], [['new', 'old'], ['edit']]], [['new', 'old'], [['new', 'old']]], [['new'], [['new', '']]], [[], []]] as [string[], [string, string?][]][],
  },
  'diff-algorithm': { call: selectDiffAlgorithmOptions, inputs: [[100, 200], [150_000, 150_000], [100_000, 100_000], [100_000, 100_001], [0, 0]] },
  'viewer-theme': { call: (theme: string) => monacoThemeForTheme(theme as ThemeMode), inputs: [...Object.keys(THEME_BASES), 'not-a-real-theme'].map((theme) => [theme]) },
  'file-status': {
    call: (status: GitDiffStatus) => {
      const { icon, colorClass, label } = FILE_STATUS_CONFIG[status];
      return { icon: (icon as unknown as { displayName: string }).displayName, colorClass, label: (label as { message?: string }).message };
    },
    inputs: Object.keys(FILE_STATUS_CONFIG).map((status) => [status as GitDiffStatus]),
  },
  'diff-scope-key': { call: diffScopeKey, inputs: scopes.map((scope) => [scope]) },
  'same-diff-content': {
    call: diffContentEqual,
    inputs: [...contents.flatMap((first) => contents.map((second) => [first, second] as const)), ...sides.flatMap((first) => sides.map((second) => [pictures(first, null), pictures(second, null)] as const)), [pictures(null, sides[1]), pictures(null, sides[2])]],
  },
  'image-bytes': { call: diffContentImageBytes, inputs: [...contents, pictures(sides[1], sides[5]), pictures(sides[1], sides[2])].map((content) => [content]) },
  'trim-image-cache': {
    call: (weights: number[], budget: number) => { const cache = new Map(weights.map((weight, index) => [`${index}`, { result: weigh(weight) }])); trimImageCache(cache, budget); return [...cache.keys()]; },
    inputs: [[[40, 40, 40], 90], [[0, 50, 500], 100], [[0, 0, 0], 0], [[10, 0, 10, 0], 5], [[], 5], [[40, 40], 80]],
  },
  'diff-content-cache': {
    call: (steps: [string, string, number?][]) => { const cache = new DiffContentCache<{ result: DiffContent }>(90); return steps.map(([step, key, weight]) => { if (step === 'set') cache.set(key, { result: weigh(weight ?? 0) }); return [step === 'get' ? cache.get(key) !== undefined : null, cache.keys()]; }); },
    inputs: [
      [[['set', 'first', 40], ['set', 'second', 40], ['get', 'first'], ['set', 'third', 40]]], [[['set', 'first', 40], ['set', 'second', 40], ['set', 'first', 40], ['set', 'third', 40]]],
      [[['set', 'first', 40], ['set', 'second', 40], ['get', 'absent'], ['set', 'third', 40]]], [[['set', 'text', 0], ['set', 'big', 500], ['set', 'bigger', 600]]],
    ] as [[string, string, number?][]][],
  },
  'image-compare-state': {
    call: (first: DiffImageSide | null, second: DiffImageSide | null, mode: ImageCompareMode) => imageCompareState({ original: first, modified: second, fingerprints: {} }, mode),
    inputs: [sides[0], sides[1], sides[5], sides[9]].flatMap((first) => [sides[0], sides[2], sides[6], sides[8]].flatMap((second) => (['side-by-side', 'slider', 'overlay', 'diff'] as const).map((mode) => [first, second, mode] as const))),
  },
  'file-seed': {
    call: (first: SeedText, second: SeedText, more: string, hasImage: boolean) => {
      const content = { text: { original: seedTexts[first], modified: seedTexts[second] + more, language: 'plaintext' }, image: hasImage ? pictures(null, null).image : null };
      const made = changesFileSeedFrom('src/a.ts', content);
      return made && { filePath: made.filePath, language: made.language, lengths: [made.original.length, made.modified.length] };
    },
    inputs: [['short', 'short', '', false], ['short', 'short', '', true], ['half', 'half', '', false], ['half', 'half', 'x', false], ['half', 'short', '\u{1F600}'.repeat(63_996), false], ['half', 'short', '\u{1F600}'.repeat(63_997), false]] as [SeedText, SeedText, string, boolean][],
  },
  'content-from-seed': { call: diffContentFromSeed, inputs: [[seed, 'src/a.ts'], [seed, 'src/other.ts'], [null, 'src/a.ts'], ['src/a.ts', 'src/a.ts'], [{ ...seed, modified: 7 }, 'src/a.ts']] as [unknown, string][] },
  'fetch-diff-content': {
    call: async (input: GitFileContentInput, binary: boolean, previous: DiffContent | null, answers: Answers) => {
      const { asked, decoded } = outside(answers);
      const result = await fetchDiffContent(input, binary, previous).catch((error: Error) => error.message);
      const kept = typeof result === 'string' ? [] : [result.image?.original, result.image?.modified].map((side, index) => side != null && side === [previous?.image?.original, previous?.image?.modified][index]);
      // A test has its answers at once, so a text that fails is known before the picture is asked for.
      return { result, kept, asked: typeof result === 'string' ? asked.slice(0, 1) : asked, decoded };
    },
    inputs: reads,
  },
  'fetch-document-image': {
    call: async (scope: DiffContentScope, filePath: string, side: 'original' | 'modified', answers: Answers) => {
      const { asked } = outside(answers);
      const result = await fetchDocumentImage(scope, filePath, side).catch((error: Error) => ({ failed: error.message }));
      // In the order of the input type. The original has it as the scope was written.
      const inOrder = (input: Partial<GitFileContentInput>) => ({ worktreePath: input.worktreePath, projectPath: input.projectPath, baseBranch: input.baseBranch, filePath: input.filePath, status: input.status, scope: input.scope, commitOid: input.commitOid, range: input.range });
      return { result, asked: (asked as [string, Partial<GitFileContentInput>][]).map(([name, input]) => [name, inOrder(input)]) };
    },
    inputs: [
      [scopes[0], 'docs/a.md', 'original', {}], [scopes[1], 'docs/a.png', 'original', { fileImage: { original: bytes([1, 2], 'a'), modified: null } }], [scopes[2], 'docs/a.svg', 'modified', { fileImage: { original: null, modified: bytes([1, 2], 'a') } }],
      [scopes[0], 'docs/a.png', 'modified', { fileImage: { original: bytes([1, 2], 'a'), modified: null } }], [scopes[0], 'docs/a.png', 'modified', { fileImage: { original: null, modified: { kind: 'too-large', size: 1, fingerprint: 'a' } } }], [scopes[0], 'docs/a.png', 'modified', { fileImage: 'gone' }],
    ] as [DiffContentScope, string, 'original' | 'modified', Answers][],
  },
  'open-file-window': {
    call: async (hasSeed: boolean, answers: Answers) => {
      const { asked } = outside(answers);
      const toasts: unknown[] = [];
      useToastStore.setState({ addToast: ((toast: object) => { toasts.push(toast); return ''; }) as never });
      await openChangesFileWindow(params, hasSeed ? seed : undefined);
      return { asked, toasts };
    },
    inputs: [[true, { open: true }], [false, { open: false }], [false, { open: "Error invoking remote method 'popOut:open': Error: no window left" }], [false, { open: '' }]] as [boolean, Answers][],
  },
};

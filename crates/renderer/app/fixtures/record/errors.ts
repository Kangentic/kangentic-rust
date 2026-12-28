// What a window says of its errors. The Sentry SDK is outside a recording, so what goes to it is compared with
// the cases of the original's own test in tests/recorded/errors.rs.
import { endings, replaceGlobals } from '../../../hooks/fixtures/record/page';
import { componentNamesOf, windowKind } from '../../../../../src/renderer/error-reporting';
import { disposeViewModelWithEditor, readAttachedViewModel } from '../../../../../src/renderer/monaco-diff-view-model';
import {
  createMonacoUnexpectedErrorHandler,
  registerDiffViewerSnapshotReader,
  toCallSiteFrames,
  type DiffViewerSnapshot,
} from '../../../../../src/renderer/monaco-error-funnel';

type Step = [string, ...unknown[]];
const LINE_NUMBER = 'Illegal value for lineNumber';

function ended<Answer>(work: () => Answer): Answer {
  try {
    return work();
  } finally {
    for (const end of endings.splice(0)) end();
  }
}

const kindOf = (descriptor: unknown, warmKind: string | null, hash: string): string => ended(() => {
  replaceGlobals({ electronAPI: { popOut: { getDescriptor: () => descriptor, warmKind } }, location: { hash } });
  return windowKind();
});

/** A reader is `{ snapshot }`, `{ fails }`, or `{ raises, snapshot }`: an error of its own that goes in as it reads. */
interface Reader { snapshot?: DiffViewerSnapshot | null; fails?: string; raises?: string }

function funnel(steps: Step[]): unknown[] {
  const log: unknown[] = [];
  const registered = new Map<string, () => void>();
  let now = Date.parse('2026-01-01T12:00:00Z');
  const realNow = Date.now;
  const realError = console.error;
  Date.now = () => now;
  console.error = (tag: unknown, text: unknown) => { log.push(['logs', `${String(tag)} ${String(text)}`]); };
  const handle = createMonacoUnexpectedErrorHandler({
    defaultHandler: (error) => { log.push(['throws', error instanceof Error ? error.message : error]); },
    reportHandled: (error, tags, contexts) => {
      // Whose stack it was is this computer's.
      const { call_site: site, ...rest } = contexts;
      log.push(['reports', (error as Error).message, tags, { call_site: Object.keys(site), ...rest }]);
    },
  });
  const does: Record<string, (...values: never[]) => void> = {
    open: (name: string, reader: Reader) => {
      registered.set(name, registerDiffViewerSnapshotReader(() => {
        if (reader.raises) handle(new Error(reader.raises));
        if (reader.fails) throw new Error(reader.fails);
        return reader.snapshot ?? null;
      }));
    },
    close: (name: string) => { registered.get(name)?.(); registered.delete(name); },
    error: (message: string) => { handle(new Error(message)); },
    text: (message: string) => { handle(message); },
    wait: (milliseconds: number) => { now += milliseconds; },
  };
  try {
    for (const [step, ...values] of steps) does[step](...(values as never[]));
  } finally {
    for (const leave of registered.values()) leave();
    Date.now = realNow;
    console.error = realError;
  }
  return log;
}

/** A viewer with the parts the two functions read. `attach` gives the texts in it and the texts its comparison is of. */
function viewer(steps: Step[]): unknown[] {
  const log: unknown[] = [];
  const pairs = new Map<number, object>();
  const pair = (id: number | null): object | null => {
    if (id === null) return null;
    if (!pairs.has(id)) pairs.set(id, {});
    return pairs.get(id)!;
  };
  let texts: object | null = null;
  let attached: unknown = null;
  let changed: Array<() => void> = [];
  let disposed: Array<() => void> = [];
  const editor = {
    _diffModel: { get: () => attached },
    getModel: () => texts,
    onDidChangeModel: (run: () => void) => { changed.push(run); return { dispose: () => { log.push('stops'); changed = changed.filter((known) => known !== run); } }; },
    getModifiedEditor: () => ({ onDidDispose: (run: () => void) => { disposed.push(run); } }),
  } as never;
  const does: Record<string, (...values: never[]) => void> = {
    created: () => { disposeViewModelWithEditor(editor); },
    attach: (name: string | null, shown: number | null, compared: number | null) => {
      texts = pair(shown);
      attached = name === null ? null : { model: pair(compared), dispose: () => { log.push(['ends', name]); } };
      for (const run of changed) run();
    },
    read: () => { const read = readAttachedViewModel(editor); log.push(['reads', read !== null]); read?.dispose(); },
    dispose: () => { for (const run of disposed.splice(0)) run(); },
  };
  for (const [step, ...values] of steps) does[step](...(values as never[]));
  return log;
}

const error: Step = ['error', LINE_NUMBER];
const snapshot = (language: string, hide?: boolean): Reader => ({ snapshot: { view_mode: 'split', language, line_change_count: 1, original_visible_ranges: null, ...(hide === undefined ? {} : { hide_unchanged_regions: hide }) } });
const funnels: Step[][] = [
  [error],
  [['error', 'an unrelated bug'], ['text', LINE_NUMBER], ['error', `${LINE_NUMBER}\n\n    at x (y.js:1:1)`], ['error', 'TextModel got disposed before DiffEditorWidget model got reset'], ['text', 'trying to pop an empty stack']],
  [['open', 'a', snapshot('typescript', true)], ['open', 'b', snapshot('json', false)], error],
  [['open', 'a', snapshot('typescript', false)], ['open', 'b', snapshot('json')], error],
  [['open', 'a', { snapshot: null }], ['open', 'b', snapshot('json')], ['open', 'c', { fails: 'editor already disposed' }], error],
  [['open', 'a', snapshot('one')], ['open', 'b', snapshot('two')], ['open', 'c', snapshot('three')], ['close', 'a'], error, ['close', 'c'], ['open', 'a', snapshot('four', true)], ['wait', 30_000], error],
  [['open', 'a', { ...snapshot('json', true), raises: LINE_NUMBER }], error, ['wait', 5], error, ['wait', 30_000], error],
  [error, ['wait', 16], error, error, ['error', 'an unrelated bug'], ['wait', 29_983], error, ['wait', 1], error, ['wait', 30_000], error],
  [error, ['wait', -600_000], error, ['wait', 1], error],
];
const viewers: Step[][] = [
  [['read'], ['created'], ['attach', 'one', 1, 1], ['read'], ['attach', null, null, null], ['read'], ['dispose'], ['attach', 'two', 2, 2]],
  [['created'], ['dispose']],
  [['created'], ['attach', 'one', 1, 1], ['attach', 'two', 2, 2], ['dispose']],
  [['created'], ['attach', 'one', 1, 1], ['attach', 'two', 2, 1], ['read'], ['dispose']],
  [['created'], ['attach', 'one', 1, 1], ['attach', 'two', null, 2], ['read'], ['attach', null, 3, null], ['dispose']],
  [['attach', 'one', 1, 1], ['created'], ['read'], ['dispose']],
];
const stacks = [
  undefined, '', 'Error: nothing below',
  `Error: ${LINE_NUMBER}\n    at new Foo (file:///C:/Users/dev/AppData/Local/app.asar/assets/index-abc.js:10:5)\n    at async scrollAll (file:///C:/Users/dev user/app.asar/assets/index-abc.js:1:2)\n    at Object.<anonymous> (/home/dev/lib/main.js:5:6)\n    at Array.map (<anonymous>)\n    at <anonymous>\n    at tick (http://localhost:5173/src/app.js?v=abc123:12:3)\n    at http://localhost:5173/src/app.js?v=abc123:12:3\n    at http://localhost:5173/src/app.js?v=abc123\r\n    at async Promise.all (index 0)`,
  '    at eval (eval at run (file:///C:/Users/dev user/x/index-abc.js:3:4), <anonymous>:1:1)\n    at eval (eval at outer (eval at inner (file:///C:/Users/dev/x/index-abc.js:3:4), <anonymous>:2:2), <anonymous>:1:1)\n    at eval at run (C:\\x\\a.js:1:1), <anonymous>:1:1\n    at eval (eval at  (C:\\x\\a.js:1:1), b/c.js:1:1)\n    at eval (eval at a (b) (C:\\x\\a.js:1:1), c.js:1:1)\n    at eval (eval at run, c.js:1:1)',
  '    at scrollTo (C:\\Program Files (x86)\\app\\index-abc.js:1:2)\n    at eval (eval at run (C:\\Users\\dev (work)\\x\\index-abc.js:3:4), <anonymous>:1:1)\n    at scrollTo (C:\\Users\\dev(\\index-abc.js:5:6)\n    at scrollTo) (C:\\a.js:1:1)\n    at a/b (c.js:1:1)\n    at )\n    at ()\n  at über (C:\\Ünter\\größe.js:1:1)\nat x (y.js?a?b:1:1)\n at',
];
const components = [
  '', '\n    at Foo (file:///C:/Users/dev/app/index.js:1:2)\n    at <anonymous>\n    at (http://localhost/x.js:1:2)\n    at Bar.Inner (http://localhost/y.js:3:4)',
  'at Foo\nat\tBar\natBaz\n at  $a_1.b-c\nat 1a\nxat Foo\n  at\n\u00a0at _x(\r\nat Ünter\nat Aß',
  Array.from({ length: 1000 }, (_, index) => `    at Component${index} (x.js:1:1)`).join('\n'),
];
const stats = { kind: 'stats', params: {} };

export default {
  'window-kind': { call: kindOf, inputs: [[null, null, ''], [stats, null, ''], [null, null, '#stats'], [null, null, '#monitor'], [null, 'changes-file', '#stats'], [null, 'Fix Acme billing', ''], [stats, 'changes-file', '']] as Array<[unknown, string | null, string]> },
  'component-names': { call: componentNamesOf, inputs: components.map((stack): [string] => [stack]) },
  'call-site-frames': { call: toCallSiteFrames, inputs: stacks.map((stack): [string | undefined] => [stack]) },
  'monaco-error-funnel': { call: funnel, inputs: funnels.map((steps): [Step[]] => [steps]) },
  'diff-view-model': { call: viewer, inputs: viewers.map((steps): [Step[]] => [steps]) },
};

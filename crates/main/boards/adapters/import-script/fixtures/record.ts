// Records what the app makes of an import script's output: src/main/boards/adapters/import-script/*. No script runs.
// @ts-expect-error The recorder can import a name its file does not export.
import { ImportScriptAdapter, firstLineOf } from '../../../../../../src/main/boards/adapters/import-script/adapter';
import { parseScriptOutput } from '../../../../../../src/main/boards/adapters/import-script/parse-output';
import { stderrTailLines, type ImportScriptRunResult } from '../../../../../../src/main/boards/adapters/import-script/runner';
import { inOrder, outcomeOf } from '../../../shared/fixtures/fake-fetch';

type Step = ['fetch' | 'ids', repository: string, projectPath: string | null, page?: number];

const each = <T>(values: T[]): Array<[T]> => values.map((value) => [value]);
const parse = (stdout: string): Promise<unknown> => outcomeOf(() => parseScriptOutput(stdout));
const item = (more: object): string => JSON.stringify([{ id: 'a', title: 'A', ...more }]);
const ended = (stdout: string, code: number | null = 0, stderr?: string): ImportScriptRunResult => ({ code, stdout, timedOut: false, stderr });
const fetched: Step[] = [['fetch', ' node list.js \n', '/p']];

// Rust has no half of an emoji, so what the original keeps of one is recorded as the sign for a character nobody knows.
const wholeCharacters = (value: unknown): unknown => JSON.parse(JSON.stringify(value), (_key, member: unknown) => typeof member === 'string' ? member.toWellFormed() : member);

const recordings = {
  'script-output': {
    call: parse,
    inputs: each([
      '[]', ' [] \r\n', '\uFEFF[{"id":" a ","title":"  A  "}]', '\uFEFF\uFEFF[]', '', 'not json', '{"id":"a","title":"A"}', 'null', '5', '[1]', '[null]', '[[]]', '["a"]', '[{}]', '[{"id":"a"}]', '[{"title":"A"}]', '[{"id":5,"title":"A"}]', '[{"id":"a","title":" "}]', '[{"id":"","title":""}]', '[{"id":"a","title":"A"},{"id":"b"}]',
      '[{"id":" a","title":"One"},{"id":"a","title":"Two"}]', '[{"id":"a","title":"One"},{"id":"a"}]', '[{"id":"a","id":"b","title":"A"}]', '[{"id":"a","title":"A"}] trailing', '[{"id":"a","title":"A",}]',
      item({ body: null }), item({ body: 5 }), item({ body: ' Why.\r\n' }), item({ body: '', labels: null, updatedAt: null }), item({ labels: [' x ', 'ui', 'x'] }), item({ labels: 'x' }), item({ labels: [''] }), item({ labels: ['x', 5] }), item({ labels: {} }), item({ labels: [] }), item({ body: 5, labels: 5, updatedAt: 5 }), item({ labels: 5, updatedAt: 5 }),
      item({ updatedAt: '2026-11-20T10:00:00+02:00' }), item({ updatedAt: 'Fri Nov 20 10:00:00 2026 +0200' }), item({ updatedAt: 'yesterday-ish' }), item({ updatedAt: 1764000000000 }), item({ updatedAt: '' }), item({ updatedAt: '+012026-11-20' }), item({ extra: { deep: [1, 2.5] } }),
      JSON.stringify(Array.from({ length: 500 }, (_, index) => ({ id: String(index), title: 'T' }))).replace(/"T"/g, '"T"'), JSON.stringify(Array.from({ length: 501 }, () => 1)),
    ]),
  },
  'script-output-halves': {
    call: async (stdout: string) => wholeCharacters(await parse(stdout)),
    inputs: each([
      '[{"id":"a\\ud83d","title":"\\ude00 b"}]', '[{"id":"a","title":"\\uD83D\\uDE00"},{"id":"b","title":"\\ude00\\ud83d"}]', '[{"id":"a","title":"\\\\ud83d"}]', '[{"id":"a","title":"\\ud83d\\n\\ud83dx"}]', '[{"id":"a","title":"\\ud83d"', '[{"id":"a","title":"\\ud83"}]',
    ]),
  },
  'script-stderr': {
    call: stderrTailLines,
    inputs: each(['', 'one\n\ntwo\r\nthree\n\nfour\n', '\u001b[31mError: bad\u001b[0m\n', '\u001b[1;31mA\u001b[K b', '\u001b]0;title\u0007 x', ' \n\u00a0\n', 'a\rb\nc', '\u001b[31m\n only']),
  },
  'script-label': {
    call: firstLineOf,
    inputs: each(['node a.js', '\n  \n  node scripts/list-changes.js  \nsecond line\n', '', ' \n ', '\r\n a\r\nb', 'a\rb']),
  },
  'script-runs': {
    call: async (steps: Step[], results: ImportScriptRunResult[]) => {
      const left = [...results];
      const next = async (): Promise<ImportScriptRunResult> => {
        const result = left.shift();
        if (!result) throw new Error('the recording has no result for this run');
        return result;
      };
      const adapter = new ImportScriptAdapter({ getShell: async () => 'sh', isRemote: () => true, runLocal: next, runOnHost: next });
      const outcomes: unknown[] = [];
      for (const [method, repository, projectPath, page = 1] of steps) {
        const project = projectPath === null ? undefined : { path: projectPath };
        outcomes.push(await outcomeOf(() => method === 'ids'
          ? adapter.listExternalIds({ source: 'script', repository }, project)
          : adapter.fetch({ source: 'script', repository, page, perPage: 100 }, () => new Set(['b']), project).then(inOrder)));
      }
      return { outcomes, runs: results.length - left.length };
    },
    now: '2026-11-17T12:00:00.000Z',
    inputs: [
      [fetched, [ended('[{"id":"a","title":"A","body":"Why.","labels":["x"],"updatedAt":"2026-11-20"},{"id":"b","title":"B"}]')]],
      [[['fetch', 'x', '/p', 2], ['fetch', 'x', null, 2], ['fetch', 'x', null], ['ids', 'x', null], ['fetch', '  ', '/p'], ['ids', '', '/p']], []],
      [[['fetch', 'x', '/p'], ['ids', ' x ', '/p'], ['ids', 'x', '/other'], ['ids', 'y', '/p'], ['fetch', 'x', '/p'], ['ids', 'x', '/p']], [ended('[]'), ended('[{"id":"1","title":"1"}]'), ended('[{"id":"2","title":"2"}]'), ended('[{"id":"3","title":"3"}]')]],
      [[['fetch', 'x', '/p'], ['ids', 'x', '/p']], [ended('', 3), ended('[]')]],
      [fetched, [ended('oops')]], [fetched, [ended('[]', 7)]], [fetched, [ended('[]', null)]], [fetched, [ended('[]', 0, 'only a warning')]], [fetched, [ended('', 1, 'warming up\n\u001b[31mError: Cannot find module\u001b[0m\n    at load (list.js:3)\n  node list.js failed\n')]], [fetched, [ended('', 1, ' \n')]], [fetched, [ended('', -1)]],
      [fetched, [{ code: null, stdout: '[]', timedOut: true }]], [fetched, [{ code: null, stdout: '', timedOut: true, error: 'also this' }]], [fetched, [{ code: null, stdout: '', timedOut: false, startFailed: true, error: 'spawn sh ENOENT' }]], [fetched, [{ code: 0, stdout: '[]', timedOut: false, error: 'the host said no' }]], [fetched, [{ code: 0, stdout: '[]', timedOut: false, error: '' }]],
    ] as Array<[Step[], ImportScriptRunResult[]]>,
  },
};

export default recordings;

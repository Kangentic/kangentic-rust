// What monaco-editor 0.58 answers, for the port to be tested against. scripts/port-record.mjs runs this.
import cursor from './cursor';
import cursors from './cursors';
import find from './find';
import font from './font';
import history from './history';
import keys from './keys';
import layout, { modelOf } from './layout';
import links from './links';
import lines from './lines';
import banner from './banner';
import menu from './menu';
import message from './message';
import overlays from './overlays';
import quick from './quick';
import ruler from './ruler';
import scroll from './scroll';
import styles from './styles';
import swatches from './swatches';
import tokens from './tokens';
import unusual from './unusual';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { DefaultLinesDiffComputer } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/diff/defaultLinesDiffComputer/defaultLinesDiffComputer.js';
// @ts-expect-error the same
import { WorkerBasedDocumentDiffProvider } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/widget/diffEditor/diffProviderFactoryService.js';
// @ts-expect-error the same
import { LegacyLinesDiffComputer } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/diff/legacyLinesDiffComputer.js';

// @ts-expect-error the same
import { LcsDiff } from '../../../../node_modules/monaco-editor/esm/vs/base/common/diff/diff.js';

interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }
interface PlainLines { startLineNumber: number; endLineNumberExclusive: number }
interface PlainChange { original: PlainLines; modified: PlainLines; innerChanges?: { originalRange: PlainRange; modifiedRange: PlainRange }[] }

const numbersOf = (range: PlainRange) => [range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn];

const plainChanges = (changes: PlainChange[]) => changes.map((change) => [
  change.original.startLineNumber, change.original.endLineNumberExclusive, change.modified.startLineNumber, change.modified.endLineNumberExclusive,
  change.innerChanges?.map((inner) => [...numbersOf(inner.originalRange), ...numbersOf(inner.modifiedRange)]) ?? null,
]);

/** `limit` counts looks at the clock, which moves on by one millisecond at each. */
function compare(algorithm: 'advanced' | 'legacy', original: string, modified: string, ignoreTrimWhitespace: boolean, limit: number) {
  const computer = algorithm === 'advanced' ? new DefaultLinesDiffComputer() : new LegacyLinesDiffComputer();
  const realNow = Date.now;
  let clock = 0;
  if (limit > 0) Date.now = () => clock++;
  try {
    const result = computer.computeDiff(original.split('\n'), modified.split('\n'), { ignoreTrimWhitespace, maxComputationTimeMs: limit, computeMoves: false });
    return {
      hitTimeout: result.hitTimeout,
      changes: plainChanges(result.changes),
    };
  } finally {
    Date.now = realNow;
  }
}

/** Two texts as the diff viewer compares them: it looks at no line when the first is empty. No worker runs here. */
async function compareTexts(original: string, modified: string) {
  const models = [original, modified].map((text) => modelOf(text));
  const lines = models.map((model) => model.getLinesContent());
  const provider = Object.assign(Object.create(WorkerBasedDocumentDiffProvider.prototype), {
    diffAlgorithm: 'advanced', telemetryService: { publicLog2() {} }, _shouldVerify: () => false,
    editorWorkerService: { computeDiff: async () => new DefaultLinesDiffComputer().computeDiff(lines[0], lines[1], { ignoreTrimWhitespace: false, maxComputationTimeMs: 0, computeMoves: false }) },
  });
  const result = await provider.computeDiff(models[0], models[1], {}, { isCancellationRequested: false });
  return { hitTimeout: false, changes: plainChanges(result.changes) };
}

const LINES = [
  '', '', '}', '{', '  }', '  return value;', '    return value;', 'const value = 1;', 'const other = 2;', 'const otherValue = 2;', '\tif (value) {', '  if (value) {',
  'import { readFile, writeFile } from "fs";', 'import { readFile } from "fs";', 'function one(first, second) {', 'function two(first, second, third) {',
  '  // A comment that is long enough to be a line of its own, with words in it.', '  // A comment that was long enough to be a line on its own, and words in it.',
  'emoji \u{1F600} and \u{1F680}', 'emoji \u{1F601} and \u{1F680}', '  trailing  ', '  trailing', 'camelCaseName', 'camelCaseOtherName', 'a,b;c', 'a, b; c', '\u00a0space', 'space',
];

/** A text, and the same text after a few edits of the kinds people make. */
function edited(seed: number, lineCount: number, edits: number): [string, string] {
  const next = counter(seed);
  const pick = () => LINES[next(LINES.length)];
  const original = Array.from({ length: lineCount }, pick);
  const modified = [...original];
  for (let edit = 0; edit < edits; edit++) {
    const at = next(modified.length + 1);
    const kind = next(6);
    if (kind === 0) modified.splice(at, 0, ...Array.from({ length: 1 + next(4) }, pick));
    else if (kind === 1) modified.splice(at, 1 + next(4));
    else if (kind === 2) modified.splice(at, 1 + next(2), pick());
    else if (kind === 3 && at < modified.length) modified[at] = `  ${modified[at]}`;
    else if (kind === 4 && at < modified.length) modified[at] = `${modified[at]} `;
    else if (at < modified.length) {
      const line = Array.from(modified[at]);
      const column = next(line.length + 1);
      modified[at] = [...line.slice(0, column), ['x', ' ', 'Word', ', more'][next(4)], ...line.slice(column + next(5))].join('');
    }
  }
  return [original.join('\n'), (modified.length === 0 ? [''] : modified).join('\n')];
}

const pairs: [string, string][] = [
  ['', ''], ['', 'a'], ['a', ''], ['a', 'a'], ['a', 'b'], ['', 'a\nb\n'], ['a\nb\n', ''], ['a\n', 'a'], ['a', 'a\n'], ['a\nb', 'a\nb'],
  ['import { Baz, Bar } from "foo";', 'import { Baz, Bar, Foo } from "foo";'],
  ['one\r\ntwo\r\nthree\r', 'one\r\n2\r\nthree\r'],
  ['a\n  b\nc', 'a\nb\nc'], ['a\nb\nc', 'a  \nb\t\nc'], ['x\n\n\ny', 'x\n\ny'], ['x\ny', 'x\n\n\n\ny'],
  // One line that changes both in its blanks and in its text.
  ['  value = 1;', 'value = 2;  '], ['a\n\tvalue = 1;\nb', 'a\n    value = 2; \n  b'],
  ['const a = 1;\n'.repeat(12), 'const b = 2;\n'.repeat(15)],
  ['line one\nline two\n'.repeat(14), 'first line\nsecond line\n'.repeat(14)],
  ...Array.from({ length: 90 }, (_, index) => edited(index + 1, 3 + (index % 25), 1 + (index % 6))),
  ...Array.from({ length: 24 }, (_, index) => edited(index + 1000, 60 + index, 12 + index)),
];

/** Short texts of few different lines, so that much of one is somewhere else in the other too. */
const alike = Array.from({ length: 640 }, (_, index) => {
  const next = counter(index + 5000);
  const words = [['', 'a', 'b', ' a', 'ab'], ['a\r', 'b\r', '', 'a', '\r'], ['ab ba', 'ab', 'ba ab a', 'b', 'aB, b'], ['a longer line', 'a long line', 'line', '', '  line'], ['a\ra', 'a\ra\r', 'a\r', 'ba\r', 'b\ra\r'], ['a', 'b'], ['a', 'aa', 'aba'], ['', 'a']][(index >> 1) % 8];
  const text = () => Array.from({ length: 1 + next(7) }, () => words[next(words.length)]).join('\n');
  return [index % 2 === 0 ? 'advanced' : 'legacy', text(), text(), index % 3 === 0, 0] as const;
});

/** Two edits in one line with more than 500 characters between them. */
const farApart = ['word ', 'a'].map((piece) => ['advanced', `one${piece.repeat(700)}two`, `other${piece.repeat(700)}more`, false, 0] as const);

/** Two long changes with nothing in common and so many empty lines between them, and a word or none. */
const emptyBetween = [3, 4, 5, 6, 7].flatMap((count) => ['', 'word'].map((word) => {
  const text = (piece: string) => [...Array.from({ length: 8 }, (_, index) => piece.repeat(index + 2)), ...Array.from({ length: count }, (_, index) => (index === 1 ? word : '')), ...Array.from({ length: 8 }, (_, index) => piece.repeat(index + 2))].join('\n');
  return ['advanced', text('abcdefgh'), text('12345678'), false, 0] as const;
}));

/** Every diagonal of a small table and some beside it, for each middle one. */
const diagonals = [2, 3, 4].flatMap((count) => Array.from({ length: count }, (_, base) => base).flatMap((base) => [0, 1, 2, 3].flatMap((step) => [-2, -1, 0, count - 1, count, count + 1].map((diagonal) => [diagonal, step, base, count]))));

const both = (['advanced', 'legacy'] as const).flatMap((algorithm) => [false, true].flatMap((ignore) => pairs.map(([original, modified]) => [algorithm, original, modified, ignore, 0] as const)));

// Past 1,700 lines and 500 characters, the comparison takes its other way. The lines repeat, so the file stays small.
const manyLines = [11, 12].flatMap((seed) => (['advanced', 'legacy'] as const).map((algorithm) => [algorithm, ...edited(seed, 900, 40), false, 0] as const));

// Two lines with little in common, past the 1,447 steps the older comparison keeps apart.
const longLines = ([[41, 'abcdefgh'], [42, 'efghijkl']] as const).map(([seed, letters]) => {
  const next = counter(seed);
  return Array.from({ length: 2500 }, () => letters[next(letters.length)]).join('');
}) as [string, string];
const outOfTime = [
  ...[1, 2, 3, 4, 6, 9, 14, 30].flatMap((limit) => [21, 22, 23].map((seed) => ['legacy', ...edited(seed, 60, 40), false, limit] as const)),
  ...[1, 3, 10, 40].map((limit) => ['advanced', ...edited(31, 900, 60), false, limit] as const),
  ['advanced', ...edited(32, 20, 5), false, 1] as const,
  ...Array.from({ length: 60 }, (_, index) => ['legacy', ...edited(100 + index, 30, 25), false, 1 + index] as const),
];

export default {
  ...tokens,
  ...cursor,
  ...cursors,
  ...find,
  ...font,
  ...history,
  ...keys,
  ...lines,
  ...links,
  ...banner,
  ...menu, ...message,
  ...layout,
  ...overlays,
  ...quick,
  ...ruler,
  ...scroll,
  ...styles,
  ...swatches,
  ...unusual,
  'clipped-diagonals': { call: (...values: number[]) => LcsDiff.prototype.ClipDiagonalBound(...values), inputs: diagonals },
  'compare-lines': { call: compare, inputs: [...both, ...alike, ...farApart, ...emptyBetween, ...manyLines, ...outOfTime, ['legacy', ...longLines, false, 0] as const] },
  'compare-texts': { call: compareTexts, inputs: [['', ''], ['', 'a'], ['', 'a\nb'], ['', 'a\nb\n'], ['', '\n'], ['a', ''], ['a\nb\n', '']] as [string, string][] },
};

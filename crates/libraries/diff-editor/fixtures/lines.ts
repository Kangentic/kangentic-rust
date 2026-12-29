// How monaco-editor wraps a line and draws it.
// First, because it hears each language register itself.
import './monaco-languages';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { EditorOptions } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';
// @ts-expect-error the same
import { LineDecoration } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewLayout/lineDecorations.js';
// @ts-expect-error the same
import { DomPosition, RenderLineInput, renderViewLine2 } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewLayout/viewLineRenderer.js';
// @ts-expect-error the same
import { MonospaceLineBreaksComputerFactory } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/monospaceLineBreaksComputer.js';
// @ts-expect-error the same
import { createModelLineProjection } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/modelLineProjection.js';
// @ts-expect-error the same
import { LineInjectedText } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/textModelEvents.js';
// @ts-expect-error the same
import { LineTokens } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/tokens/lineTokens.js';
// @ts-expect-error the same
import { containsRTL, isBasicASCII } from '../../../../node_modules/monaco-editor/esm/vs/base/common/strings.js';

/** Where a piece ends, and the number of its color. */
type Token = [end: number, color: number];
/** The character for a space, whether there is a narrow arrow, whether each blank is a span, and whether all characters have one width. */
type Signs = [dot: number, halfArrow: boolean, eachByItself: boolean, isMonospace?: boolean];
/** From, to, class, and monaco's number for the kind: 0 regular, 1 before, 2 after, 3 regular that changes the letter spacing. */
type Decoration = [start: number, end: number, className: string, kind: number];
/** The last is how wide it is, in ems, when its characters do not say it. */
type Injected = [offset: number, text: string, className: string, affectsLetterSpacing: boolean, widthInEm?: number];
interface Tokens { getCount(): number; getEndOffset(index: number): number; getForeground(index: number): number }

const metadataOf = (color: number) => (color << 15) | (2 << 24);
const lineTokens = (text: string, tokens: Token[]) => new LineTokens(new Uint32Array(tokens.flatMap(([end, color]) => [end, metadataOf(color)])), text, null);

/** The widths of the two characters monaco picks a dot from, so that it picks the given one. */
const dotWidths = (signs: Signs | null) => {
  if (!signs) return [7, 7];
  const width = signs[2] ? 6 : 7;
  return signs[0] === 0xB7 ? [width, 3] : [3, width];
};

function draw(text: string, tokens: Token[], decorations: Decoration[], indent: number, tabSize: number, startVisibleColumn: number, longest: number | null, showsControlCharacters: boolean, signs: Signs | null = null, keepsWords = false) {
  const isAscii = isBasicASCII(text);
  const inline = decorations.map(([start, end, className, kind]) => new LineDecoration(start + 1, end + 1, className, kind));
  const { html, characterMapping, containsForeignElements } = renderViewLine2(new RenderLineInput(
    signs?.[3] ?? true, signs?.[1] ?? true, text, false, isAscii, !isAscii && containsRTL(text), indent, lineTokens(text, tokens), inline, tabSize, startVisibleColumn, 7, ...dotWidths(signs), longest ?? -1, signs ? 'boundary' : 'none', showsControlCharacters, keepsWords, null, null, 14,
  ));
  const offsets = Array.from({ length: characterMapping.length }, (_, offset) => offset);
  const places = offsets.map((offset) => characterMapping.getDomPosition(offset + 1));
  // Every place in the first spans, and past their ends, asked back.
  const asked = offsets.length === 0 ? [] : [0, 1, 2].flatMap((part) => [0, 1, 2, 5, 9].map((character) => [part, character]));
  return {
    html,
    foreign: containsForeignElements,
    places: places.map(({ partIndex, charIndex }) => [partIndex, charIndex]),
    columns: offsets.map((offset) => characterMapping.getHorizontalOffset(offset + 1)),
    offsets: asked.map(([part, character]) => [part, character, characterMapping.getColumn(new DomPosition(part, character), 7) - 1]),
  };
}

const factory = new MonospaceLineBreaksComputerFactory(EditorOptions.wordWrapBreakBeforeCharacters.defaultValue, EditorOptions.wordWrapBreakAfterCharacters.defaultValue);

function wrap(text: string, tokens: Token[], injected: Injected[], tabSize: number, column: number | null, half: number, full: number) {
  const texts = injected.map(([offset, content, inlineClassName, inlineClassNameAffectsLetterSpacing, widthInEm]) => new LineInjectedText(0, 1, offset + 1, { content, inlineClassName, inlineClassNameAffectsLetterSpacing, widthInEm }, 0));
  const model = {
    getLineInjectedText: () => (texts.length > 0 ? texts : null),
    getLineContent: () => text,
    getValueInRange: ({ startColumn, endColumn }: { startColumn: number; endColumn: number }) => text.substring(startColumn - 1, endColumn - 1),
    tokenization: { getLineTokens: () => lineTokens(text, tokens) },
  };
  const computer = factory.createLineBreaksComputer(model, { typicalHalfwidthCharacterWidth: half, typicalFullwidthCharacterWidth: full, fontSize: 12 }, tabSize, column ?? -1, 1, 'normal', false, false);
  computer.addRequest(1, null);
  const [breaks] = computer.finalize();
  if (!breaks) return null;
  const projection = createModelLineProjection(breaks, true);
  const count = projection.getViewLineCount();
  const lines = Array.from({ length: count }, (_, index) => {
    const data = projection.getViewLineData(model, 1, index, 1);
    const shown = data.tokens as Tokens;
    return {
      text: data.content,
      tokens: Array.from({ length: shown.getCount() }, (_, token) => [shown.getEndOffset(token), shown.getForeground(token)]),
      firstColumn: data.minColumn,
      startVisibleColumn: data.startVisibleColumn,
      goesOn: data.continuesWithWrappedLine,
      decorations: ((data.inlineDecorations ?? []) as { range: { startColumn: number; endColumn: number }; inlineClassName: string; type: number }[])
        .map(({ range, inlineClassName, type }) => [range.startColumn - 1, range.endColumn - 1, inlineClassName, type]),
    };
  });
  const sides = [0, 1, 2];
  const position = ({ lineNumber, column }: { lineNumber: number; column: number }) => [lineNumber - 1, column - 1];
  return {
    lines,
    toLine: lines.map((line, index) => Array.from({ length: line.text.length + 1 }, (_, offset) => projection.getModelColumnOfViewPosition(index, offset + 1) - 1)),
    toShown: sides.map((side) => Array.from({ length: text.length + 1 }, (_, offset) => position(projection.getViewPositionOfModelPosition(1, offset + 1, side)))),
    settled: sides.map((side) => lines.map((line, index) => Array.from({ length: line.text.length + 1 }, (_, offset) => position(projection.normalizePosition(index, { lineNumber: index + 1, column: offset + 1 }, side))))),
    injected: lines.map((line, index) => Array.from({ length: line.text.length + 1 }, (_, offset) => projection.getInjectedTextAt(index, offset + 1) !== null)),
  };
}

const TEXTS = [
  '', ' ', 'a', '\t', '    ', 'const value = other(first, second);', '\tif (value) {', '  \t mixed\tindent and\ttabs', 'trailing   ', '\t\t',
  '<b class="a">x & y</b>', 'emoji \u{1F600} and \u{1F680}\u{1F680} end', '\u{1F600}', '日本語のテキスト、そして「括弧」です。', 'half ｱｲｳ and ＦＵＬＬ width', '한국어 텍스트',
  'שלום עולם', '  שלום "text" עולם;', 'const a = "العربية"; // نص', '\u{1E900}\u{1E901} adlam', 'nul \u0000 bell \u0007 del \u007f esc \u001b[0m', 'zero\u200bwidth \u200e mark \u202e over \u2066 iso \ufeff bom \u2028 line \u0085 next',
  'https://example.com/a/long/path/with/many/parts?query=value&other=value#fragment', 'a.b.c.d.e.f.g.h.i.j.k.l.m.n.o.p', 'word '.repeat(24), 'x'.repeat(130), `${' '.repeat(30)}deep indent, and then some text after it`,
  `  "${'a long string without a break in it'.replaceAll(' ', '_').repeat(3)}", next`, 'é ü ñ combining e\u0301', '([{first}, {second}]) + (third / fourth) % 5;', `text ${'日本'.repeat(30)} end`,
];

/** Pieces of 1 to 9 characters, none of them ending inside a pair. */
function tokensFor(seed: number, text: string): Token[] {
  if (text.length === 0) return [[0, 1]];
  const next = counter(seed);
  const tokens: Token[] = [];
  let end = 0;
  while (end < text.length) {
    end = Math.min(text.length, end + 1 + next(9));
    if (end < text.length && /[\uDC00-\uDFFF]/.test(text[end])) end++;
    tokens.push([end, 1 + next(20)]);
  }
  return tokens;
}

function decorationsFor(seed: number, text: string, count: number): Decoration[] {
  const next = counter(seed);
  return Array.from({ length: count }, (_, index) => {
    const start = next(text.length + 1);
    const kind = next(4);
    const length = kind === 1 || kind === 2 ? 0 : next(12);
    return [start, Math.min(text.length, start + length), `class-${index % 3}`, kind];
  }).filter(([start, end, , kind]) => kind === 1 || kind === 2 || start < end);
}

const drawn = TEXTS.flatMap((text, index) => [
  [text, tokensFor(index, text), [], 0, 4, 0, 10000, true],
  [text, [[text.length, 3]], [], 0, 2, 0, null, false],
  ...[1, 2, 3, 5, 9].map((count) => [text, tokensFor(index + count, text), decorationsFor(index * 31 + count, text, count), 0, 4, 0, 10000, true]),
  [text, tokensFor(index + 40, text), decorationsFor(index * 7, text, 2), 0, 4, 0, 10000, true, [0xB7, true, false]],
  [text, tokensFor(index + 50, text), decorationsFor(index * 9, text, 1), 0, 2, 0, 10000, true, [0x2E31, false, true]],
  ...(text.length > 6 ? [[text, tokensFor(index, text), decorationsFor(index, text, 2), 4, 4, 30, 10000, true]] : []),
]) as Parameters<typeof draw>[];

// As a line that stays at the top is drawn: only cut after a space.
drawn.push(...['word '.repeat(24), 'x'.repeat(130), `${'a '.repeat(30)}${'x'.repeat(80)}`, `${'x'.repeat(60)} ${'y'.repeat(70)} z`, `${'x'.repeat(60)} `].map((text) => [text, [[text.length, 3]], [], 0, 4, 0, 500, true, null, true] as Parameters<typeof draw>));

// In a font whose characters have many widths.
drawn.push(...[...TEXTS, '      six\t\tand   \t', '          ', '\t \t  \t', '日   本 \t語      '].flatMap((text, index) => [
  [text, tokensFor(index, text), [], 0, 4, 0, 10000, true, [0xB7, false, false, false]],
  [text, tokensFor(index + 3, text), decorationsFor(index * 5, text, 3), 0, 2, 0, 10000, true, [0x2E31, true, false, false]],
  [text, tokensFor(index + 60, text), decorationsFor(index * 11, text, 2).filter(([, , , kind]) => kind === 0), 0, 3, 1, 10000, true, [0xB7, false, true, false]],
]) as Parameters<typeof draw>[]);

/** A line too long to be drawn whole: `start`, and that many more characters. */
const drawStart = (start: string, more: number) => draw(start + 'x'.repeat(more), [[start.length + more, 2]], [], 0, 4, 0, start.length, true).html;

const FONTS = [[6.58984375, 12], [7, 14]] as const;
const injections: Injected[][] = [
  [], [[0, 'a1b2c3d  Some Author', 'blame-gutter-annotation', false]], [[0, 'left', 'one', false], [0, '\u00a0', 'two', true], [3, '\u00a0', 'two', true]], [[1, 'a longer text with many words in it', 'one', false], [9, 'x', 'two', false]],
  [[0, '\u00a0', 'swatch', true, 1.2], [1, '\u00a0', 'swatch', true, 1.2], [12, '\u00a0', 'swatch', true, 1.2]],
];
const wrapped = TEXTS.flatMap((text, index) => injections.flatMap((injected, which) => {
  const fitting = injected.filter(([offset]) => offset <= text.length);
  const [half, full] = FONTS[index % 2];
  return [null, 20, 41, 100].filter((column) => which < 2 || column !== 100).map((column) => [text, tokensFor(index, text), fitting, index % 3 === 0 ? 2 : 4, column, half, full]);
})) as Parameters<typeof wrap>[];

function colorize(text: string, id: string): Promise<string> {
  monaco.editor.setTheme('vs-dark');
  return monaco.editor.colorize(text, id, {});
}
const fences = [
  ['const a = "b"; // c\r\n\tif (a) {\n\n}', 'typescript'], ['{ "a": [1, true] }', 'json'], ['text <b>\n\ttext', 'unknown'], ['\ufeffa: b\n- c # d', 'yaml'], ['', 'css'], ['a\rb', 'plaintext'],
  ['x = "日本 \u{1F600} שלום"', 'python'], [`${'word '.repeat(30)}\n${'x'.repeat(120)}`, 'markdown'], ['{ a', 'clojure'],
  ['a\r', 'plaintext'], ['a\n', 'plaintext'], ['a\r\r\nb', 'plaintext'], ['a\r\n', 'plaintext'],
];

export default {
  'drawn-lines': { call: draw, inputs: drawn },
  'cut-lines': { call: drawStart, inputs: [1, 1023, 1024, 1500, 1075, 3000, 1024 * 1024 - 1, 1024 * 1024 * 2 + 60000].map((more) => ['ab c', more] as const) },
  'wrapped-lines': { call: wrap, inputs: wrapped },
  'colored-fences': { call: colorize, inputs: fences },
};

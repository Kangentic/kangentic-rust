import {
  applyTextareaEdit, continueListOnEnter, indentListSelection, isSingleLineAbsoluteUrl, linkFromPastedUrl, linkSelection, shouldConvertPastedHtml, toggleWrap,
  type MarkdownEdit,
} from '../../../../../../src/renderer/utils/markdown-editing';
import { randomTexts, seeded } from '../../../../../libraries/markdown/fixtures/record/random';

const lists = [
  ['- a', 3], ['* a', 3], ['1. a', 4], ['1) a', 4], ['- [x] a', 7], ['  - a', 5], ['- hello world', 7], ['- ', 2], ['1. ', 3], ['-    ', 1], ['text', 4], ['-text', 5],
  ['first\n- second', 14], ['\n- a', 0], ['\n- a', 1], ['99999999999999999999999. a', 26], ['007. a', 6], ['- [ ]a', 6], ['- 😀 b', 3], ['+\ta', 3], ['\u00a0- a', 4], ['', 0],
];
const pieces = ['- ', '* ', '1. ', '12) ', '  ', ' ', '\n', '\n', 'a', 'word', '[ ] ', '[x] ', '😀', '**', '_', '\t', '+'];
const random = seeded(41);
const ranges = randomTexts(42, 150, 14, ({ pick }) => pick(pieces)).map((text) => {
  const ends = [random.below(text.length + 1), random.below(text.length + 1)].sort((left, right) => left - right);
  return [text, ends[0], ends[1]] as [string, number, number];
});
const written: [string, number, number][] = [
  ['- item', 2, 2], ['  - item', 8, 8], [' - item', 7, 7], ['- one\n- two\n- three', 0, 19], ['- one\n\n- two', 0, 12], ['\n- a\n- b', 0, 8], ['\n  - a', 0, 6],
  ['**hello** world', 2, 7], ['hello world', 0, 5], ['hello world', 5, 5], ['see docs', 4, 8], ['', 0, 0],
];
const urls = ['https://example.com/path', '  https://example.com  \n', 'see https://a.example', 'example.com', '  ', 'a:b', 'x+1.-://y', 'HTTPS://A', 'https://', '1a://b', '\u212a://x', 'a://b\u00a0c'];
const html = [
  '<p>See <a href="x">d</a></p>', '<h2>T</h2>', '<h7>', '<table>', '<div><span>x</span></div>', '<P><A HREF>', '<article>', '<button>', '<input>', '<iframe>', '<b>', '<b\u00e9>', '<li\n>',
  '<EM>', '</a>', '<\u017ftrong>', '',
];

/** Every call the edit makes, with a text area whose own commands work or not. */
function applyEdit(value: string, edit: MarkdownEdit, commandsWork: boolean): string[] {
  const calls: string[] = [];
  const globals = globalThis as unknown as Record<string, unknown>;
  const saved = { document: globals.document, requestAnimationFrame: globals.requestAnimationFrame };
  globals.document = { execCommand: (name: string, _show?: boolean, text?: string) => { calls.push(text === undefined ? name : `${name} ${text}`); return commandsWork; } };
  globals.requestAnimationFrame = (callback: () => void) => { calls.push('frame'); callback(); return 1; };
  const textarea = { value, focus: () => calls.push('focus'), setSelectionRange: (start: number, end: number) => calls.push(`select ${start} ${end}`) };
  try {
    applyTextareaEdit(textarea as unknown as HTMLTextAreaElement, edit, (next) => calls.push(`change ${next}`));
  } finally {
    Object.assign(globals, saved);
  }
  return calls;
}
const edits: MarkdownEdit[] = [
  { replaceStart: 1, replaceEnd: 3, insert: 'new', selectionStart: 4, selectionEnd: 4 }, { replaceStart: 1, replaceEnd: 3, insert: '', selectionStart: 1, selectionEnd: 1 },
  { replaceStart: 2, replaceEnd: 2, insert: '', selectionStart: 0, selectionEnd: 2 }, { replaceStart: 2, replaceEnd: 2, insert: 'x', selectionStart: 3, selectionEnd: 3 },
];

export default {
  'continue-list-on-enter': { call: continueListOnEnter, inputs: [...lists, ...ranges.map(([text, start]) => [text, start])] },
  'indent-list-selection': {
    call: (value: string, start: number, end: number, outdent: boolean) => indentListSelection(value, start, end, { outdent }),
    inputs: [...written, ...ranges].flatMap((range) => [[...range, false], [...range, true]]),
  },
  'toggle-wrap': { call: toggleWrap, inputs: [...written, ...ranges].flatMap((range) => [[...range, '**'], [...range, '_']]) },
  'link-selection': { call: linkSelection, inputs: written },
  'is-single-line-absolute-url': { call: isSingleLineAbsoluteUrl, inputs: urls.map((url) => [url]) },
  'link-from-pasted-url': { call: linkFromPastedUrl, inputs: [['read the docs', 9, 13, ' https://a.example '], ['docs', 1, 1, 'https://a.example'], ['docs', 0, 4, 'not a url']] },
  'should-convert-pasted-html': { call: shouldConvertPastedHtml, inputs: html.map((text) => [text]) },
  'apply-textarea-edit': { call: applyEdit, inputs: edits.flatMap((edit) => [['a😀cd', edit, true], ['a😀cd', edit, false]]) },
};

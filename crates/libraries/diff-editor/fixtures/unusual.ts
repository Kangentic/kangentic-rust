// The characters monaco-editor frames because they look like others or cannot be seen, and what it says of each.
import './monaco-languages';
import { counter } from './samples';
import { modelOf } from './layout';
import { open } from './tokens';
// @ts-expect-error monaco has no types for its own modules
import { AmbiguousCharacters, InvisibleCharacters } from '../../../../node_modules/monaco-editor/esm/vs/base/common/strings.js';
// @ts-expect-error the same
import { UnicodeTextModelHighlighter } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/services/unicodeTextModelHighlighter.js';
// @ts-expect-error the same
import { isModelDecorationInComment, isModelDecorationInString } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewModel/viewModelDecoration.js';
// @ts-expect-error the same
import { UnicodeHighlighterHoverParticipant } from '../../../../node_modules/monaco-editor/esm/vs/editor/contrib/unicodeHighlighter/browser/unicodeHighlighter.js';

interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }

/** `UnicodeHighlighter._updateHighlighter`: `en` is the language of monaco itself. */
const optionsFor = (locale: string) => ({
  nonBasicASCII: false, ambiguousCharacters: true, invisibleCharacters: true, includeComments: false, includeStrings: true, allowedCodePoints: [], allowedLocales: [locale, 'en'],
});

const characters = () => ({ alike: AmbiguousCharacters.ambiguousCharacterData.value, invisible: [...InvisibleCharacters.getData()] });

/** None at all when there are too many of them. */
function rangesIn(text: string, locale: string): PlainRange[] {
  // A text model leaves out the mark at the start.
  const lines = text.replace(/^\uFEFF/, '').split('\n');
  const model = { getLineCount: () => lines.length, getLineContent: (line: number) => lines[line - 1] };
  const { ranges, hasMore } = UnicodeTextModelHighlighter.computeUnicodeHighlights(model, optionsFor(locale));
  return hasMore ? [] : ranges;
}

const found = (text: string, locale: string) => rangesIn(text, locale).map((range) => [range.startLineNumber, range.startColumn, range.endColumn]);

/** What is told of each that is shown, as the Markdown its button copies. */
async function told(text: string, language: string, locale: string) {
  if (language !== 'plaintext') await open(language);
  const model = modelOf(text, language);
  model.tokenization.forceTokenization(model.getLineCount());
  const ranges = rangesIn(text, locale).filter((range) => !isModelDecorationInComment(model, { range }));
  const highlighter = {
    getDecorationInfo: (decoration: { range: PlainRange }) => ({
      reason: UnicodeTextModelHighlighter.computeUnicodeHighlightReason(model.getValueInRange(decoration.range), optionsFor(locale)),
      inComment: isModelDecorationInComment(model, decoration),
      inString: isModelDecorationInString(model, decoration),
    }),
  };
  const participant = new UnicodeHighlighterHoverParticipant({ hasModel: () => true, getModel: () => model, getContribution: () => highlighter }, null);
  const answers = ranges.map((range) => {
    const [message] = participant.computeSync({ type: 1 }, [{ range }]);
    return [range.startLineNumber, range.startColumn, range.endColumn, message.contents[0].value];
  });
  return answers;
}

const LINES = `const \u0430b = 1; let \u0430\u200B = '\u0430'; // \u0430 \u200b x
z\u200Bero \u200B \u043A\u043E\u043D\u0441\u0442 a\u043A\u043E\u043D c\u043Eonst \u041A \u0430
\u4E2D\u6587\uFF0C\u4E2D\uFF1A a\uFF0Cb\uFF1B\u201Cq\u201D \u2018s\u2019 \u2013 \u2014 \u2026 \u00A0 \u3000 \u00B4 \u00D7
\u{1D41A}bc \u{1D41A} \u{1F600} \u{E0041}x \u{1D41A}
1.5\u0430b x.5e\u0430 x.5\u200b y1.5\u0430 -2.5a\u0430b .a\u0430
a\u000Bb\u000C\u007F\u000B \u00ADsoft\u00ADhyphen \uFEFFmark \u2028x\u2029
\u0391\u0392\u0393 \u0391bc \u0393a \u03BF\u03B9 \u0435 \u0435\u0436 \u0436 \u0436\u200B caf\u00E9\u0430 \u00E9\u0430 \u00E9
\u0430-\u0436_\u0430 \u0436.\u0430 (\u0430) "\u0436\u0430" \u01C3 \uFF01 \u{1F5E8} \u{118D8}\u{118D8}x`;
const LONG = ['x'.repeat(480) + '\u0436' + 'y'.repeat(30) + '\u0430' + '\u0436'.repeat(600) + '\u0430' + '\u0436'.repeat(499) + '\u0430z', `${'\u0436'.repeat(700)}\u0430${'\u0436'.repeat(700)} a`].join('\n');
const PIECES = ['a', 'b', '1', '.', '5', '-', ' ', '_', '(', '\u0430', '\u0436', '\u200B', '\u00E9', '\uFF0C', '\u{1D41A}', '\u{1F600}', '\t', '\u2000', '\uFEFF', "'"];
const mixed = (seed: number) => {
  const next = counter(seed);
  return Array.from({ length: 6 }, () => Array.from({ length: next(24) }, () => PIECES[next(PIECES.length)]).join('')).join('\n');
};
const LOCALES = ['en-US', 'ru', 'de', 'de-DE', 'ja', 'zh-hans', 'zh-Hans', 'pt-BR', '_common', 'qps-ploc', ''];

const TOLD: [string, string][] = [
  ['const \u0430 = "\u0430\u200B"; // \u0430\u200B\nlet b\u0430; /* \u0430 */ /*\u0430*/x /*x\u0430\n\u0430b\n*/ \u0430b `\u0430${\u0430b}`\n`${x}\u0430` + `\u0430${x}`\n// \u0430', 'typescript'],
  ['a { content: "\u0430"; /* \u0430 */ } \uFF1Bb { }', 'css'],
  ['# \u0430\nprint("\u0430", \'a\uFF07\') # \u200B', 'python'],
  ['\u0430 \u200B b\u2019 \u{1D41A}bc \u{E0041}x \u2028 \u01C3 \uFF0C \u037E', 'plaintext'],
];

export default {
  'unusual-characters': { call: characters, inputs: [[] as const] },
  unusual: {
    call: found,
    inputs: [
      ...LOCALES.map((locale) => [LINES, locale] as const), [LONG, 'en-US'] as const, ['', 'en-US'] as const, ['x.5\u00E9\u0430b .5\u0436\u200Bx x.5a\u00E9\u0430', 'en-US'] as const, ['a\u0430 '.repeat(1000), 'en-US'] as const, ['a\u0430 '.repeat(1001), 'en-US'] as const,
      ...Array.from({ length: 60 }, (_, index) => [mixed(index + 1), index % 3 === 0 ? 'ru' : 'en-US'] as const),
    ],
  },
  'unusual-told': { call: told, inputs: [...TOLD.map(([text, language]) => [text, language, 'en-US'] as const), [TOLD[3][0], 'plaintext', 'ja'] as const] },
};

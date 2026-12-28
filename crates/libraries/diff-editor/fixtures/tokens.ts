// The languages of monaco-editor, and how it colors them.
import { configurationOf, grammarLanguages, grammarOf, settingsOf } from './monaco-languages';
import { samplesFor } from './samples';
// Every language registers itself while this loads.
// @ts-expect-error monaco has no types for its own modules
import * as monaco from '../../../../node_modules/monaco-editor/esm/vs/editor/editor.main.js';
// @ts-expect-error the same
import { TokenizationRegistry } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/languages.js';
// @ts-expect-error the same
import { ILanguageService } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/languages/language.js';
// @ts-expect-error the same
import { StandaloneServices } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error the same
import { BracketPairsTree } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/model/bracketPairsTextModelPart/bracketPairsTree/bracketPairsTree.js';
// @ts-expect-error the same
import { vs, vs_dark } from '../../../../node_modules/monaco-editor/esm/vs/editor/standalone/common/themes.js';
// @ts-expect-error the same
import { TokenTheme } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/languages/supports/tokenization.js';

interface PlainToken { offset: number; type: string; language: string }
interface Tokenizer {
  getInitialState(): unknown;
  tokenize(line: string, hasEndOfLine: boolean, state: unknown): { tokens: PlainToken[]; endState: unknown };
  tokenizeEncoded(line: string, hasEndOfLine: boolean, state: unknown): { tokens: Uint32Array; endState: unknown };
  getLoadStatus?(): { loaded: boolean; promise?: Promise<void> };
}
interface Languages { requestRichLanguageFeatures(id: string): void; isRegisteredLanguageId(id: string): boolean }
type Theme = 'vs' | 'vs-dark';

const languageService = () => StandaloneServices.get(ILanguageService) as Languages;

/** Opens a file of a language, as a text model does. JSON has no tokens before that. */
export async function open(id: string): Promise<Tokenizer> {
  languageService().requestRichLanguageFeatures(id);
  while (!(TokenizationRegistry.get(id) ?? await TokenizationRegistry.getOrCreate(id))) await new Promise((resolve) => setTimeout(resolve, 5));
  return TokenizationRegistry.get(id) as Tokenizer;
}

/** What a tokenizer makes of a text, once the languages in it have loaded too. A line it throws on leaves the state as it was. */
async function eachLine<Result>(tokenizer: Tokenizer, lines: string[], read: (line: string, state: unknown) => { found: Result; endState: unknown }): Promise<(Result | 'stuck')[]> {
  for (;;) {
    let state = tokenizer.getInitialState();
    const found = lines.map((line) => {
      try {
        const result = read(line, state);
        state = result.endState;
        return result.found;
      } catch {
        return 'stuck' as const;
      }
    });
    const status = tokenizer.getLoadStatus?.();
    if (!status || status.loaded) return found;
    await status.promise;
  }
}

/** `0:keyword.ts 5: 6:identifier.ts`, with the language after an @ where it is another than the text's. */
function written(id: string, tokens: PlainToken[]): string {
  const known = (language: string) => (languageService().isRegisteredLanguageId(language) ? language : '');
  return tokens.map(({ offset, type, language }) => `${offset}:${type}${language === id ? '' : `@${known(language)}`}`).join(' ');
}

/** Each line of a text with its tokens. `scripts/port-trials/token-files.mjs` asks for whole files. */
export async function tokensOf(id: string, lines: string[]): Promise<[string, string][]> {
  const tokenizer = await open(id);
  const found = await eachLine(tokenizer, lines, (line, state) => {
    const { tokens, endState } = tokenizer.tokenize(line, true, state);
    return { found: written(id, tokens), endState };
  });
  return lines.map((line, index) => [line, found[index]]);
}

async function samplesOf(id: string): Promise<[string, string][][]> {
  const grammar = id === 'json' ? null : await grammarOf(id);
  const texts = [];
  for (const lines of samplesFor(id, grammar)) texts.push(await tokensOf(id, lines));
  return texts;
}

/** A line's tokens as an editor gets them, without the number of their language. */
async function encodedTokens(theme: Theme, id: string, text: string): Promise<unknown> {
  await open('json');
  const tokenizer = await open(id);
  monaco.editor.setTheme(theme);
  return eachLine(tokenizer, text.split('\n'), (line, state) => {
    const { tokens, endState } = tokenizer.tokenizeEncoded(line, true, state);
    return { found: Array.from(tokens, (value, index) => (index % 2 === 0 ? value : value >>> 8)), endState };
  });
}

interface PlainRange { startLineNumber: number; startColumn: number; endLineNumber: number; endColumn: number }
interface Bracket { range: PlainRange; nestingLevel: number; isInvalid: boolean }
interface BracketPair { openingBracketRange: PlainRange; closingBracketRange?: PlainRange }

/** The brackets of a text, once every line has its colors. */
export function bracketTreeOf(model: { tokenization: { resetTokenization(): void; forceTokenization(line: number): void }; getLineCount(): number }) {
  model.tokenization.resetTokenization();
  model.tokenization.forceTokenization(model.getLineCount());
  const tree = new BracketPairsTree(model, settingsOf);
  tree.initialAstWithoutTokens = undefined;
  tree.queuedTextEdits = [];
  tree.astWithTokens = tree.parseDocumentFromTextBuffer([], undefined, false);
  return tree;
}

/** The brackets of each text that get a color, and those that belong together. */
async function bracketsOf(id: string, texts: string[]): Promise<unknown> {
  await open('json');
  if (id !== 'plaintext') await eachLine(await open(id), texts.join('\n').split('\n'), (_line, state) => ({ found: null, endState: state }));
  return texts.map((text) => {
    const model = monaco.editor.createModel(text, id);
    const tree = bracketTreeOf(model);
    const whole = model.getFullModelRange();
    const place = (range: PlainRange) => [range.startLineNumber, range.startColumn, range.endColumn];
    return {
      colored: (tree.getBracketsInRange(whole, true).toArray() as Bracket[]).map(({ range, nestingLevel, isInvalid }) => [...place(range), isInvalid ? null : nestingLevel]),
      pairs: (tree.getBracketPairsInRange(whole, false).toArray() as BracketPair[]).map((pair) => [place(pair.openingBracketRange), pair.closingBracketRange ? place(pair.closingBracketRange) : null]),
    };
  });
}

/** What a theme makes of each kind of token, and its colors by their number. */
function themeAnswers(theme: Theme, kinds: string[]) {
  const tokenTheme = TokenTheme.createFromRawTokenTheme((theme === 'vs' ? vs : vs_dark).rules, []);
  return { colors: tokenTheme.getColorMap().slice(1).map(String), metadata: kinds.map((kind) => tokenTheme.match(0, kind) >>> 8) };
}

/** Each kind of token the themes name, alone and with an ending, and some they do not name. */
const kinds = [
  ...new Set([...vs.rules, ...vs_dark.rules].flatMap(({ token }: { token: string }) => [token, `${token}.name`, `${token}.sql`, token.split('.')[0]])),
  'source', 'my-comment.x', 'regex.ts', 'x.regexp', 'doc-string', 'commented', 'stringy', 'comment.doc.ts', 'white', '.ts',
] as string[];

const encoded = [
  ['html', '<p class="a">text</p><script>let a = "b"; // c</script><b>x</b>\n<style>a { b: c }</style>\n<script>\nlet a = 1;\n</script>'],
  ['markdown', '# a `b`\n```json\n{ "a": [1, true] }\n```\n```unknown\nx\n```\n**b** *c*'],
  ['typescript', 'const a = /x/g; // b\n\nif (a) { `c ${d} e` }'],
  ['html', '<script type="text/javascript">let a = "b";</script>\n<style type="text/css">a { b: c }</style>\n<script type="text/x">let a</script>'],
  ['json', '{\n  "a": "b", "c": 1 /* d\n  e */ }'],
  ['pug', 'a\n  #b.c text'], ['php', '<?php $a = 1; ?>'], ['sql', "SELECT COUNT(a) FROM b WHERE c = 'd'"], ['css', 'a { b: 1px #fff }'], ['xml', '<?xml a="b"?><c/>'],
];

const nested = [
  ['typescript', ['{[(', ')]}', '{ ( ] ) }', '((a)) [b] {c} }} ]', 'if (a) { // }\n  b["}"] = `${c({})}`;\n}\n)', `${'('.repeat(160)}a${')'.repeat(155)}`, 'a<b>(c)']],
  ['html', ['<div class="a"><b>x</b></div>\n<script>\n  if (a) { b([1]); }\n</script>\n<!-- (a) -->', '<a {(}>)']],
  ['vb', ['Class A\n  Sub B()\n    If c Then\n    End If\n  End Sub\nEnd Class\n', 'classes class END CLASS']],
  ['sb', ['If (a) Then\nEndIf\nif endif']],
  ['json', ['{ "a": [1, { "b": "}" }], "c": ] }']],
  ['markdown', ['a (b) [c](d)\n```json\n{ "a": [1] }\n```\n{']],
  ['plaintext', ['a (b [c] {d})']],
  ['cpp', ['std::vector<int> a; if (a < b) { c[0] >> 1; }', '#if A(\n{\n#endif\n}']],
  ['twig', ['{% if a %}{{ b(c) }}{% endif %}<p>{# d #}</p>']],
] as const;

/** A line of `start` and many more characters, and the line after it. A line of 20,000 is not read. */
const longLine = async (id: string, start: string, more: string, count: number) => (await tokensOf(id, [start + more.repeat(count), 'const b = 1;'])).map(([, tokens]) => tokens);
const long = [
  ['typescript', '', 'a', 19999], ['typescript', '', 'a', 20000], ['typescript', '/*', 'a', 19997], ['typescript', '/*', 'a', 19998], ['typescript', '/*', '\u00e9', 15000], ['typescript', 'let \u65e5', '\u65e5', 19994], ['json', '"', 'a', 25000],
] as const;

const registered = () => monaco.languages.getLanguages().map(({ id, aliases = null, extensions = null, mimetypes = null }: Record<string, unknown>) => ({ id, aliases, extensions, mimetypes }));

export default {
  // Before any JSON file was opened, so it stays first.
  'tokens-without-json': { call: tokensOf, inputs: [['markdown', ['```json', '{ "a": 1 }', '```', 'text']]] },
  'fence-without-json': { call: (text: string) => {
    monaco.editor.setTheme('vs-dark');
    return monaco.editor.colorize(text, 'json', {});
  }, inputs: [['{ "a": [1, true] }']] },
  languages: { call: registered, inputs: [[]] },
  'token-themes': { call: () => ({ vs: vs.rules, 'vs-dark': vs_dark.rules }), inputs: [[]] },
  grammars: { call: async (id: string) => {
    if (id === 'json') await open(id);
    return { grammar: await grammarOf(id) ?? null, configuration: await configurationOf(id) };
  }, inputs: [...grammarLanguages(), 'plaintext', 'json'].map((id) => [id]) },
  'token-colors': { call: themeAnswers, inputs: [['vs', kinds], ['vs-dark', kinds]] },
  tokens: { call: samplesOf, inputs: ['json', ...grammarLanguages()].map((id) => [id]) },
  'long-lines': { call: longLine, inputs: long },
  brackets: { call: bracketsOf, inputs: nested },
  'encoded-tokens': { call: encodedTokens, inputs: (['vs', 'vs-dark'] as const).flatMap((theme) => encoded.map(([id, text]) => [theme, id, text] as const)) },
};

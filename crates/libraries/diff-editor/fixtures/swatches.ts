// The colors monaco-editor puts a small square before.
import './monaco-languages';
import { samplesFor } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { Color, RGBA } from '../../../../node_modules/monaco-editor/esm/vs/base/common/color.js';
// @ts-expect-error the same
import { computeDefaultDocumentColors } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/languages/defaultDocumentColorsComputer.js';
// @ts-expect-error the same
import { getCSSLanguageService, getLESSLanguageService, getSCSSLanguageService } from '../../../../node_modules/monaco-editor/esm/external/vscode-css-languageservice/lib/esm/cssLanguageService.js';
// @ts-expect-error the same
import { TextDocument } from '../../../../node_modules/monaco-editor/esm/external/vscode-languageserver-textdocument/lib/esm/main.js';

interface Found { color: { red: number; green: number; blue: number; alpha: number }; line: number; column: number }

const SERVICES: Record<string, () => { parseStylesheet(document: unknown): unknown; findDocumentColors(document: unknown, sheet: unknown): { color: Found['color']; range: { start: { line: number; character: number } } }[] }> = {
  css: getCSSLanguageService, scss: getSCSSLanguageService, less: getLESSLanguageService,
};

function inStyles(text: string, language: string): Found[] {
  const service = SERVICES[language]();
  const document = TextDocument.create('file:///a', language, 1, text);
  return service.findDocumentColors(document, service.parseStylesheet(document)).map(({ color, range }) => ({ color, line: range.start.line + 1, column: range.start.character + 1 }));
}

function inAnyText(text: string): Found[] {
  const lines = text.split('\n');
  // What a text model in monaco's worker does.
  const model = {
    getValue: () => text,
    positionAt: (offset: number) => ({ lineNumber: Math.floor(offset / 1e6) + 1, column: (offset % 1e6) + 1 }),
    findMatches: (regex: RegExp) => lines.flatMap((line, index) => [...line.matchAll(regex)].map((match) => Object.assign(match, { index: match.index + index * 1e6 }))),
  };
  return computeDefaultDocumentColors(model).map(({ color, range }: { color: Found['color']; range: { startLineNumber: number; startColumn: number } }) => ({ color, line: range.startLineNumber, column: range.startColumn }));
}

/** `updateColorDecorators`, which stops at 500 */
function swatches(text: string, language: string) {
  const found = language in SERVICES ? inStyles(text, language) : inAnyText(text);
  return found.sort((first, second) => first.line - second.line || first.column - second.column).slice(0, 500).map(({ color, line, column }) => {
    const { r, g, b, a } = new RGBA(Math.round(color.red * 255), Math.round(color.green * 255), Math.round(color.blue * 255), color.alpha);
    void Color;
    return [line, column, `rgba(${r}, ${g}, ${b}, ${a})`];
  });
}

const PLAIN = `#fff "#ff3b3b" '#12345678' #1234 #12345 x#fff (#fff) #fff; "#abc", #ABCDEF) #ggg
const color = 'rgb(1, 2, 3)'; rgba(1,2,3,.5) rgba(255 0 0 / 0.25) rgb(255 0 0) rgb(256, 0, 0) rgb(1, 2) xrgb(1, 2, 3)
hsl(120, 50%, 50%) hsla(360, 100%, 25.5%, 0.3) hsl(12.7 33.3% 66.6%) hsl(200, 0%, 40%) hsla(253 100% 50% / 1.) hsl(400, 1%, 1%)
日本 #0f0 \u{1F600} #00f rgb(1,\t2,\t3) RGB(1, 2, 3)
#fff`;
const STYLES = `
:root { --a: #fff; --b: red; --c: { color: blue }; }
a, #abc, #fff.red:hover, [data-a=red] { color: Red; background: url(red.png) #12345678 no-repeat, linear-gradient(to right, #fff 0%, rgba(1, 2, 3, .5) 50%, transparent); }
.b { color: rgb(10%, 20%, 30%); border: 1px solid rgb(1 2 3 / 50%); outline-color: hsl(120deg 50% 50%); fill: hwb(0.5turn 10% 20%); stroke: hwb(10 60% 60%); color: rgb(var(--a), 1, 2); color: rgb(300, 1, 1) }
.c { color: hsla(1.5rad, 10%, 20%, 1); color: hsl(100grad, 100%, 50%); color: hsl(-30, 100%, 50%); color: RGB(1, 2, 3); color: rgb(calc(1 + 2), 3, 4); font-family: Red, "blue"; content: "red" }
@media (color: red) { .d { color: none; color: currentColor; /* red */ color: tan !important; } }
@import "red"; @keyframes red { from { color: #abc } 50% { color: #ABCD } to { color: black } }
.e:hover { transition: color .2s red; color: darken(red, 10%); color: color-mix(in srgb, red 50%, #00f); grid-area: tan / linen }
.f { color: rgb(1,2,3
); color: gray\\; }
.g { color: gold`;
const SCSS = `${STYLES} }
$a: #123; $map: (red: blue, key: tan, "k": #abc); // red #fff
.h { @include mix(red, $b: #fff); color: if($a == red, blue, tan); &.red { color: lighten($color: tan, $amount: 1%); } font: { color: red; } #{red} { color: #{tan}; } width: 1px-2px }
@mixin mix($x: red) { color: $x } @function f() { @return tan; } @if $a == red { .i { color: tan } } @each $n in red, blue { .j { color: $n } }`;
const LESS = `${STYLES} }
@a: #123; @b: red; // red
.mix(@x: red) when (default()) { color: fade(@x, 50%) } .h { .mix(#fff; 1); .mix(red); .other; color: ~"red"; @c: tan; color: @@b; .@{a} { color: linen } }`;

const RULES = `@supports (color: red) and (not (background: #abc)) { .a { color: tan } }
@supports not(color: rgb(1, 2, 3)) { .b { color: blue } }
@supports selector(red > a) or (display: grid) { .red { color: linen } }`;
/** Conditions somebody is still writing. The service then skips the colors of the block, and the port does not, so it has none. */
const UNFINISHED = ['(): red', '(): red)', '((: red))', '(: red)', '(a:', '(a:)', '("a": red)', '(a: red', '(a: red) and (', 'not ()', '(--a: red)', '((a: red))', '(a : red)', '(1: red)'].map((condition) => `@supports ${condition} { .a { color: none } }`);
const MODULES = `@use "red" as tan with ($a: red, $b: #abc, $c: (blue: tan, key: linen)); @forward "blue" as red-* show tan;
@use 'red'; @forward "x" with ($a: rgb(1, 2, 3) !default);`;
/** More colors than are shown, some of them with others on their line. */
const MANY = Array.from({ length: 300 }, (_, index) => `a { color: #${String(index + 100)}; background: ${index % 2 ? 'red' : '#abc'} } /* \u65e5 */`).join('\n');
/** Hues between those of the other texts, grays, and calls of Less that lack their brackets. */
const HUES = [0, 30, 90, 150, 200, 210, 230, 270, 330].flatMap((hue) => [[60, 40], [60, 70], [0, 40], [0, 70]].map(([saturation, lightness]) => `a { color: hsl(${hue}, ${saturation}%, ${lightness}%) }`)).join('\n');
const CALLS = '.a { .b; #c; .d(red); #e(tan); word red; .f }\n.g;';
/** A color right after a comment, names that only look like one, and a semicolon within brackets. */
const CLOSE = 'a { color: /* a long comment */red; background: /*x*/#abc } a { font: .red; width: .tan x } b:red, a:not(#abc), c:tan { color: linen }';
const CLOSE_IN_LESS = '.a { #abc(tan); .tan(#fff); .b(1; red); .c(url(a); red); .d(url(a), 2; tan; 3) } @m: { color: red };';
const languages = ['css', 'scss', 'less', 'html', 'typescript', 'markdown'];
const inputs = [
  [PLAIN, 'typescript'], [STYLES, 'css'], [SCSS, 'scss'], [LESS, 'less'], ['', 'css'],
  [RULES, 'css'], [RULES, 'scss'], [RULES, 'less'], [MODULES, 'scss'], [MANY, 'css'], [MANY.replaceAll('red', '#f00'), 'typescript'], [MANY.replaceAll('\n', ' ').replaceAll('red', '#f00'), 'typescript'], ['\u8272rgb(1, 2, 3) \u8272#fff \u8272 #fff', 'typescript'],
  [CLOSE, 'css'], [CLOSE, 'less'], [CLOSE_IN_LESS, 'less'], [HUES, 'css'], [HUES, 'typescript'], [CALLS, 'less'],
  ...UNFINISHED.map((text) => [text, 'css']), ['@use "a" with', 'scss'], ['@use "a" with (', 'scss'],
  ...languages.flatMap((id) => samplesFor(id, null).slice(0, 1).map((lines) => [lines.join('\n'), id])),
] as [string, string][];

export default {
  swatches: { call: swatches, inputs },
};

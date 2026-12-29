// What monaco-editor reads from the widths of characters, on a page that knows only widths.
import './monaco-page';
import { counter } from './samples';
// @ts-expect-error monaco has no types for its own modules
import { FontMeasurementsImpl } from '../../../../node_modules/monaco-editor/esm/vs/editor/browser/config/fontMeasurements.js';
// @ts-expect-error the same
import { BareFontInfo, DEFAULT_LINUX_FONT_FAMILY, DEFAULT_MAC_FONT_FAMILY, DEFAULT_WINDOWS_FONT_FAMILY } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/config/fontInfo.js';
// @ts-expect-error the same
import { EditorFontLigatures } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/config/editorOptions.js';
// @ts-expect-error the same
import { RenderLineInput } from '../../../../node_modules/monaco-editor/esm/vs/editor/common/viewLayout/viewLineRenderer.js';

const bare = (fontFamily: string) => new BareFontInfo({
  pixelRatio: 1, fontFamily, fontWeight: 'normal', fontSize: 12, fontFeatureSettings: EditorFontLigatures.OFF, fontVariationSettings: 'normal', lineHeight: 18, letterSpacing: 0,
});

/** An element that is as wide as its text. What stands before a character is its look: `b` for bold, `i` for italic. */
class Measured {
  style: Record<string, string> = {};
  look = '';
  textContent = '';
  set innerText(text: string) { this.textContent = text; }
  appendChild(child: Measured) { child.look = this.style.fontWeight === 'bold' ? 'b' : this.style.fontStyle === 'italic' ? 'i' : ''; }
  remove() { this.textContent = ''; }
  constructor(private readonly usual: number, private readonly others: Record<string, number>) {}
  get offsetWidth() {
    const character = this.textContent[0] === '\u00a0' ? ' ' : this.textContent[0];
    return (this.others[this.look + character] ?? this.usual) * this.textContent.length;
  }
}

function read(usual: number, others: Record<string, number>) {
  const [create, body] = [document.createElement, document.body];
  const page = document as unknown as { createElement: unknown; body: unknown };
  page.createElement = (tag: string) => (tag === 'canvas' ? create.call(document, tag) : new Measured(usual, others));
  page.body = new Measured(0, {});
  try {
    const reader = new FontMeasurementsImpl();
    const font = reader.readFontInfo(window, bare('any'));
    reader.dispose();
    const line = new RenderLineInput(font.isMonospace, font.canUseHalfwidthRightwardsArrow, '', false, true, false, 0, null, [], 4, 0, font.spaceWidth, font.middotWidth, font.wsmiddotWidth, -1, 'boundary', true, false, null, null, 0);
    return {
      half: font.typicalHalfwidthCharacterWidth, full: font.typicalFullwidthCharacterWidth, space: font.spaceWidth, digit: font.maxDigitWidth, isMonospace: font.isMonospace,
      dot: line.renderSpaceCharCode, halfArrow: font.canUseHalfwidthRightwardsArrow, eachByItself: line.renderSpaceWidth !== line.spaceWidth,
    };
  } finally {
    Object.assign(page, { createElement: create, body });
  }
}

const CHARACTERS = ['n', '\uff4d', ' ', ...'0123456789', '\u2192', '\uffeb', '\u00b7', '\u2e31', ...[...'|/-_ilm%'].flatMap((character) => [character, `i${character}`, `b${character}`])];

const widths = [
  [7, {}], [6.58984375, { '\uff4d': 12 }], [0, {}], [1.5, {}], [2, {}], [2.0078125, {}],
  ...CHARACTERS.map((character) => [6, { [character]: 9 }]),
  ...CHARACTERS.map((character) => [6, { [character]: 1 }]),
  [6, { '\u2192': 6.00390625 }], [6, { '\u2192': 6.0078125 }], [6, { '\u2192': 5.99609375 }], [6, { '\u2192': 5.9921875 }],
  // Each of the two dots nearer to the space than the other.
  [6, { '\u00b7': 7, '\u2e31': 6 }], [6, { '\u00b7': 7, '\u2e31': 5 }], [6, { '\u00b7': 8, '\u2e31': 5 }], [6, { ' ': 3, '\u00b7': 3, '\u2e31': 5 }],
  [6, { '\u2192': 9, '\uffeb': 9 }], [6, { '\u2192': 9, '\uffeb': 9.5 }], [6, { ' ': 1, '\u00b7': 8 }], [1, { '\u00b7': 8, '\u2e31': 5 }],
  ...Array.from({ length: 40 }, (_, seed) => {
    const next = counter(seed + 1);
    return [5 + next(3), Object.fromEntries(Array.from({ length: 1 + next(6) }, () => [CHARACTERS[next(CHARACTERS.length)], next(20) / 2]))];
  }),
] as [number, Record<string, number>][];

const family = (name: string) => bare(name).getMassagedFontFamily();
const families = [DEFAULT_WINDOWS_FONT_FAMILY, DEFAULT_MAC_FONT_FAMILY, DEFAULT_LINUX_FONT_FAMILY, 'monospace', 'JetBrains Mono', 'A+B', '"Cascadia Mono", Consolas', "'One Name'", 'one, two', '0xProto', ''] as string[];
const familiesOf = (platform: 'win32' | 'darwin' | 'linux') => ({ call: family, inputs: families.map((name) => [name] as const), platform });

export default {
  'font-widths': { call: read, inputs: widths },
  'font-families-windows': familiesOf('win32'),
  'font-families-mac': familiesOf('darwin'),
  'font-families-linux': familiesOf('linux'),
};

// The colors of the original terminal: how it reads one, what it has with no theme, and what a program changes.
import { clearPage, page, wait } from './page';
import { Terminal } from '@xterm/xterm';
import { css } from '../../../../node_modules/@xterm/xterm/src/common/Color';
import { THEME } from './draw';
import { randomFrom } from './cases';

/** Forms xterm reads itself. It asks the browser about every other one, and there is none here. */
export const CSS_COLORS = ['#fff', '#F80', '#1234', '#ABCD', '#abcdef', '#ABCDEF80', '#00000000', '#010203', 'rgb(1,2,3)', 'rgb( 255 , 0 , 7 )', 'rgb(1, 2, 3, 0.5)', 'rgba(1, 2, 3)', 'rgba(58, 130, 246, 0.35)', 'rgba(1,2,3,1)', 'rgba(1,2,3,0)', 'rgba(200,100,50,.5)'];

/** The color as a number, and as the page writes it: with its last two digits only when something shows through. */
export function readCss(text: string): [number, string] {
  const color = css.toColor(text);
  const digits = color.css.slice(1).toLowerCase();
  return [color.rgba, `#${digits.length === 8 && digits.endsWith('ff') ? digits.slice(0, 6) : digits}`];
}

interface Color { rgba: number }
interface OriginalColors {
  foreground: Color; background: Color; cursor: Color; cursorAccent: Color; selectionBackgroundOpaque: Color; selectionInactiveBackgroundOpaque: Color;
  scrollbarSliderBackground: Color; scrollbarSliderHoverBackground: Color; scrollbarSliderActiveBackground: Color; ansi: Color[];
}

/** What a program is answered, and the colors it left. After the first look only the ones that changed. */
export function theme(hasTheme: boolean, pieces: string[]): object {
  clearPage();
  const terminal = new Terminal({ allowProposedApi: true, logLevel: 'off', ...(hasTheme && { theme: THEME }) });
  terminal.open(page.createElement('div') as unknown as HTMLElement);
  const replies: string[] = [];
  terminal.onData((data) => { replies.push(data); });
  const look = (): string[] => {
    const { colors } = (terminal as unknown as { _core: { _themeService: { colors: OriginalColors } } })._core._themeService;
    return [
      colors.foreground, colors.background, colors.cursor, colors.cursorAccent, colors.selectionBackgroundOpaque, colors.selectionInactiveBackgroundOpaque,
      colors.scrollbarSliderBackground, colors.scrollbarSliderHoverBackground, colors.scrollbarSliderActiveBackground, ...colors.ansi,
    ].map(({ rgba }) => (rgba >>> 0).toString(16).padStart(8, '0'));
  };
  const before = look();
  if (pieces.length === 0) return { colors: before };
  for (const piece of pieces) {
    terminal.write(piece);
    wait(20);
  }
  return { replies, changed: look().flatMap((color, index) => (color === before[index] ? [] : [`${index} ${color}`])) };
}

/** Colors set, asked for and put back in any order. */
export function randomColors(seed: number): Parameters<typeof theme> {
  const random = randomFrom(seed);
  const pick = <Item>(items: readonly Item[]): Item => items[random(items.length)];
  const spec = (): string => pick(['?', '?', 'rgb:12/34/56', '#abc', '#010203', 'rgb:ffff/0000/8000', 'red', '']);
  const number = (): number => pick([0, 1, 7, 15, 16, 200, 255, 256, 300]);
  const piece = (): string => pick([
    () => `4;${number()};${spec()}`, () => `4;${number()};${spec()};${number()};${spec()}`, () => `10;${spec()}`, () => `10;${spec()};${spec()};${spec()}`, () => `11;${spec()}`, () => `11;${spec()};${spec()}`, () => `12;${spec()}`,
    () => '104', () => `104;${number()}`, () => '110', () => '111', () => '112',
  ])();
  return [random(4) !== 0, Array.from({ length: 6 }, () => `\x1b]${piece()}\x07`)];
}

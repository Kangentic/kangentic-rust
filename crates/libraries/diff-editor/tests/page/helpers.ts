/**
 * What the tests of the viewer share. `window.stage` has the same functions on monaco's page (`examples/original/main.ts`, which says
 * what each does) and on ours (`examples/page.rs`), so a test asks which of the two it plays on only where
 * ours does something better (`better`).
 */
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from 'playwright/test';
import { expect, test } from '../../../../../scripts/port-page/test';
import type { Options, Side } from '../../examples/original/main';

export type { Options, Side };

export interface Point { x: number; y: number }

/** One word, so that both pages write it into their styles in the same way. */
export const FONT = 'StageFont';
/** The same without an arrow. Its characters do not all have one width, then, though those on a page mostly do. */
export const FONT_WITHOUT_ARROW = 'StageFontWithoutArrow';
const ROOT = path.resolve(__dirname, '../../../../..');
const fontFile = (name: string) => `url(data:font/woff2;base64,${fs.readFileSync(path.join(ROOT, name)).toString('base64')})`;

/** What the app's own style sheet says of all boxes, and of the marks it hands in, with plain colors. */
const STYLES = `
@layer base { *, ::before, ::after, ::backdrop { box-sizing: border-box; } }
.blame-gutter-annotation { color: #888; opacity: 0.85; margin-right: 12px; font-size: 11px; font-family: ${FONT}, monospace; white-space: pre; user-select: none; }
.line-pick-line { background: rgba(80, 140, 250, 0.3); }
.monaco-editor .line-numbers.line-pick-number { color: #9bf; font-weight: 700; }`;

/**
 * Loads the font of the tests, so that every system has the same one: Inconsolata, each letter 6 pixels wide. Its file has no arrow, and
 * monaco takes a font without one for a font with letters of many widths. So the arrow comes from Noto Sans Math, made as wide as
 * a letter. All else that is not Latin comes from the system.
 */
async function dress(page: Page) {
  if (await page.evaluate((font) => [...document.fonts].some((face) => face.family === font), FONT)) return;
  const letters = [FONT, FONT_WITHOUT_ARROW].flatMap((font) => ['400', '700'].map((weight) => `@font-face { font-family: ${font}; font-weight: ${weight}; src: ${fontFile(`node_modules/@fontsource/inconsolata/files/inconsolata-latin-${weight}-normal.woff2`)}; }`));
  const sign = `@font-face { font-family: ${FONT}; font-weight: 400; src: ${fontFile('demo/fonts/symbols-noto-sans-math-latin.woff2')}; unicode-range: U+2192; size-adjust: 49.44%; }`;
  await page.addStyleTag({ content: [STYLES, ...letters, sign].join('\n') });
  await page.evaluate((fonts) => Promise.all(fonts.flatMap((font) => ['', 'bold '].map((look) => document.fonts.load(`${look}12px ${font}`, 'n\u2192')))), [FONT, FONT_WITHOUT_ARROW]);
}

/** Two frames later everything that was asked for is drawn. */
export const drawn = (page: Page) => page.evaluate(() => new Promise<void>((done) => {
  requestAnimationFrame(() => requestAnimationFrame(() => done()));
}));

/**
 * Waits until the texts are compared, have their colors, and nothing of the diff has changed for a while. Both pages look 200 ms after
 * a drawing how wide its long rows are, and the bar below them has its length only then. Our page says which timers it still waits for, so
 * three frames with no change are enough there once it has none of up to 250 ms. A test that means a longer one waits for it.
 */
export async function settled(page: Page) {
  await page.waitForFunction(() => window.stage.isReady());
  await page.evaluate((quiet) => new Promise<void>((done) => {
    const stage = document.querySelector('#stage');
    if (!stage) throw new Error('no diff is open');
    let changed = performance.now();
    let quietFrames = 0;
    const watcher = new MutationObserver(() => {
      changed = performance.now();
      quietFrames = 0;
    });
    const timers = window.shortTimers?.isThere() ? window.shortTimers.waiting : undefined;
    const look = () => {
      quietFrames = timers?.size === 0 ? quietFrames + 1 : 0;
      if (quietFrames < 3 && performance.now() - changed < quiet) return requestAnimationFrame(look);
      watcher.disconnect();
      done();
    };
    requestAnimationFrame(look);
    watcher.observe(stage, { subtree: true, childList: true, attributes: true, characterData: true });
  }), 250);
  await drawn(page);
}

/** What a test opens. Rust, because monaco asks no worker of its own about it, as it does for TypeScript, JSON, CSS and HTML. */
export interface Texts { original: string; modified: string; language?: string; options?: Options }

/** Opens a diff in a box of 940 by 560 pixels at 20, 40, as the app shows one: side by side, dark, with lines that stay at the top. */
export async function open(page: Page, { original, modified, language = 'rust', options = {} }: Texts) {
  await dress(page);
  await page.evaluate(({ texts, options: given }) => window.stage.open(texts[0], texts[1], texts[2], given), {
    texts: [original, modified, language] as const, options: { font: FONT, ...options },
  });
  await settled(page);
}

export async function configure(page: Page, options: Options) {
  await page.evaluate((given) => window.stage.configure(given), options);
  await settled(page);
}

export async function replace(page: Page, { original, modified, language = 'rust' }: Texts) {
  await page.evaluate((texts) => window.stage.replace(...texts), [original, modified, language] as [string, string, string]);
  await settled(page);
}

export async function size(page: Page, width: number, height: number) {
  await page.evaluate((sizes) => window.stage.size(...sizes), [width, height] as [number, number]);
  // The page tells of a new size after the next frame.
  await drawn(page);
  await settled(page);
}

/**
 * What was told since the last time. Monaco tells of a scroll also when only the size of a text changed, and of each step on the way. The
 * app does the same for all of these: it looks where its own things are now. So they are one word here.
 */
export async function events(page: Page) {
  const words = await page.evaluate(() => window.stage.events());
  const others = words.filter((word) => !/^(scrolled|resized) /.test(word));
  return others.length < words.length ? ['moved', ...others] : others;
}

/** How far each text is scrolled, across and down. */
export const scrolls = (page: Page) => page.evaluate(() => {
  const of = (side: Side) => window.stage.sizes(side).slice(3, 5);
  return { original: of('original'), modified: of('modified') };
});

export const selected = (page: Page, side: Side) => page.evaluate((name) => ({
  text: window.stage.selectedText(name), places: window.stage.selection(name), hasFocus: window.stage.hasFocus(name),
}), side);

/** What is selected in both texts, and how far they are scrolled. */
export const state = async (page: Page) => ({ original: await selected(page, 'original'), modified: await selected(page, 'modified'), scrolls: await scrolls(page) });

/** The middle of the first element of the diff that is in the box of its text, from the top down, or of a later one. */
export async function middleOf(page: Page, selector: string, index = 0): Promise<Point> {
  const point = await page.evaluate(({ wanted, nth }) => {
    const stage = document.querySelector('#stage')?.getBoundingClientRect();
    if (!stage) return null;
    const boxes = [...document.querySelectorAll(`#stage ${wanted}`)].map((element) => element.getBoundingClientRect())
      .filter((box) => box.width > 0 && box.height > 0 && box.bottom > stage.top && box.top < stage.bottom && box.right > stage.left && box.left < stage.right)
      .sort((one, other) => one.top - other.top || one.left - other.left);
    const box = boxes.at(nth);
    return box ? { x: box.left + box.width / 2, y: box.top + box.height / 2 } : null;
  }, { wanted: selector, nth: index });
  if (!point) throw new Error(`${selector} ${index} is not in view`);
  return point;
}

export async function click(page: Page, at: Point, options: { button?: 'left' | 'middle' | 'right'; clickCount?: number } = {}) {
  await page.mouse.move(at.x, at.y);
  await page.mouse.click(at.x, at.y, options);
  await settled(page);
}

/**
 * The left edge of a column in the window, half way down its row. Column 1 is before the first letter, and one past the end of a row
 * goes on in the next row of a line that is wrapped. The line has to be drawn, and to have no texts that are not in the file.
 */
export async function pointAt(page: Page, side: Side, line: number, column: number): Promise<Point> {
  const point = await page.evaluate(({ name, line: wanted, column: before }) => {
    const editor = document.querySelector(`#stage .editor.${name} .monaco-editor`);
    if (!editor) return null;
    const top = editor.getBoundingClientRect().top;
    const [from] = window.stage.place(name, wanted);
    const [until] = wanted < window.stage.lineCount(name) ? window.stage.place(name, wanted + 1) : [Infinity];
    const rows = [...editor.querySelectorAll('.view-lines > .view-line')]
      .map((row) => ({ row, box: row.getBoundingClientRect() }))
      .filter(({ box }) => box.top - top > from - 1 && box.top - top < until - 1)
      .sort((one, other) => one.box.top - other.box.top);
    let rest = before - 1;
    for (const [index, { row, box }] of rows.entries()) {
      const length = row.textContent?.length ?? 0;
      const y = box.top + box.height / 2;
      if (rest >= length && index < rows.length - 1) {
        rest -= length;
        continue;
      }
      const walker = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
      let last: { node: Node; length: number } | null = null;
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        const own = node.textContent?.length ?? 0;
        if (rest < own) {
          const range = document.createRange();
          range.setStart(node, rest);
          range.setEnd(node, rest + 1);
          return { x: range.getBoundingClientRect().left, y };
        }
        rest -= own;
        last = { node, length: own };
      }
      if (!last) return { x: box.left, y };
      const range = document.createRange();
      range.setStart(last.node, last.length - 1);
      range.setEnd(last.node, last.length);
      return { x: range.getBoundingClientRect().right, y };
    }
    return null;
  }, { name: side, line, column });
  if (!point) throw new Error(`line ${line} of the ${side} text is not drawn`);
  return point;
}

/** Presses at one point and goes to another. The button stays down when `lets` is false. */
export async function drag(page: Page, from: Point, to: Point, lets = true) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 6 });
  if (!lets) return drawn(page);
  await page.mouse.up();
  // The brackets around the cursor change only a moment later.
  await settled(page);
}

/**
 * All that a person sees of the diff: of each text its box, rows, numbers, marks, selection, cursors, what is between the lines
 * and what lies over them, and then the bar between the texts and the marks beside them. Each box is `x y width height` from the corner of the diff, and what lies
 * outside of its text is left out. Whether a scrollbar is faded in goes by a clock, so only the places of the sliders are in it.
 */
export const seen = (page: Page) => page.evaluate(() => {
  const stage = document.querySelector('#stage');
  if (!stage) throw new Error('no diff is open');
  const corner = stage.getBoundingClientRect();
  const round = (value: number) => Math.round(value * 10) / 10 + 0;
  const words = (box: DOMRect) => [box.left - corner.left, box.top - corner.top, box.width, box.height].map(round).join(' ');
  const classes = (element: Element) => [...element.classList].sort().join(' ');
  /** Two pages can have the same things in another order. */
  const inOrder = (found: { box: DOMRect; says: string }[]) => found
    .sort((one, other) => one.box.top - other.box.top || one.box.left - other.box.left || (one.says < other.says ? -1 : Number(one.says > other.says)))
    .map(({ box, says }) => `${words(box)} | ${says}`);
  /** The colors down three columns of a canvas, each with the first and the last pixel it is on. */
  const colorsOf = (canvas: HTMLCanvasElement | null) => {
    const context = canvas?.getContext('2d');
    if (!canvas || !context || canvas.width === 0 || canvas.height === 0) return [];
    return [1, 3, 5].map((sixth) => {
      const { data } = context.getImageData(Math.floor(canvas.width * sixth / 6), 0, 1, canvas.height);
      const runs: { color: string; from: number; to: number }[] = [];
      for (let y = 0; y < canvas.height; y += 1) {
        const color = data.slice(y * 4, y * 4 + 4).join(',');
        const last = runs.at(-1);
        if (last?.color === color) last.to = y;
        else runs.push({ color, from: y, to: y });
      }
      return runs.filter(({ color }) => !color.endsWith(',0')).map(({ color, from, to }) => `${from}-${to} ${color}`).join(' ');
    });
  };
  const textOf = (side: Side) => {
    const editor = stage.querySelector(`.editor.${side} .monaco-editor`);
    if (!editor) throw new Error(`there is no ${side} text`);
    const room = editor.getBoundingClientRect();
    const isSeen = ({ box }: { box: DOMRect }) => box.right > room.left && box.left < room.right && box.bottom > room.top && box.top < room.bottom;
    const all = (selector: string, says: (element: Element) => string) => inOrder(
      [...editor.querySelectorAll(selector)].map((element) => ({ box: element.getBoundingClientRect(), says: says(element) })).filter(isSeen),
    );
    /** Each piece of a row in its color, so that a color with another name is no difference. */
    const pieces = (row: Element) => [...row.querySelectorAll(':scope > span > span')]
      .map((piece) => `${piece.textContent}{${getComputedStyle(piece).color.replaceAll(' ', '')}}`).join('');
    /** A mark with the colors it is drawn in. */
    const marked = (mark: Element) => {
      const { backgroundColor, borderTopWidth, borderTopStyle, borderTopColor } = getComputedStyle(mark);
      const border = borderTopStyle === 'none' || borderTopWidth === '0px' ? '' : `${borderTopWidth} ${borderTopStyle} ${borderTopColor}`;
      return `${classes(mark)}{${[backgroundColor, border].filter((look) => look && look !== 'rgba(0, 0, 0, 0)').join(' ').replaceAll(', ', ',')}}`;
    };
    const rows = all('.view-lines > .view-line', pieces);
    if (rows.length === 0 && window.stage.text(side) !== '' && room.width > 100) throw new Error(`no row of the ${side} text was found`);
    return {
      box: words(room),
      sizes: window.stage.sizes(side),
      rows,
      numbers: all('.margin-view-overlays .line-numbers', (number) => `${number.textContent} ${classes(number)}`),
      marks: all('.view-overlays > div > *, .margin-view-overlays > div > :not(.line-numbers)', marked),
      between: all('.view-zones > *, .margin-view-zones > *', (zone) => `${classes(zone)} ${zone.textContent}`),
      cursors: all('.cursors-layer > .cursor', () => 'cursor'),
      is: classes(editor),
      signs: all('.glyph-margin-widgets > *', classes),
      hidden: all('.diff-hidden-lines-widget', (bar) => [...bar.querySelectorAll('.diff-hidden-lines, .top, .bottom, [title]')]
        .map((part) => `${classes(part)} ${part.getAttribute('title') ?? ''}`).concat(bar.textContent ?? '').join(' / ')),
      sticky: all('.sticky-widget .sticky-line-content', pieces),
      stickyNumbers: all('.sticky-widget .sticky-line-number', (number) => number.textContent ?? ''),
      sliders: all('.editor-scrollable > .scrollbar > .slider', classes),
      shadow: all('.scroll-decoration', classes),
      ruler: colorsOf(editor.querySelector('canvas.decorationsOverviewRuler')),
    };
  };
  const boxOf = (selector: string) => {
    const found = stage.querySelector(selector);
    return found ? words(found.getBoundingClientRect()) : null;
  };
  return {
    isSideBySide: stage.querySelector('.monaco-diff-editor')?.classList.contains('side-by-side'),
    original: textOf('original'),
    modified: textOf('modified'),
    // The boxes of hints have bars of their own.
    sash: boxOf('.monaco-diff-editor > .monaco-sash.vertical'),
    beside: boxOf('.diffOverview'),
    view: boxOf('.diffViewport'),
    changes: [...stage.querySelectorAll<HTMLCanvasElement>('.diffOverview canvas')].map(colorsOf),
  };
});

export type Seen = Awaited<ReturnType<typeof seen>>;

/**
 * `same` for what ours does better than the original. Monaco's page keeps its own answer. Ours is compared with what `right` makes of
 * that answer: it puts right the one thing monaco gets wrong, and leaves all else as it is.
 */
export function better<Answer>(same: (name: string, value: unknown) => void, name: string, value: Answer, right: (theirs: Answer) => Answer) {
  if (process.env.PORT_PAGE_RECORDS) return same(name, value);
  const { file, titlePath } = test.info();
  const recorded = path.join(path.dirname(file), 'recorded', `${path.basename(file, '.spec.ts')}.json`);
  const answers = JSON.parse(fs.readFileSync(recorded, 'utf8')) as Record<string, Record<string, Answer> | undefined>;
  const theirs = answers[titlePath.slice(1).join(' > ')]?.[name];
  // It says what is not recorded.
  if (theirs === undefined) return same(name, value);
  // As `same` keeps an answer: two digits after the point, and `null` for what is not there.
  const kept = (_: string, inner: unknown) => (typeof inner === 'number' ? Math.round(inner * 100) / 100 : inner ?? null);
  expect(JSON.parse(JSON.stringify(value, kept)), name).toEqual(right(theirs));
  // So that this answer counts as compared.
  same(name, theirs);
}

interface Marked { marks: string[]; ruler: string[] }

/**
 * What a text shows with no word marked. The marks of words are in the left half of the ruler alone, so its middle has the colors that
 * are there without them.
 */
export const withoutWords = <Text extends Marked>(text: Text): Text => ({
  ...text, marks: text.marks.filter((mark) => !/wordHighlight/.test(mark)), ruler: [text.ruler[1], ...text.ruler.slice(1)],
});

/** The two colors of a cursor in the ruler, where it covers the line at its top and where not. */
const CURSORS = { dark: ['164,165,164,190', '174,175,172,179'], light: ['26,26,26,190', '0,0,0,179'] };

/** The cursors in the rulers in the colors of a theme. Monaco leaves them in those of the theme before until one moves. */
export function withCursorsOf(theme: 'dark' | 'light', now: Seen): Seen {
  const [old, right] = theme === 'dark' ? [CURSORS.light, CURSORS.dark] : [CURSORS.dark, CURSORS.light];
  const colored = (column: string) => column.replaceAll(` ${old[0]}`, ` ${right[0]}`).replaceAll(` ${old[1]}`, ` ${right[1]}`);
  return {
    ...now,
    original: { ...now.original, ruler: now.original.ruler.map(colored) },
    modified: { ...now.modified, ruler: now.modified.ruler.map(colored) },
  };
}

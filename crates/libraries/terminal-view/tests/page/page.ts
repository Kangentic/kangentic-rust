/** What the page tests do with a terminal, ours or xterm's. Both pages have the same `Shown` (`examples/original/main.ts` says what each function does). */
import type { CDPSession, Page } from 'playwright/test';
import { test } from '../../../../../scripts/port-page/test';
import type { Options, Shown } from '../../examples/original/main';

declare global {
  interface Window {
    part: { Shown: typeof Shown };
    terminal: Shown;
    heard: string[];
    /** How wide a letter of the made-up font is, as a part of its height. With 0 the browser cannot measure it. */
    letterWidth: number;
  }
}

/** The program and not the graphics card draws, so that every computer gives the same picture. */
export const SOFTWARE = { args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--force-color-profile=srgb'] };

/** Left out while xterm's page plays. For what xterm has not, or where the app needs another answer. */
export const oursAlone = (why: string) => test.skip(Boolean(process.env.PORT_PAGE_RECORDS), why);

/**
 * Each system draws and measures a font in its own way. So the pages get a made-up one, half as wide as high, whose letters are blocks of
 * whole pixels. Which blocks depends on the letter and on the style of the font.
 */
function makeFont() {
  window.letterWidth = 0.5;
  const sizeOf = (font: string) => Number(/([\d.]+)px/.exec(font)?.[1] ?? 10);
  const draw = (context: CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D, text: string, left: number, bottom: number) => {
    const size = sizeOf(context.font);
    const [width, height] = [size * window.letterWidth / 3, size / 5];
    let look = 7;
    for (const letter of context.font.replace(/[\d.]+px/, '')) look = Math.imul(look, 31) + letter.charCodeAt(0);
    [...text].forEach((letter, index) => {
      const blocks = Math.imul(letter.codePointAt(0)! ^ look, 2654435761) >>> 8;
      for (let block = 0; letter !== ' ' && block < 15; block += 1) {
        if ((blocks >> block) % 2 === 0) continue;
        const x = Math.round(left + index * size * window.letterWidth + (block % 3) * width);
        const y = Math.round(bottom - size + Math.floor(block / 3) * height);
        context.fillRect(x, y, Math.ceil(width), Math.ceil(height));
      }
    });
  };
  for (const kind of [CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D]) {
    Object.assign(kind.prototype, {
      fillText(this: CanvasRenderingContext2D, text: string, x: number, y: number) { draw(this, text, x, y); },
      strokeText(this: CanvasRenderingContext2D, text: string, x: number, y: number) {
        this.save();
        this.fillStyle = this.strokeStyle;
        draw(this, text, x - this.lineWidth, y);
        draw(this, text, x + this.lineWidth, y);
        this.restore();
      },
      measureText(this: CanvasRenderingContext2D, text: string) {
        const size = sizeOf(this.font);
        return {
          width: text.length * size * window.letterWidth, fontBoundingBoxAscent: size * 0.75, fontBoundingBoxDescent: size * 0.25,
          actualBoundingBoxDescent: /[gjpqy]/.test(text) ? size * 0.25 : 0,
        };
      },
    });
  }
}

export interface Opened extends Options {
  columns?: number; rows?: number;
  /** Where the terminal is in the window. */
  left?: number; top?: number;
  webgl?: boolean;
  /** What the browser says it runs on. A mouse and keys differ between systems. */
  system?: 'Win32' | 'MacIntel' | 'Linux x86_64';
}

/**
 * Loads the page again when the browser says another system. A test that changes the page before `open` calls this first, or its change is
 * gone on every system but Windows.
 */
export async function pretend(page: Page, system: NonNullable<Opened['system']> = 'Win32'): Promise<void> {
  if (await page.evaluate(() => navigator.platform) === system) return;
  await page.addInitScript((name) => { Object.defineProperty(Navigator.prototype, 'platform', { get: () => name }); }, system);
  await page.reload();
  await page.locator('html[data-started=yes]').waitFor({ state: 'attached' });
}

/** Puts a box into the page that the terminal goes into, and keeps what it tells in `heard`. */
export async function open(page: Page, { columns = 30, rows = 8, left = 20, top = 30, webgl = true, system = 'Win32', ...options }: Opened = {}): Promise<void> {
  await pretend(page, system);
  await page.evaluate(makeFont);
  await page.evaluate(([[x, y, width, height], given, hasCard]) => {
    document.body.style.cssText = 'margin: 0; background: #223; height: 700px; overflow: hidden;';
    const host = document.createElement('div');
    host.id = 'host';
    host.style.cssText = `position: absolute; left: ${x}px; top: ${y}px; width: 600px; height: 400px;`;
    document.body.append(host);
    window.heard = [];
    window.terminal = new window.part.Shown(host, width, height, given, (name, value) => { window.heard.push(`${name} ${value}`.trim()); });
    if (hasCard) window.terminal.useWebgl(true);
  }, [[left, top, columns, rows], { font: 'Stage', size: 16, ...options }, webgl] as const);
  await settle(page);
  await heard(page);
}

/** Until the terminal has drawn, and what follows a drawing is done too. */
export async function settle(page: Page, wait = 40): Promise<void> {
  await page.evaluate((milliseconds) => new Promise<void>((done) => {
    requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => requestAnimationFrame(() => done()), milliseconds)));
  }), wait);
}

/** Our page moves the text box once the cursor has stood still for a tenth of a second. */
export const rest = (page: Page) => settle(page, 260);

/** Writes, and waits until it is read and drawn. */
export async function write(page: Page, text: string): Promise<void> {
  await page.evaluate((given) => new Promise<void>((done) => { window.terminal.write(given, done); }), text);
  await settle(page);
}

/** What the terminal told since the last time. With names, only those events. */
export async function heard(page: Page, ...names: string[]): Promise<string[]> {
  const all = await page.evaluate(() => window.heard.splice(0));
  return names.length === 0 ? all : all.filter((line) => names.some((name) => line === name || line.startsWith(`${name} `)));
}

/** The middle of a cell in the window, both counted from 0. */
export function cell(page: Page, column: number, row: number): Promise<[number, number]> {
  return page.evaluate(([x, y]) => {
    const { left, top } = document.querySelector('.xterm-screen')!.getBoundingClientRect();
    const [width, height] = window.terminal.cellSize() ?? [0, 0];
    return [left + (x + 0.5) * width, top + (y + 0.5) * height];
  }, [column, row]);
}

/** Moves the mouse from one cell to another with a button held. */
export async function drag(page: Page, from: [number, number], to: [number, number], button: 'left' | 'middle' | 'right' = 'left'): Promise<void> {
  await page.mouse.move(...await cell(page, ...from));
  await page.mouse.down({ button });
  await page.mouse.move(...await cell(page, ...to), { steps: 4 });
  await page.mouse.up({ button });
  await settle(page);
}

/** A picture in short: its size, how many pixels have another color than the first one, and a number that is another one when any pixel is. */
export interface Picture { width: number; height: number; drawn: number; sum: number }

/** What the user sees of the terminal, whatever it is drawn with. */
export async function picture(page: Page, selector = '.xterm-screen'): Promise<Picture> {
  await settle(page);
  const file = (await page.locator(selector).screenshot({ scale: 'device' })).toString('base64');
  return page.evaluate(async (data) => {
    const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext('2d')!;
    context.drawImage(bitmap, 0, 0);
    const pixels = new Uint32Array(context.getImageData(0, 0, bitmap.width, bitmap.height).data.buffer);
    let [drawn, sum] = [0, 0];
    for (const pixel of pixels) {
      if (pixel !== pixels[0]) drawn += 1;
      sum = (Math.imul(sum, 31) + pixel) >>> 0;
    }
    return { width: bitmap.width, height: bitmap.height, drawn, sum };
  }, file);
}

/** Where an element is in the window, with the parts of a pixel. */
export function box(page: Page, selector: string): Promise<number[]> {
  return page.evaluate((wanted) => {
    const { left, top, width, height } = document.querySelector(wanted)!.getBoundingClientRect();
    return [left, top, width, height];
  }, selector);
}

/** The styles of an element, as the browser has worked them out. */
export function styles(page: Page, selector: string, ...names: string[]): Promise<string[]> {
  return page.evaluate(([wanted, all]) => {
    const style = getComputedStyle(document.querySelector(wanted)!);
    return all.map((name) => style.getPropertyValue(name));
  }, [selector, names] as const);
}

/** The words in an element's class, in the order of the alphabet. */
export const classes = (page: Page, selector: string): Promise<string[]> => page.evaluate((wanted) => [...document.querySelector(wanted)!.classList].sort(), selector);

const KINDS = { mouse: 'MouseEvent', pointer: 'PointerEvent', wheel: 'WheelEvent', key: 'KeyboardEvent', input: 'InputEvent', composition: 'CompositionEvent' } as const;

/** Sends an event that Playwright cannot make, and says whether the page kept the browser from what it does with one. */
export function send(page: Page, selector: string, kind: keyof typeof KINDS, name: string, init: object = {}): Promise<boolean> {
  return page.evaluate(([wanted, made, type, given]) => {
    const Made = window[made] as unknown as new (type: string, init: object) => Event;
    const event = new Made(type, { bubbles: true, cancelable: true, composed: true, ...given });
    document.querySelector(wanted)!.dispatchEvent(event);
    return event.defaultPrevented;
  }, [selector, KINDS[kind], name, init] as const);
}

/** Copies or pastes, and says what the clipboard of the event holds afterwards and whether the browser was kept from its own way. */
export function clipboard(page: Page, selector: string, name: 'copy' | 'paste', text?: string): Promise<[string, boolean]> {
  return page.evaluate(([wanted, type, given]) => {
    const data = new DataTransfer();
    if (given !== undefined) data.setData('text/plain', given);
    const event = new ClipboardEvent(type, { bubbles: true, cancelable: true, clipboardData: data });
    document.querySelector(wanted)!.dispatchEvent(event);
    return [data.getData('text/plain'), event.defaultPrevented];
  }, [selector, name, text] as const);
}

/** Puts fingers on the screen, moves them, and takes them away. Each is a number and a place. */
export async function fingers(page: Page): Promise<(type: 'touchStart' | 'touchMove' | 'touchEnd', points: [number, number, number][]) => Promise<void>> {
  const session: CDPSession = await page.context().newCDPSession(page);
  return async (type, points) => {
    await session.send('Input.dispatchTouchEvent', { type, touchPoints: points.map(([id, x, y]) => ({ id, x, y })) });
  };
}

/** Lets the timers of the page that wait a given time ring sooner. */
export function hurry(page: Page, from: number, to: number): Promise<void> {
  return page.evaluate(([long, short]) => {
    const start = window.setTimeout;
    window.setTimeout = ((work: () => void, wait = 0) => start.call(window, work, wait === long ? short : wait)) as unknown as typeof window.setTimeout;
  }, [from, to]);
}

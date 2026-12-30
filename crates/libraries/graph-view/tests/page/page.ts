/** What the page tests do with a scene, ours or the one of three.js. Both pages have the same `View`, and time goes on only when a test says so. */
import type { CDPSession, Page } from 'playwright/test';

interface View {
  resize(width: number, height: number, ratio: number): void;
  look(position: Float64Array, target: Float64Array, animate: boolean): void;
  frame(delta: number): boolean;
  draw(): void;
  show(order: Uint32Array): void;
  shine(glow: number, opacity: number): void;
  write(layer: number, name: string, data: Float32Array): void;
  lose(): void;
  /** Ours alone: the words of the faults so far. */
  faults(): string;
  pick(x: number, y: number): ArrayLike<number>;
  state(): string;
  free(): void;
}

interface Sizes { heard(): ArrayLike<number>; free(): void }

export interface State {
  heard: string[]; active: boolean; position: number[]; target: number[]; camera: number[]; turn: number[]; zoom: number; points: number[][];
}

declare global {
  interface Window {
    part: {
      View: new (canvas: HTMLCanvasElement, isBroken: boolean) => View;
      Sizes: new (element: Element, heard: (width: number, height: number) => void) => Sizes;
    };
    canvas: HTMLCanvasElement;
    view: View;
  }
}

/** The program and not the graphics card draws, so that every computer gives the same picture. */
export const SOFTWARE = { args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] };

/** A canvas that does not begin at a whole pixel. */
export async function addCanvas(page: Page): Promise<void> {
  await page.evaluate(() => {
    document.body.style.margin = '0';
    const canvas = document.createElement('canvas');
    canvas.style.cssText = 'position: absolute; left: 100px; top: 50.5px; width: 600px; height: 400px;';
    document.body.append(canvas);
    window.canvas = canvas;
  });
}

export async function open(page: Page, { isBroken = false } = {}): Promise<void> {
  await addCanvas(page);
  await page.evaluate((broken) => {
    window.view = new window.part.View(window.canvas, broken);
    window.view.resize(600, 400, 1);
    window.view.look(new Float64Array([60, 45, 110]), new Float64Array([2, -3, 5]), false);
    for (let count = 0; count < 3; count += 1) window.view.frame(1 / 60);
  }, isBroken);
}

export const state = (page: Page): Promise<State> => page.evaluate(() => JSON.parse(window.view.state()) as State);

/** Whether each frame moved the view, and where it is after them. */
export function frames(page: Page, count: number): Promise<{ moved: boolean[]; after: State }> {
  return page.evaluate((frameCount) => {
    const moved = Array.from({ length: frameCount }, () => window.view.frame(1 / 60));
    return { moved, after: JSON.parse(window.view.state()) as State };
  }, count);
}

/** The picture in short: its size, how many of its pixels are not empty, the mean of each of its 48 parts, and a number that is another one when any pixel is. */
export interface Picture { width: number; height: number; drawn: number; parts: number[]; sum: number }

/** Draws, and reads the pixels before the browser takes them away. */
export function picture(page: Page): Promise<Picture> {
  return page.evaluate(() => {
    const gl = window.canvas.getContext('webgl2');
    if (!gl) throw new Error('the canvas has no WebGL2');
    const { drawingBufferWidth: width, drawingBufferHeight: height } = gl;
    const pixels = new Uint8Array(width * height * 4);
    window.view.draw();
    gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    const parts = Array.from({ length: 48 }, () => 0);
    let [drawn, sum] = [0, 0];
    for (let at = 0; at < pixels.length; at += 4) {
      const [red, green, blue, alpha] = pixels.subarray(at, at + 4);
      const all = red + green * 256 + blue * 65536 + alpha * 16777216;
      if (all !== 0) drawn += 1;
      sum = (Math.imul(sum, 31) + all) >>> 0;
      const [x, y] = [(at / 4) % width, Math.floor(at / 4 / width)];
      parts[Math.floor(x * 8 / width) + Math.floor(y * 6 / height) * 8] += (red + green + blue + alpha) / 4 / (width * height / 48);
    }
    return { width, height, drawn, parts, sum };
  });
}

/** Fingers on the screen, each with its own number. */
export async function fingers(page: Page): Promise<(type: 'touchStart' | 'touchMove' | 'touchEnd', points: [number, number, number][]) => Promise<void>> {
  const session: CDPSession = await page.context().newCDPSession(page);
  return async (type, points) => {
    await session.send('Input.dispatchTouchEvent', { type, touchPoints: points.map(([id, x, y]) => ({ id, x, y })) });
  };
}

/** Sends an event no mouse makes, and says whether the page kept the browser from what it does with one. */
export function send(page: Page, on: 'canvas' | 'document', kind: 'pointer' | 'wheel' | 'mouse', name: string, options: PointerEventInit & WheelEventInit): Promise<boolean> {
  return page.evaluate(([target, made, type, init]) => {
    const Made = { pointer: PointerEvent, wheel: WheelEvent, mouse: MouseEvent }[made];
    const event = new Made(type, { bubbles: true, cancelable: true, ...init });
    (target === 'canvas' ? window.canvas : document).dispatchEvent(event);
    return event.defaultPrevented;
  }, [on, kind, name, options] as const);
}

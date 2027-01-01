/**
 * What the spec of the canvas's own page takes from 0.74.0, so that it loads without `src/`. The values and the scripts
 * are copied word for word, and `tests/unit/original-canvas-parts.test.ts` holds them equal to the original while both
 * are there. The types are copies too. A type is gone once the code runs, so no test compares it.
 */

import fs from 'node:fs';
import path from 'node:path';
import { boardHeightReporter as recordedBoardHeightReporter } from '../../../../demo/from-app/board-height-reporter';

export type ViewerVersionRef = number | 'original';
export type ViewerArtifactKind = 'page' | 'canvas';

/** A fit that is on: the boards as wide as the view, or every board at once. */
export type ViewerFit = 'width' | 'view';

export interface ViewerViewState {
  /** The layer's offset from the viewport's top left, in screen pixels. */
  x: number;
  y: number;
  zoom: number;
  /** This fit is on: the boards are fitted again whenever they or the view change size. */
  fit?: ViewerFit;
}

export type ViewerShowFailure = 'no_token' | 'not_found' | 'bad_manifest' | 'load_failed';

export type ViewerShowResult =
  | { ok: true; kind: ViewerArtifactKind; boards: number }
  | { ok: false; reason: ViewerShowFailure; detail: string | null };

/** A point on a board, in the board's own CSS pixels. */
export interface ViewerPoint {
  x: number;
  y: number;
}

/** A box on a board, in the board's own CSS pixels. */
export interface ViewerRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type ViewerEvent =
  | { type: 'loaded'; version: ViewerVersionRef; kind: ViewerArtifactKind; boards: number }
  | { type: 'back' }
  | { type: 'send' }
  | { type: 'failed'; version: ViewerVersionRef | null; reason: ViewerShowFailure; detail: string | null }
  | { type: 'view'; x: number; y: number; zoom: number; fit?: ViewerFit }
  | { type: 'moving' }
  | { type: 'mark'; number: number }
  | { type: 'live'; board: number | null }
  | { type: 'stroke'; board: number; boardTitle: string; points: ViewerPoint[]; boardWidth: number; boardHeight: number }
  | { type: 'pick'; pickId: number; board: number; boardTitle: string; x: number; y: number; frameUrl: string }
  | { type: 'pickWithdrawn'; pickId: number }
  | { type: 'box'; board: number; boardTitle: string; rect: ViewerRect; frameUrl: string }
  | { type: 'tool'; tool: 'draw' | 'select' }
  | { type: 'zoomKey'; zoom: 'reset' | ViewerFit }
  | { type: 'toggleView' }
  | { type: 'copyBoard'; board: number }
  | { type: 'pickMissed' }
  | { type: 'viewClick' }
  | { type: 'viewKey'; key: 'left' | 'right' | 'enter' | 'escape' }
  | { type: 'boardMenu'; board: number; mark: number; x: number; y: number }
  | { type: 'boardMenuDismiss' };

/** `MouseEvent.button` of a mouse's back (fourth) button. */
export const MOUSE_BACK_BUTTON = 3;

export const MIN_ZOOM = 0.1;
export const MAX_ZOOM = 4;

/** The script every board carries, posting to any origin. The copy of the web demo builds it. */
export function boardHeightReporter(_origin: '*'): string {
  return recordedBoardHeightReporter();
}

export const HOLD_LOOPS_SCRIPT = `(() => {
  for (const animation of document.getAnimations()) {
    if (animation.playState === 'running' && animation.timeline === document.timeline && animation.effect?.getComputedTiming().endTime === Infinity) try { animation.pause(); animation.currentTime = 0; } catch {}
  }
  for (const svg of document.querySelectorAll('svg')) {
    if (svg.ownerSVGElement === null && svg.querySelector('animate, animateTransform, animateMotion, set')) try { svg.pauseAnimations(); svg.setCurrentTime(0); } catch {}
  }
})()`;

export function clickScript(selector: string): string {
  return `(() => {
  let element;
  try { element = document.querySelector(${JSON.stringify(selector)}); } catch { return 'invalid'; }
  if (!element) return 'missing';
  const box = element.getBoundingClientRect();
  const at = { bubbles: true, cancelable: true, composed: true, view: window, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2, button: 0 };
  const pointer = { ...at, pointerId: 1, pointerType: 'mouse', isPrimary: true };
  element.dispatchEvent(new PointerEvent('pointerdown', { ...pointer, buttons: 1 }));
  element.dispatchEvent(new MouseEvent('mousedown', { ...at, buttons: 1 }));
  if (typeof element.focus === 'function') element.focus({ preventScroll: true });
  element.dispatchEvent(new PointerEvent('pointerup', pointer));
  element.dispatchEvent(new MouseEvent('mouseup', at));
  element.dispatchEvent(new MouseEvent('click', at));
  return 'ok';
})()`;
}

export function wheelScript(wheel: { selector?: string; deltaX: number; deltaY: number; shiftKey: boolean }): string {
  return `(() => {
  const wheel = ${JSON.stringify(wheel)};
  let element;
  if (wheel.selector !== undefined) {
    try { element = document.querySelector(wheel.selector); } catch { return 'invalid'; }
    if (!element) return 'missing';
  } else {
    element = document.elementFromPoint(innerWidth / 2, Math.min(innerHeight, document.documentElement.clientHeight) / 2) ?? document.documentElement;
  }
  const box = element.getBoundingClientRect();
  const sideways = wheel.shiftKey && wheel.deltaX === 0;
  const deltaX = sideways ? wheel.deltaY : wheel.deltaX;
  const deltaY = sideways ? 0 : wheel.deltaY;
  const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, composed: true, view: window, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2, deltaX: wheel.deltaX, deltaY: wheel.deltaY, deltaMode: 0, shiftKey: wheel.shiftKey });
  if (!element.dispatchEvent(event)) return 'ok';
  const scrolls = (node) => {
    const style = getComputedStyle(node);
    return (deltaY !== 0 && /(auto|scroll)/.test(style.overflowY) && node.scrollHeight > node.clientHeight)
      || (deltaX !== 0 && /(auto|scroll)/.test(style.overflowX) && node.scrollWidth > node.clientWidth);
  };
  let target = element;
  while (target && target !== document.documentElement && !scrolls(target)) target = target.parentElement;
  (target && target !== document.documentElement ? target : (document.scrollingElement ?? document.documentElement)).scrollBy({ left: deltaX, top: deltaY, behavior: 'instant' });
  return 'ok';
})()`;
}

/** Wide enough that a page lays out as it does on a desktop. */
export const PAGE_WIDTH = 1280;
export const PAGE_HEIGHT = 700;
const MAX_PAGE_HEIGHT = 4000;
const MAX_COPY_WIDTH = 3840;
const MAX_COPY_HEIGHT = 12_000;

export type StillPurpose = 'card' | 'board' | 'copy';

function wholeRows(height: number): number {
  return Math.floor(height + 0.01);
}

export function pictureSize(purpose: StillPurpose, drawnHeight: number | null, boardWidth: number | null): { width: number; height: number } {
  const height = drawnHeight ?? PAGE_HEIGHT;
  if (purpose !== 'copy') return { width: PAGE_WIDTH, height: Math.min(MAX_PAGE_HEIGHT, Math.max(PAGE_HEIGHT, wholeRows(height))) };
  const width = boardWidth === null ? PAGE_WIDTH : Math.min(MAX_COPY_WIDTH, Math.round(boardWidth));
  return { width, height: Math.min(MAX_COPY_HEIGHT, Math.max(1, wholeRows(height * width / PAGE_WIDTH))) };
}

/**
 * The pages that `convertFile` of the original (`src/main/artifacts/local/file-originals.ts`) makes of the files the
 * spec gives it. That function needs the readers of every file type, so its pages are recorded and not copied.
 * `canvas-page-files.json` holds each file's bytes in base64 and the text of its `index.html`, as the original wrote it.
 * `tests/unit/original-canvas-parts.test.ts` compares it with what the original's `convertFile` makes of these three files.
 */
export const RECORDED_FILES = path.join(__dirname, 'canvas-page-files.json');

export interface RecordedFile {
  bytes: string;
  page: string;
}

export function convertFile(fileName: string, bytes: Buffer): { files: Array<{ path: string; bytes: Buffer }> } {
  const recorded = (JSON.parse(fs.readFileSync(RECORDED_FILES, 'utf8')) as Record<string, RecordedFile>)[fileName];
  if (!recorded || recorded.bytes !== bytes.toString('base64')) throw new Error(`no recorded page for ${fileName} with these bytes`);
  return { files: [{ path: 'index.html', bytes: Buffer.from(recorded.page, 'utf8') }] };
}

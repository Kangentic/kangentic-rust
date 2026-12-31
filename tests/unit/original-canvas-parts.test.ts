/**
 * What the spec of the canvas's own page has from 0.74.0 lies beside it, so that it loads without `src/`. While both are
 * there, a change of one of them alone would make the spec test something else. This file goes with `src/`, and the
 * copies stay.
 */
import fs from 'node:fs';
import { describe, expect, it } from 'vitest';

import * as copy from '../app/screens/helpers/canvas-page-parts';
import { boardHeightReporter } from '../../src/artifact-viewer/board-height-reporter';
import { MAX_ZOOM, MIN_ZOOM } from '../../src/artifact-viewer/view-math';
import { HOLD_LOOPS_SCRIPT } from '../../src/main/artifacts/local/board-frames';
import { convertFile } from '../../src/main/artifacts/local/file-originals';
import { clickScript, wheelScript } from '../../src/main/artifacts/local/motion-steps';
import { PAGE_HEIGHT, PAGE_WIDTH, pictureSize } from '../../src/main/artifacts/local/picture-size';
import { MOUSE_BACK_BUTTON } from '../../src/shared/artifacts/artifact-viewer-protocol';

/** The files the spec has a page made of. */
const FILES: Array<[string, Buffer]> = [
  ['Release bundle.zip', Buffer.from([0x50, 0x4b, 0x03, 0x04, 0])],
  ['Chime.mp3', Buffer.from([0])],
  ['Orders.csv', Buffer.from('a,b\n1,2\n')],
];

describe('what the spec of the canvas page has from the original', () => {
  it('the numbers are the same', () => {
    expect([copy.MOUSE_BACK_BUTTON, copy.MIN_ZOOM, copy.MAX_ZOOM, copy.PAGE_WIDTH, copy.PAGE_HEIGHT])
      .toEqual([MOUSE_BACK_BUTTON, MIN_ZOOM, MAX_ZOOM, PAGE_WIDTH, PAGE_HEIGHT]);
  });

  it('the scripts are the same text', () => {
    expect(copy.HOLD_LOOPS_SCRIPT).toBe(HOLD_LOOPS_SCRIPT);
    expect(copy.boardHeightReporter('*')).toBe(boardHeightReporter('*'));
    for (const selector of ['#b7', '#nothing', '[[', '[aria-pressed] + button', 'a"b\'c\\d`${e}', '']) {
      expect(copy.clickScript(selector)).toBe(clickScript(selector));
      for (const shiftKey of [false, true]) {
        const wheel = { selector, deltaX: 100, deltaY: -250, shiftKey };
        expect(copy.wheelScript(wheel)).toBe(wheelScript(wheel));
      }
    }
    const wholeBoard = { deltaX: 0, deltaY: 200, shiftKey: false };
    expect(copy.wheelScript(wholeBoard)).toBe(wheelScript(wholeBoard));
  });

  it('a picture gets the same size', () => {
    for (const purpose of ['card', 'board', 'copy'] as const) {
      for (const drawnHeight of [null, 0, 1, 699.995, 700, 905.4, 3999.99, 4001, 40_000]) {
        for (const boardWidth of [null, 1, 400, 390.5, 1280, 3840, 9000]) {
          expect(copy.pictureSize(purpose, drawnHeight, boardWidth)).toEqual(pictureSize(purpose, drawnHeight, boardWidth));
        }
      }
    }
  });

  it('the recorded pages are those the original makes', () => {
    const made = Object.fromEntries(FILES.map(([fileName, bytes]) => {
      const entry = convertFile(fileName, bytes).files.find((file) => file.path === 'index.html');
      if (!entry || !('bytes' in entry)) throw new Error(`no page for ${fileName}`);
      return [fileName, { bytes: bytes.toString('base64'), page: entry.bytes.toString('utf8') }];
    }));
    expect(JSON.parse(fs.readFileSync(copy.RECORDED_FILES, 'utf8'))).toEqual(made);
    for (const [fileName, bytes] of FILES) expect(copy.convertFile(fileName, bytes).files[0].bytes.toString('utf8')).toBe(made[fileName].page);
  });
});

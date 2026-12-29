/**
 * The web demo builds without `src/`, so `demo/from-app/` holds small copies of the app's functions
 * and the answers the app works out for the sample install. This holds each one equal to the app's
 * own: a copy that differs shows a visitor something the app does not do.
 *
 * The answers are worked out again here from the sample install's inputs (`computedAnswers`), never
 * read from what the dataset exports, because the dataset reads them from the files under test.
 */
import fs from 'node:fs';
import path from 'node:path';
import { build } from 'esbuild';
import { Terminal } from '@xterm/headless';
import { describe, expect, it } from 'vitest';

import * as notesCopy from '../../demo/from-app/artifact-notes';
import * as errorsCopy from '../../demo/from-app/benign-page-errors';
import * as reporterCopy from '../../demo/from-app/board-height-reporter';
import * as pickCopy from '../../demo/from-app/board-pick-script';
import * as sessionCopy from '../../demo/from-app/format-session';
import * as artifactsCopy from '../../demo/from-app/local-artifacts';
import { MESSAGE_TRAIL_MAX_ENTRIES } from '../../demo/from-app/message-trail-limit';
import { cropOnPage } from '../../demo/from-app/picture-crop';
import * as railCopy from '../../demo/from-app/rail-widths';
import { computedAnswers } from '../../demo/from-app/record.mts';
import * as widthCopy from '../../demo/from-app/wide-characters';
import * as routeCopy from '../../demo/from-app/workflow-route';

import * as reporter from '../../src/artifact-viewer/board-height-reporter';
import { MESSAGE_TRAIL_MAX_ENTRIES as APP_MESSAGE_TRAIL_MAX_ENTRIES } from '../../src/main/agent/message-trail-tracker';
import { formatNote } from '../../src/main/artifacts/local/artifact-messages';
import { checkedNotes } from '../../src/main/artifacts/local/artifact-note-input';
import * as pick from '../../src/main/artifacts/local/board-pick-script';
import { cropOnPage as appCropOnPage } from '../../src/main/artifacts/local/picture-size';
import { APP_RAIL_WIDTH_PX } from '../../src/renderer/components/layout/app-chrome';
import * as session from '../../src/renderer/utils/format-session';
import * as artifacts from '../../src/shared/artifacts/local-artifacts';
import * as errors from '../../src/shared/error-reporting/benign-renderer-errors';
import { COMMAND_RAIL_COLLAPSED_WIDTH_PX } from '../../src/shared/command-terminal/command-terminal-rail';
import * as width from '../../src/shared/terminal/xterm-unicode11';
import type { LocalArtifact } from '../../src/shared/types';
import * as route from '../../src/shared/workflows/workflow-route';

const REPO_ROOT = path.resolve(__dirname, '..', '..');

/** Both functions over the same arguments. The answers are given back, so a test can say they differ among themselves. */
function sameOver<Arguments extends unknown[]>(
  copy: (...given: Arguments) => unknown,
  original: (...given: Arguments) => unknown,
  cases: Arguments[],
): unknown[] {
  return cases.map((given) => {
    const answer = copy(...given);
    expect(answer, JSON.stringify(given)?.slice(0, 300)).toStrictEqual(original(...given));
    return answer;
  });
}

describe('the copies in demo/from-app answer as the app does', () => {
  it('cuts a picture', () => {
    const page = { width: 1280, height: 824 };
    const answers = sameOver(cropOnPage, appCropOnPage, [
      [{ x: 100.4, y: 200.6, width: 300.2, height: 80.9 }, page],
      [{ x: 4, y: 2, width: 40, height: 20 }, page],
      [{ x: 1200, y: 800, width: 400, height: 300 }, page],
      [{ x: -500, y: 10, width: 20, height: 20 }, page],
      [{ x: 10, y: 2000, width: 20, height: 20 }, page],
      [{ x: 0, y: 0, width: 0, height: 0 }, page],
    ]);
    expect(answers.filter((answer) => answer === null)).toHaveLength(2);
  });

  it('checks the notes of a Send', () => {
    const rect = { x: 1.5, y: 2, width: 30, height: 40 };
    const note = { number: 1, text: 'Make it blue', board: 0 };
    const cases: Array<[unknown]> = [
      [null], ['notes'], [[]], [[null, 4, 'text']],
      [[{ ...note, text: '   ' }, { ...note, text: 5 }, { ...note, number: '1' }, { ...note, number: Number.NaN }]],
      [[note, { ...note, number: 2.7, board: 1.9 }, { ...note, board: -1 }, { ...note, board: 'A' }, { ...note, board: Infinity }]],
      [[{ ...note, text: 'x'.repeat(5000), boardTitle: 't'.repeat(300), selector: 's'.repeat(400), elementText: 'e'.repeat(200) }]],
      [[{ ...note, boardTitle: 1, selector: null, elementText: {} }]],
      [[{ ...note, rect }, { ...note, rect: { ...rect, x: '1' } }, { ...note, rect: null }, { ...note, rect: { ...rect, height: Infinity } }]],
      [[{ ...note, drawn: [rect, null, { x: 1 }], boardSize: { width: 1280, height: 824 } }]],
      [[{ ...note, drawn: [rect], boardSize: { width: 0, height: 824 } }, { ...note, drawn: [rect], boardSize: 'large' }]],
      [[{ ...note, drawn: [null], boardSize: { width: 1280, height: 824 } }, { ...note, drawn: 'line' }]],
      [[{ ...note, drawn: Array.from({ length: 45 }, () => rect) }]],
      [[{ ...note, version: 'original' }, { ...note, version: 2.5 }, { ...note, version: 0 }, { ...note, version: 'v2' }]],
      [Array.from({ length: 60 }, (_unused, index) => ({ ...note, number: index }))],
    ];
    const answers = sameOver(notesCopy.checkedNotes, checkedNotes, cases) as unknown[][];
    expect(answers.at(-1)).toHaveLength(50);
  });

  it('writes a note as a line', () => {
    const rect = { x: 10.4, y: 20.6, width: 100, height: 50 };
    const note = { number: 3, text: ' Make it blue ', board: 0 as number | null };
    const boardSize = { width: 1280, height: 824 };
    const files = ['one.html', 'two.html'];
    const answers = sameOver(notesCopy.formatNote, formatNote, [
      [note], [note, files], [{ ...note, board: null }], [{ ...note, board: 5 }, files],
      ...[25, 26, 51, 52, 701, 702].map((board): [typeof note] => [{ ...note, board }]),
      [{ ...note, boardTitle: 'Header' }, files],
      [{ ...note, version: 2 }, files], [{ ...note, version: 'original' }, files],
      [{ ...note, selector: 'h1' }, files], [{ ...note, selector: 'h1', elementText: 'Subscriptions', rect }, files],
      [{ ...note, rect }, files],
      [{ ...note, drawn: [rect] }, files], [{ ...note, drawn: [rect], boardSize }, files],
      [{ ...note, selector: 'h1', drawn: [rect, { x: -20, y: -30, width: 2000, height: 1000 }], boardSize }, files],
      [{ ...note, drawn: [{ x: -0.4, y: 0, width: 1280.6, height: 824.4 }], boardSize }, files],
      [{ ...note, drawn: [{ x: -1, y: 5, width: 20, height: 20 }], boardSize }, files],
    ]);
    expect(new Set(answers).size).toBe(answers.length - 1);
  });

  it('checks a pick, writes its script and checks its answer', () => {
    const address = 'http://127.0.0.1/a/token/v1/one.html';
    const refused = sameOver(pickCopy.checkedPickRequest, pick.checkedPickRequest, [
      ['1', address, 1, 2], [1.5, address, 1, 2], [1, 7, 1, 2], [1, address, '1', 2], [1, address, 1, Number.NaN],
      [1, address, 1, 2, 30], [1, address, 1, 2, 30, 0], [1, address, 1, 2, null, 4], [1, address, 1, 2, Infinity, 4],
    ]);
    expect(refused.every((answer) => 'refused' in (answer as object))).toBe(true);
    sameOver(pickCopy.checkedPickRequest, pick.checkedPickRequest, [
      [1, address, 1, 2], [1, address, 1, 2, null, null], [1, address, 1.5, -2, 30, 40.5],
    ]);

    const scripts = sameOver(pickCopy.pickScript, pick.pickScript, [
      [10, 20, null], [10.5, -3, null], [10, 20, { width: 300, height: 40.5 }],
    ]);
    // Text that no page could run would be equal too.
    for (const script of scripts) expect(() => new Function(String(script))).not.toThrow();

    const rect = { x: 1, y: 2, width: 3, height: 4 };
    const answers = sameOver<[unknown]>(pickCopy.isPicked, pick.isPicked, [
      [{ selector: 'h1', text: '', rect }], [{ selector: 'x'.repeat(6000), text: 'a', rect }],
      [null], ['h1'], [{ selector: '', text: 'a', rect }], [{ selector: 'x'.repeat(6001), text: 'a', rect }], [{ selector: 1, text: 'a', rect }],
      [{ selector: 'h1', rect }], [{ selector: 'h1', text: 'a' }], [{ selector: 'h1', text: 'a', rect: null }],
      [{ selector: 'h1', text: 'a', rect: { ...rect, width: '3' } }], [{ selector: 'h1', text: 'a', rect: { ...rect, height: Infinity } }],
    ]);
    expect(answers.filter((answer) => answer === true)).toHaveLength(2);
  });

  it('gives every character the same width', () => {
    const different: number[] = [];
    const seen = new Set<number>();
    for (let code = 0; code <= 0x10ffff; code += 1) {
      const columns = widthCopy.wcwidthV11(code);
      seen.add(columns);
      if (columns !== width.wcwidthV11(code)) different.push(code);
    }
    expect(different).toEqual([]);
    expect([...seen].sort()).toEqual([0, 1, 2]);
  });

  it('switches a terminal to those widths', async () => {
    const cursorAfterEmoji = async (activate: ((terminal: Terminal) => void) | null): Promise<number> => {
      const terminal = new Terminal({ cols: 20, rows: 4, allowProposedApi: true });
      activate?.(terminal);
      await new Promise<void>((resolve) => terminal.write('\u2705', resolve));
      const column = terminal.buffer.active.cursorX;
      terminal.dispose();
      return column;
    };
    expect(await cursorAfterEmoji(widthCopy.activateUnicode11)).toBe(await cursorAfterEmoji(width.activateUnicode11));
    expect(await cursorAfterEmoji(widthCopy.activateUnicode11)).not.toBe(await cursorAfterEmoji(null));
  });

  it('knows the errors that harm nothing', () => {
    expect(errorsCopy.BENIGN_RENDERER_ERRORS).toStrictEqual(errors.BENIGN_RENDERER_ERRORS);
    const text = 'TextModel got disposed before DiffEditorWidget model got reset';
    expect(sameOver<[unknown]>(errorsCopy.isBenignRendererError, errors.isBenignRendererError, [
      [new Error(text)], [`${text}\n\n at x`], ['ruby: trying to pop an empty stack in rule'], [new Error('Illegal value for lineNumber')], [null],
    ])).toEqual([true, true, true, false, false]);
  });

  it('has the same limits and widths', () => {
    expect(MESSAGE_TRAIL_MAX_ENTRIES).toBe(APP_MESSAGE_TRAIL_MAX_ENTRIES);
    expect(railCopy.APP_RAIL_WIDTH_PX).toBe(APP_RAIL_WIDTH_PX);
    expect(railCopy.COMMAND_RAIL_COLLAPSED_WIDTH_PX).toBe(COMMAND_RAIL_COLLAPSED_WIDTH_PX);
  });

  it('names a version and lists an artifact', () => {
    expect(artifactsCopy.ORIGINAL_FOLDER).toBe(artifacts.ORIGINAL_FOLDER);
    sameOver(artifactsCopy.versionRevision, artifacts.versionRevision, [['2026-10-05T13:18:47.000Z'], ['1970-01-01T00:00:00.000Z'], ['1969-01-01T00:00:00.000Z'], ['soon'], ['']]);
    sameOver(artifactsCopy.versionUrlSegment, artifacts.versionUrlSegment, [[1, null], [12, 'mfz1k2'], [3, '']]);

    const recorded = path.join(REPO_ROOT, 'tests', 'captures', 'fixtures', 'demo', 'artifacts');
    const saved = fs.readdirSync(recorded).map((folder) => JSON.parse(fs.readFileSync(path.join(recorded, folder, 'artifact.json'), 'utf8')) as LocalArtifact);
    expect(saved.length).toBeGreaterThan(0);
    const [first] = saved;
    sameOver(artifactsCopy.summarizeLocalArtifact, artifacts.summarizeLocalArtifact, [
      ...saved.map((artifact): [LocalArtifact] => [artifact]),
      [{ ...first, versions: [], original: { kind: 'web', url: 'https://example.com/', bytes: 1, savedAt: '2026-10-05T13:18:47.000Z' } }],
      [{ ...first, original: { kind: 'image', file: 'one.png', bytes: 1, savedAt: '2026-10-05T13:18:47.000Z' } }],
      [{ ...first, original: null, published: { url: 'https://example.com/', version: 1, form: 'page', files: ['index.html'], publishedAt: '2026-10-05T13:18:47.000Z' } }],
    ]);
  });

  it('draws the steps of a card', () => {
    const column = (id: string, position: number, more: Partial<routeCopy.StepColumn> = {}): routeCopy.StepColumn => ({
      id, position, name: id, color: '#123456', icon: null, role: null, is_archived: false, is_ghost: false, ...more,
    });
    const board = [
      column('done', 5, { role: 'done', icon: 'check' }), column('todo', 0, { role: 'todo' }), column('plan', 1), column('build', 2, { icon: 'hammer' }),
      column('review', 3), column('old', 4, { is_archived: true }), column('ghost', 6, { is_ghost: true }),
    ];
    const boards = [
      board,
      board.filter((candidate) => candidate.role === null),
      board.filter((candidate) => candidate.role !== null),
      board.map((candidate) => (candidate.role === null ? candidate : { ...candidate, is_ghost: true })),
      [],
    ];
    const ends: Array<string | null> = [null, 'plan', 'review', 'gone'];
    const states = new Set<string>();
    for (const columns of boards) {
      expect(routeCopy.boardEnds(columns)).toStrictEqual(route.boardEnds(columns));
      for (const swimlaneId of ['todo', 'plan', 'build', 'review', 'old', 'done', 'gone']) {
        for (const archivedAt of [null, '2026-10-05T13:18:47.000Z']) {
          for (const start of ends) {
            for (const last of ends) {
              for (const skipped of [[], ['build'], ['plan', 'build', 'review']]) {
                const task = { swimlane_id: swimlaneId, archived_at: archivedAt, route_start_swimlane_id: start, route_last_swimlane_id: last, skipped_swimlane_ids: skipped };
                const steps = routeCopy.routeSteps(columns, task);
                expect(steps).toStrictEqual(route.routeSteps(columns, task));
                expect(routeCopy.taskPlace(columns, task)).toBe(route.taskPlace(columns, task));
                for (const step of steps) states.add(step.state);
              }
            }
          }
        }
      }
    }
    expect([...states].sort()).toEqual(['ahead', 'current', 'done', 'skipped']);
  });

  it('writes a cost and a span', () => {
    const costs = sameOver(sessionCopy.formatCost, session.formatCost, [[0], [-1], [Number.NaN], [Infinity], [0.004], [0.01], [2.12], [1234.567]]);
    expect(new Set(costs).size).toBe(5);
    const second = 1000;
    const minute = 60 * second;
    const hour = 60 * minute;
    const day = 24 * hour;
    sameOver(sessionCopy.formatSpan, session.formatSpan, [
      [-5], [0], [499], [500], [59.6 * second], [minute], [37 * minute + 37 * second], [hour], [hour + 59 * minute], [hour + 30 * second],
      [day], [9 * day + 9 * hour], [day + 5 * minute],
    ]);
  });

  it('puts the same script into a board', () => {
    expect(reporterCopy.boardHeightReporter()).toBe(reporter.boardHeightReporter('*'));
    sameOver(reporterCopy.beforeBodyEnd, reporter.beforeBodyEnd, [
      ['<html><body>one</body></html>', '<i>'], ['<BODY>one</BODY>', '<i>'], ['a</body>b</body>c', '<i>'], ['no end', '<i>'], ['', '<i>'], ['\u0130\u0130</body>', '<i>'],
    ]);
  });
});

describe('the answers in demo/from-app are the app\'s', () => {
  it.each(['default-config.json', 'sample-answers.json', 'completed-task-report.json'])('%s', (name) => {
    const answers = computedAnswers();
    expect(Object.keys(answers)).toContain(name);
    const text = fs.readFileSync(path.join(REPO_ROOT, 'demo', 'from-app', name), 'utf8');
    const committed: unknown = JSON.parse(text);
    expect(committed, `demo/from-app/${name} is not what the app answers now: see the head of demo/from-app/record.mts`).toStrictEqual(answers[name]);
    // The order of the keys reaches the page's script.
    expect(JSON.stringify(committed)).toBe(JSON.stringify(answers[name]));
  });
});

describe('the demo without src/', () => {
  it('loads nothing from it', async () => {
    const specs = fs.readdirSync(path.join(REPO_ROOT, 'tests', 'demo')).filter((name) => name.endsWith('.spec.ts')).map((name) => `tests/demo/${name}`);
    const scenes = fs.readdirSync(path.join(REPO_ROOT, 'tests', 'captures', 'features')).map((name) => `tests/captures/features/${name}`);
    const pageParts = ['artifacts-entry.ts', 'choreography-entry.ts', 'replay-emulator-entry.ts'].map((name) => `demo/${name}`);
    const bundled = await build({
      absWorkingDir: REPO_ROOT,
      entryPoints: ['tests/captures/helpers/marketing-fixture.ts', 'tests/captures/helpers/demo-artifacts.ts', 'tests/captures/helpers/demo-task-report.ts', 'demo/build.mts', 'demo/parts-entry.ts', ...pageParts, ...specs, ...scenes],
      bundle: true, write: false, metafile: true, outdir: 'never-written', platform: 'node', format: 'esm', packages: 'external', logLevel: 'silent',
      loader: { '.svg': 'text' },
    });
    const loaded = Object.keys(bundled.metafile.inputs);
    expect(loaded).toContain('tests/captures/helpers/demo-dataset.ts');
    expect(loaded.filter((file) => file.startsWith('src/'))).toEqual([]);
  });
});

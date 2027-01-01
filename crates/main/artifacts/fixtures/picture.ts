/** The pictures of a page: the steps of a motion check, and what is asked of a page on the way to its picture. */
import { END_ENTRANCES_SCRIPT, HOLD_LOOPS_SCRIPT } from '../../../../src/main/artifacts/local/board-frames';
import { clickScript, motionStepsOf, stripBitmap, wheelScript, type MotionStep } from '../../../../src/main/artifacts/local/motion-steps';
import * as still from '../../../../src/main/artifacts/local/artifact-still';
import type { LocalArtifact } from '../../../../src/shared/types';

type Talk = (guest: unknown, ...values: unknown[]) => Promise<unknown>;
const hidden = still as unknown as {
  BOARD_DRAWN_SCRIPT: string;
  VIDEOS_LOADED_SCRIPT: string;
  FRAME_SETTLED_SCRIPT: string;
  drawnVersion: (artifact: LocalArtifact, asked?: number | 'original') => unknown;
  frameName: (url: string) => string;
  boardDrawn: Talk;
  showWholeBoard: Talk;
  pictureRect: Talk;
  runSteps: Talk;
};

/** What a page answers, in the order it is asked. A `{ throws }` fails instead. */
interface Page {
  main: unknown[];
  frames?: { url: string; answers: unknown[] }[];
  /** For each picture that is taken: its size, or a failure. */
  pictures?: ([width: number, height: number] | { throws: string })[];
  /** The app ends with the first picture. */
  closes?: boolean;
}

function answered(answers: unknown[]): unknown {
  const answer = answers.shift() ?? null;
  if (typeof answer === 'object' && answer !== null && 'throws' in answer) throw new Error(String(answer.throws));
  return answer;
}

function guestOf(page: Page, log: unknown[]): unknown {
  const frameOf = (url: string, answers: unknown[]) => {
    const left = [...answers];
    return { url, framesInSubtree: [] as unknown[], executeJavaScript: async (script: string) => { log.push([url, script]); return answered(left); } };
  };
  const mainFrame = frameOf('main', page.main);
  mainFrame.framesInSubtree.push(mainFrame, ...(page.frames ?? []).map((frame) => frameOf(frame.url, frame.answers)));
  const pictures = [...(page.pictures ?? [])];
  return {
    mainFrame,
    isDestroyed: () => page.closes === true && log.some((entry) => Array.isArray(entry) && entry[0] === 'picture'),
    executeJavaScript: mainFrame.executeJavaScript,
    capturePage: async (rect?: unknown) => {
      log.push(['picture', rect ?? null]);
      const [width, height] = answered(pictures) as [number, number];
      return { isEmpty: () => width === 0, getSize: () => ({ width, height }) };
    },
  };
}

type Ask =
  | ['drawn', playing: boolean]
  | ['whole-board', purpose: string]
  | ['rect', target: unknown]
  | ['steps', steps: MotionStep[], target: unknown];

interface Taken { label: string; image: { getSize: () => { width: number; height: number } }; lateMs?: number }

/** Asks the page one thing, and tells what was run on it on the way. */
async function pageTalk(page: Page, ask: Ask): Promise<unknown> {
  const log: unknown[] = [];
  const guest = guestOf(page, log);
  const run = async (): Promise<unknown> => {
    switch (ask[0]) {
      case 'drawn': return hidden.boardDrawn(guest, ask[1]);
      case 'whole-board': return hidden.showWholeBoard(guest, (width: number, height: number) => { log.push(['resize', { width, height }]); }, ask[1]);
      case 'rect': return hidden.pictureRect(guest, ask[1] ?? undefined);
      case 'steps': {
        const taken = await hidden.runSteps(guest, ask[1], ask[2] ?? undefined) as Taken[] | object;
        // How late is real time here, so only that it was late is kept.
        return Array.isArray(taken) ? taken.map(({ label, image, lateMs }: Taken) => ({ label, ...image.getSize(), ...(lateMs ? { late: true } : {}) })) : taken;
      }
    }
  };
  try {
    return { answer: (await run()) ?? null, log };
  } catch (error) {
    // The word for a failed picture is made from Electron's texts. Ours come from the protocol, and are other ones.
    const { name, message, stepIndex, reason } = error as Error & { stepIndex?: number; reason?: string };
    return { error: { name, message, ...(stepIndex === undefined ? {} : { stepIndex }), ...(reason === undefined || name === 'PictureCaptureFailed' ? {} : { reason }) }, log };
  }
}

const BOARD = 'http://127.0.0.1:5000/a/token/v1/index.html';
const board = (...answers: unknown[]) => [{ url: 'http://127.0.0.1:5000/other', answers: [] }, { url: BOARD, answers }];
const placed = (...frames: object[]): string => JSON.stringify(frames);
const shown = placed({ src: 'http://127.0.0.1:5000/other', x: 0, y: 0, zoom: 1, shown: 10 }, { src: BOARD, x: 10, y: 20, zoom: 0.5, shown: 5000 }, { src: 'about:blank', x: 1, y: 1, zoom: 1, shown: 0 });
const SIZE = [1280, 900];
const steps = (...list: MotionStep[]): MotionStep[] => list;

const TALKS: [Page, Ask][] = [
  [{ main: [BOARD], frames: board(true, null, null, true) }, ['drawn', false]],
  [{ main: [BOARD], frames: board(true, null, true) }, ['drawn', true]],
  [{ main: [BOARD], frames: board({ throws: 'gone' }, { throws: 'gone' }, { throws: 'gone' }, { throws: 'gone' }) }, ['drawn', false]],
  [{ main: [null], frames: board() }, ['drawn', false]],
  [{ main: [{ throws: 'gone' }] }, ['drawn', true]],
  [{ main: ['http://127.0.0.1:5000/nowhere'], frames: board() }, ['drawn', false]],
  ...['card', 'board', 'copy'].flatMap((purpose): [Page, Ask][] => [
    [{ main: [900, 800, purpose === 'copy' ? [800, 562] : [1280, 900], true] }, ['whole-board', purpose]],
    [{ main: [null, null] }, ['whole-board', purpose]],
  ]),
  [{ main: [700, 1280] }, ['whole-board', 'copy']],
  [{ main: [1000, null, [1280, 700], [1280, 1000], true] }, ['whole-board', 'board']],
  [{ main: [0, -5] }, ['whole-board', 'copy']],
  [{ main: ['900', 'x'] }, ['whole-board', 'copy']],
  [{ main: [900, { throws: 'gone' }] }, ['whole-board', 'copy']],
  [{ main: [900, 800, { throws: 'gone' }] }, ['whole-board', 'copy']],
  [{ main: [] }, ['rect', null]],
  [{ main: [SIZE] }, ['rect', { x: 100, y: 50, width: 200, height: 80 }]],
  [{ main: [SIZE] }, ['rect', { x: 5000, y: 50, width: 40, height: 40 }]],
  [{ main: [['1280', 900.5]] }, ['rect', { x: 100, y: 850, width: 200, height: 80 }]],
  [{ main: ['no size'] }, ['rect', { x: 0, y: 0, width: 200, height: 80 }]],
  [{ main: [[]] }, ['rect', { x: 0, y: 0, width: 200, height: 80 }]],
  [{ main: [shown, SIZE], frames: board([100, 40, 200, 80]) }, ['rect', { selector: '.price"; alert(1)' }]],
  [{ main: [shown], frames: board('invalid') }, ['rect', { selector: '((' }]],
  ...[null, 'missing', [0, 0, 0, 10], [0, 0, 10, -1], [0, 0, 10], [0, 0, 10, '10'], { x: 1 }].map((answer): [Page, Ask] => [{ main: [shown], frames: board(answer) }, ['rect', { selector: '\u2028\\é🎨\n' }]]),
  [{ main: [shown], frames: board({ throws: 'gone' }) }, ['rect', { selector: '.x' }]],
  [{ main: [shown] }, ['rect', { selector: '.x' }]],
  [{ main: ['[]'], frames: board() }, ['rect', { selector: '.x' }]],
  [{ main: [7], frames: board() }, ['rect', { selector: '.x' }]],
  [{ main: [placed({ src: BOARD, x: 0, y: 0, zoom: 1, shown: 0 })], frames: board([0, 0, 10, 10]) }, ['rect', { selector: '.x' }]],
  [{ main: [placed({ src: BOARD, x: 0.5, y: -40.25, zoom: 1.5, shown: 7 }, { src: 'http://127.0.0.1:5000/other', x: 0, y: 0, zoom: 1, shown: 7 }), SIZE], frames: board([10.2, 30, 33.3, 44.4]) }, ['rect', { selector: '.x' }]],
  [{ main: [true, BOARD, true, true], frames: board('ok'), pictures: [[1280, 700], [1280, 700], [1280, 700]] }, ['steps', steps({ picture: 'rest' }, { click: '#go' }, { wait: 1 }, { picture: 'opened' }, { picture: 'closed' }), null]],
  [{ main: [true, BOARD], frames: board('missing'), pictures: [[1280, 700]] }, ['steps', steps({ picture: 'rest' }, { wait: 0 }, { click: '#go' }, { picture: 'after' }), null]],
  [{ main: [BOARD], frames: board('invalid') }, ['steps', steps({ wheel: { selector: '((', deltaX: 0, deltaY: 1.5, shiftKey: true } }), null]],
  [{ main: [BOARD, true], frames: board(null), pictures: [[1, 1]] }, ['steps', steps({ wheel: { deltaX: -0, deltaY: 100, shiftKey: false } }, { picture: 'x' }), null]],
  [{ main: [null], frames: board() }, ['steps', steps({ click: '#go' }, { picture: 'x' }), null]],
  [{ main: [BOARD], frames: board({ throws: 'gone' }) }, ['steps', steps({ click: '#go' }, { picture: 'x' }), null]],
  [{ main: [SIZE, true, shown, BOARD, true, shown], frames: board([100, 100, 200, 100], 'ok', [100, 400, 200, 100]), pictures: [[132, 82], [132, 82]] }, ['steps', steps({ picture: 'rest' }, { click: '#go' }, { picture: 'moved' }), { selector: '#card' }]],
  [{ main: [SIZE, true, shown], frames: board(null) }, ['steps', steps({ wait: 0 }, { picture: 'after' }), { selector: '.none' }]],
  [{ main: [SIZE, true, { throws: 'gone' }], frames: board(null) }, ['steps', steps({ picture: 'after' }), { selector: '.none' }]],
  [{ main: [SIZE, true], frames: board() }, ['steps', steps({ picture: 'after' }), { x: 5000, y: 0, width: 1, height: 1 }]],
  [{ main: [true], pictures: [[0, 0]] }, ['steps', steps({ picture: 'after' }, { picture: 'more' }), null]],
  [{ main: [true], pictures: [{ throws: 'UnknownVizError' }, [10, 10]] }, ['steps', steps({ picture: 'again' }), null]],
  [{ main: [true], pictures: Array.from({ length: 5 }, () => ({ throws: 'UnknownVizError' })) }, ['steps', steps({ picture: 'never' }), null]],
  [{ main: [true, true, true], pictures: [[10, 10], { throws: 'UnknownVizError' }, { throws: 'UnknownVizError' }, [20, 10], [30, 10]] }, ['steps', steps({ picture: 'first' }, { picture: 'late' }, { picture: 'after' }), null]],
  [{ main: [true], pictures: [{ throws: 'UnknownVizError' }, [10, 10]], closes: true }, ['steps', steps({ picture: 'closing' }), null]],
];

const many = (count: number, step: unknown): unknown[] => Array.from({ length: count }, () => step);
const picture = { picture: 'rest' };
const STEPS: unknown[] = [
  null, 'steps', {}, 5, [], many(25, { wait: 1 }), [...many(18, { wait: 1 }), ...many(6, picture)], many(7, picture), [{ wait: 1 }],
  [null], [[]], ['wait'], [{}], [{ wait: 1, click: 'a' }], [picture, { nap: 3 }], [picture, { nap: null }],
  ...[0, 3000, 3001, -1, 1.5, '5', null, 2.0].map((wait) => [{ wait }, picture]),
  [{ wait: 3000 }, { wait: 3000 }, { wait: 2000 }, picture], [{ wait: 3000 }, { wait: 3000 }, { wait: 2001 }, picture],
  ...[' .go ', '', '  ', 5, null, 'a'.repeat(500), 'a'.repeat(501), '🎨'.repeat(250), '🎨'.repeat(251), '\ufeff.go\u00a0'].map((click) => [{ click }, picture]),
  ...[
    { deltaY: 100 }, { deltaX: -5000 }, { deltaX: 5001 }, { deltaY: -5000.5 }, { deltaX: 0, deltaY: 0 }, {}, null, 'x', [], [1], { deltaY: '5' }, { deltaX: null, deltaY: 1.5 }, { deltaX: 1, deltaY: 'x' },
    { deltaY: 1, selector: ' .x ' }, { deltaY: 1, selector: null }, { deltaY: 1, selector: '' }, { deltaY: 1, selector: 5 }, { deltaY: 1, shiftKey: true }, { deltaY: 1, shiftKey: 'yes' }, { deltaY: 1, more: 2 },
  ].map((wheel) => [{ wheel }, picture]),
  ...[' B7 panned ', '', ' ', 'a'.repeat(60), 'a'.repeat(61), 7, null].map((label) => [{ picture: label }]),
];

const pixels = (count: number, first: number): number[] => Array.from({ length: count * 4 }, (_, index) => (first + index) % 256);
type Frame = { width: number; height: number; pixels: number[] };
const FRAMES: Frame[][] = [
  [], [{ width: 2, height: 3, pixels: pixels(6, 1) }], [{ width: 2, height: 1, pixels: pixels(2, 1) }, { width: 1, height: 4, pixels: pixels(4, 90) }, { width: 3, height: 2, pixels: pixels(6, 200) }],
];

type CacheStep = ['keep', key: string, still: string] | ['get', key: string];
const get = (...keys: string[]): CacheStep[] => keys.map((key) => ['get', key]);
const CACHES: [number, number, CacheStep[]][] = [
  [2, 1000, [['keep', 'a', '1'], ['keep', 'b', '2'], ['keep', 'c', '3'], ...get('a', 'b', 'c')]],
  [10, 10, [['keep', 'a', 'xxxx'], ['keep', 'b', 'xxxx'], ['keep', 'c', 'xxxxxxxx'], ...get('a', 'b', 'c')]],
  [10, 5, [['keep', 'a', 'xx'], ['keep', 'big', 'x'.repeat(50)], ...get('a', 'big'), ['keep', 'b', 'y'], ...get('big', 'b')]],
  [10, 10, [['keep', 'a', 'xxxxxx'], ['keep', 'b', 'xx'], ['keep', 'a', 'xxx'], ...get('a', 'b'), ['keep', 'c', 'xxxxxx'], ...get('a', 'b', 'c')]],
];

const version = (number: number, more: object = {}) => ({ number, savedAt: `2026-12-10T10:00:0${number}.000Z`, bytes: 10, ...more });
const artifact = (values: object = {}): LocalArtifact => ({
  id: 'aaaaaaaaaaaa', taskId: 'task-1', name: 'Pricing', kind: 'canvas', original: null, versions: [version(1), version(3), version(2)], nextVersion: 4,
  createdAt: '2026-12-10T10:00:00.000Z', updatedAt: '2026-12-10T10:00:00.000Z', ...values,
}) as unknown as LocalArtifact;
const original = (kind: string, more: object = {}) => ({ kind, savedAt: '2026-12-09T10:00:00.000Z', bytes: 10, ...more });
const pdf = artifact({ versions: [version(1), version(2, { pdf: 'report.pdf' })] });
const VERSIONS: [LocalArtifact, (number | 'original')?][] = [
  [artifact()], [artifact(), 1], [artifact(), 9], [artifact(), 'original'], [pdf], [pdf, 1], [pdf, 2], [artifact({ versions: [] })], [artifact({ versions: [version(1, { savedAt: 'garbled' })] })],
  ...['web', 'claude', 'figma', 'pdf', 'image', 'video', 'audio', 'text', 'document', 'file'].flatMap((kind): [LocalArtifact, (number | 'original')?][] => {
    const held = original(kind, kind === 'pdf' ? { file: 'a.pdf' } : {});
    return [[artifact({ original: held, versions: [] })], [artifact({ original: held }), 'original']];
  }),
];

export const pictures = {
  'motion-steps': { call: motionStepsOf, inputs: STEPS.map((raw) => [raw]) },
  'step-scripts': {
    call: (step: MotionStep) => ('click' in step ? clickScript(step.click) : 'wheel' in step ? wheelScript(step.wheel) : null),
    inputs: ([{ click: '[aria-pressed] + "x\\' }, { wheel: { deltaX: 0, deltaY: 100, shiftKey: false } }, { wheel: { selector: '.a\u0007\u007f"', deltaX: -0.5, deltaY: 5000, shiftKey: true } }] as MotionStep[]).map((step) => [step]),
  },
  'page-scripts': { call: () => [END_ENTRANCES_SCRIPT, HOLD_LOOPS_SCRIPT, hidden.BOARD_DRAWN_SCRIPT, hidden.VIDEOS_LOADED_SCRIPT, hidden.FRAME_SETTLED_SCRIPT], inputs: [[]] },
  'motion-strips': {
    call: (frames: Frame[]) => {
      const { width, height, bitmap } = stripBitmap(frames.map((frame) => ({ width: frame.width, height: frame.height, bitmap: Buffer.from(frame.pixels) })));
      return { width, height, pixels: bitmap.toString('hex') };
    },
    inputs: FRAMES.map((frames) => [frames]),
  },
  'kept-stills': {
    call: (count: number, characters: number, steps: CacheStep[]) => {
      const cache = still.keptStillCache(count, characters);
      return steps.map((step) => (step[0] === 'get' ? cache.get(step[1]) ?? null : void cache.keep(step[1], step[2]) ?? null));
    },
    inputs: CACHES,
  },
  'drawn-versions': { call: (held: LocalArtifact, asked: number | 'original' | null) => hidden.drawnVersion(held, asked ?? undefined), inputs: VERSIONS.map(([held, asked]) => [held, asked ?? null]) },
  'frame-names': {
    call: (url: string) => hidden.frameName(url),
    inputs: ['http://127.0.0.1:53245/a/token/v1.r/frames/plan%20card.html', 'http://127.0.0.1/a/t/v1/a/b.html?x=1#y', 'http://127.0.0.1/a/t/v1/', 'http://127.0.0.1/viewer/index.html', 'http://127.0.0.1/a/t/v1/%ff', 'http://127.0.0.1/a/t/v1/%C3%A9%2Fx', 'http://127.0.0.1/a//v1/x', 'https://example.com/a/b/c/d', 'http://localhost/a/t/v1/x', 'not a url', 'about:srcdoc'].map((url) => [url]),
  },
};
/** Recorded below `newer/`: a failed picture was asked for twice in 0.74.0. */
export const pageTalks = { 'page-talks': { call: pageTalk, inputs: TALKS } };

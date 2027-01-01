// Plays the whole page, viewer.ts, in a stand-in browser. Each scenario is a list of steps, and what is
// recorded is all that can be seen from outside: answers, events, requests, and the page itself.
import { TOKEN, play, type Scenario, type Step } from './page';

// viewer.ts keeps its state in the module, so each scenario loads one of its own.
const LOADS: (() => Promise<unknown>)[] = [
  () => import('../../../../../src/artifact-viewer/viewer.ts?0'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?1'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?2'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?3'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?4'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?5'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?6'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?7'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?8'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?9'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?10'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?11'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?12'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?13'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?14'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?15'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?16'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?17'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?18'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?19'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?20'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?21'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?22'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?23'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?24'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?25'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?26'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?27'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?28'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?29'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?30'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?31'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?32'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?33'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?34'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?35'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?36'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?37'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?38'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?39'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?40'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?41'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?42'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?43'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?44'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?45'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?46'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?47'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?48'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?49'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?50'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?51'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?52'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?53'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?54'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?55'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?56'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?57'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?58'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?59'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?60'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?61'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?62'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?63'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?64'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?65'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?66'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?67'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?68'),
  () => import('../../../../../src/artifact-viewer/viewer.ts?69'),
];

const QUERY = `?a=${TOKEN}&keep=1&theme=light&background=%23102030&dot=nocolor`;
const board = (file: string, width: number, more: object = {}): object => ({ file, title: `Board ${file}`, width, ...more });
const canvasFile = (...boards: object[]): string => JSON.stringify({ boards });
const TWO = canvasFile(board('a.html', 800), board('in/b c.html', 1200, { options: [{ label: 'One' }, { label: 'Two' }] }));
const THREE = canvasFile(board('in/b c.html', 1200, { options: [{ label: 'One', picked: true }] }), board('a.html', 800), board('w.html', 400, { fidelity: 'wireframe' }));
const TALL = canvasFile(board('a.html', 300));
const digest = (files: Record<string, string | null>): string => JSON.stringify({ files });
const SAME = digest({ 'a.html': '1', 'in/b c.html': '2' });
const CHANGED = digest({ 'a.html': '1', 'in/b c.html': '3', 'w.html': '4' });
const PICTURE = 'data:image/png;base64,AAAA';

const call = (command: string, ...values: unknown[]): Step => ({ do: 'call', command, with: values });
const show = (request: unknown): Step => call('show', request);
const advance = (wait: number): Step => ({ do: 'advance', wait });
const answer = (url: string, status: number | 'cut', text = ''): Step => ({ do: 'answer', url, status, text });
const load = (nth: number): Step => ({ do: 'load', on: 'iframe', nth });
const post = (from: number | 'stranger', data: unknown): Step => ({ do: 'message', from, data });
const height = (from: number, value: unknown, own = false): Step => post(from, { kngBoardHeight: value, ...(own ? { kngOwnChange: true } : {}) });
const painted = (from: number): Step => post(from, { kngBoardPainted: true });
const pointer = (type: string, on: string, x: number, y: number, more: object = {}): Step => ({ do: 'event', type, on, pointerId: 1, button: 0, clientX: x, clientY: y, ...more });
const click = (on: string, x: number, y: number, detail = 1, nth = 0): Step[] => [
  pointer('pointerdown', on, x, y, { nth }), pointer('pointerup', on, x, y, { nth }), pointer('click', on, x, y, { nth, detail }),
];
const drag = (on: string, points: [number, number][], more: object = {}): Step[] => [
  pointer('pointerdown', on, ...points[0], more),
  ...points.slice(1).map(([x, y]) => pointer('pointermove', on, x, y, more)),
  pointer('pointerup', on, ...points[points.length - 1], more),
];
const wheel = (x: number, y: number, more: object = {}): Step => ({ do: 'event', type: 'wheel', on: 'canvas', deltaMode: 0, deltaX: x, deltaY: y, shiftKey: false, ctrlKey: false, metaKey: false, clientX: 300, clientY: 200, ...more });
const press = (key: string, more: object = {}, type = 'keydown'): Step => ({ do: 'event', type, on: 'canvas', key, code: '', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, repeat: false, ...more });
const page: Step = { do: 'page' };
const pump: Step = { do: 'pump' };

/** Shows a canvas of two boards and draws it. */
const opened: Step[] = [
  pump, { do: 'resize', width: 1000, height: 700 },
  show({ version: 1, kind: 'canvas', insets: { top: 50, bottom: 60 } }), answer('/v1/canvas.json', 200, TWO), answer('/d/', 200, SAME),
  load(0), height(0, 500), load(1), height(1, 900), painted(0), painted(1), advance(500),
];
const MARKS = [
  { number: 1, board: 0, rects: [{ x: 40, y: 50, width: 100, height: 60 }, { x: 700, y: 480, width: 400, height: 90 }] },
  { number: 2, board: 1, strokes: [[{ x: 10, y: 20 }, { x: 60.5, y: 90 }], [{ x: 5, y: 5 }]], pending: true },
  { number: 3, board: 1, rects: [{ x: 1300, y: 100, width: 10, height: 10 }, { x: 1, y: 'no', width: 1, height: 1 }], strokes: ['no', [{ x: -40, y: 400 }, { x: 90, y: 480 }, { y: 1 }]] },
  { number: 1.5, board: 0 }, { number: 4, board: 9, rects: [{ x: 0, y: 0, width: 5, height: 5 }] }, null,
];
const KEYS = { combos: { draw: 'D', select: 'V', box: 'B' }, zoom: { view: 'Shift+!', width: 'Mod+=', reset: '' }, toggleView: 'Mod+E', isMac: false };

const written: Scenario[] = [
  { query: QUERY, steps: [page, ...opened, page, call('fitWidth'), advance(400), call('fitView', false), advance(48), wheel(0, 40), advance(300), call('reset', true), advance(300), call('getView'), page] },
  { query: '', reducedMotion: true, steps: [pump, show({ version: 1 }), show(null), show({ version: 0 }), show({ version: 'original' }), call('setTheme', 'dark', { background: 'white', dot: 'bad', muted: '#123', border: 4 }), call('setTheme', 'no'), page] },
  { query: QUERY, steps: [pump, show({ version: 2, kind: 'canvas', revision: 'r9' }), answer('canvas.json', 404), show({ version: 2 }), answer('canvas.json', 500), show({ version: 2 }), answer('canvas.json', 'cut'), show({ version: 2 }), answer('canvas.json', 200, '{'), show({ version: 2 }), answer('canvas.json', 200, canvasFile()), show({ version: 3, revision: 'NO' }), show({ version: 4 }), answer('/v3/canvas.json', 200, TWO), answer('/v4/canvas.json', 404), advance(2000), page] },
  // One version after another, with boards kept, a digest that is late and one that never comes.
  { query: QUERY, steps: [...opened, show({ version: 2, kind: 'canvas' }), answer('/v2/canvas.json', 200, THREE), advance(100), answer('/d/', 200, CHANGED), page, load(3), load(2), painted(2), painted(3), height(1, 640), advance(400), page, show({ version: 3 }), answer('/v3/canvas.json', 200, TWO), advance(499), advance(1), page, advance(1600), page, load(0), height(0, 300), load(1), height(1, 310), advance(400), page] },
  { query: QUERY, steps: [...opened, call('setView', { x: -200, y: -700, zoom: 0.9 }), advance(300), show({ version: 2, kind: 'canvas', labels: { play: 'Spielen', live: ' ', copy: 'Kopie', playTip: 'x'.repeat(61) } }), answer('/v2/canvas.json', 200, THREE), show({ version: 3, kind: 'canvas' }), answer('/v3/canvas.json', 200, TWO), answer('/d/', 500), answer('/d/', 200, '{'), page, load(2), load(3), height(2, 800), height(3, 700), advance(200), advance(400), page] },
  // Beside the Original, and a page.
  { query: QUERY, steps: [pump, show({ version: 1, kind: 'page', beside: 'original', view: { x: 5, y: 6, zoom: 0.5, fit: 'width' } }), page, load(0), load(1), height(1, 2000), painted(0), height(0, 640), advance(600), call('reset'), advance(500), post(1, { kngBoardColor: '#fff' }), show({ version: 1, kind: 'page' }), page, load(0), advance(2000), post(0, { kngBoardColor: 'rgb(1, 2, 3)' }), post(0, { kngBoardColor: 'no color' }), post('stranger', { kngBoardColor: null }), page, { do: 'resize', width: 200, height: 0 }, show({ version: 'original' }), answer('original/canvas.json', 404), page] },
  { query: QUERY, steps: [...opened, show({ version: 2, pdf: 'a b.pdf', insets: { top: 900, bottom: -3 } }), answer('canvas.json', 404), page, call('setInsets', { top: 40, bottom: 20.5 }), call('getView'), call('fitView'), call('reset'), call('setView', { x: 1, y: 1, zoom: 1 }), call('zoomBy', 2), call('markPlaces'), call('showMarks'), call('glideTo', 1), press('0', { ctrlKey: true }), press('Enter'), page, show({ version: 1, kind: 'canvas' }), answer('/v1/canvas.json', 200, TALL), page, advance(1600), page] },
  // A picture of one board.
  { query: `${QUERY}&v=1&still=1&b=1`, steps: [{ do: 'resize', width: 600, height: 400 }, answer('canvas.json', 200, TWO), page, load(0), height(0, 900), post(0, { kngBoardColor: '#111' }), advance(800), page, call('fitView'), { do: 'resize', width: 300, height: 400 }] },
  { query: `${QUERY}&v=1&still=1&b=7`, steps: [answer('canvas.json', 200, TWO), page] },
  { query: `${QUERY}&v=original&still=1&r=ab1`, steps: [answer('canvas.json', 404), height(0, 420), load(0), page, advance(800)] },
  { query: `${QUERY}&v=0x2&pdf=x.pdf&still=1`, steps: [answer('canvas.json', 404), page] },
  { query: `${QUERY}&v=nope`, steps: [pump, page] },
  // Marks.
  { query: QUERY, steps: [...opened, call('setMarks', MARKS), page, call('markPlaces'), call('showMarks'), advance(16), advance(16), call('getView'), call('returnFromMarks'), call('returnFromMarks'), call('glideTo', 3), advance(500), page, call('glideTo', 2), call('glideTo', 1, true), page, pointer('contextmenu', 'board-shield', 150, 120), pointer('contextmenu', 'canvas', 5, 5), press('Escape'), pointer('contextmenu', 'mark-badge', 90, 110), pointer('pointerdown', 'mark-badge', 90, 110), call('setMarks', 'no'), call('showMarks'), page] },
  { query: QUERY, steps: [...opened, call('setMarks', MARKS), call('showMarks'), show({ version: 2, kind: 'canvas' }), answer('/v2/canvas.json', 200, THREE), answer('/d/', 200, SAME), call('returnFromMarks'), advance(2000), page] },
  // Draw, Select and Box.
  { query: QUERY, steps: [...opened, ...drag('board-shield', [[300, 200], [301, 201], [340, 230], [390, 260]]), pointer('pointerdown', 'canvas', 3, 300), pointer('pointermove', 'canvas', 500, 420), page, pointer('pointermove', 'canvas', 510, 600), pointer('pointerup', 'canvas', 510, 600), page, pointer('pointerdown', 'board-shield', 300, 200), pointer('pointermove', 'canvas', 340, 230, { pointerId: 2 }), pointer('pointermove', 'canvas', 340, 230), pointer('pointercancel', 'canvas', 340, 230), page] },
  { query: QUERY, steps: [...opened, call('setTool', 'select'), call('setTool', 'nonsense'), ...click('board-shield', 300, 200), ...click('board-shield', 300, 200, 2), pointer('dblclick', 'board-shield', 300, 200), page, press('Escape'), ...click('canvas', 4, 4), ...drag('board-shield', [[300, 200], [420, 260], [440, 640]]), page, ...drag('board-shield', [[300, 200], [300, 260]]), ...drag('board-shield', [[300, 200], [360, 260]], { button: 1 }), advance(300)] },
  { query: QUERY, steps: [...opened, call('setMarking', false), ...drag('canvas', [[300, 200], [302, 201], [400, 300]]), call('setMarking', undefined), press(' '), ...drag('board-shield', [[300, 200], [360, 160]]), press(' ', {}, 'keyup'), press(' '), { do: 'blurWindow' }, call('fitView'), advance(32), pointer('pointerdown', 'canvas', 10, 10, { button: 1 }), pointer('pointermove', 'canvas', 60, 40, { button: 1 }), pointer('pointermove', 'canvas', 90, 60, { button: 1 }), pointer('pointercancel', 'canvas', 90, 60, { button: 1 }), advance(300)] },
  // View only, and the keys.
  { query: QUERY, steps: [...opened, call('setToolKeys', KEYS), press('d'), press('d', { repeat: true }), press('1', { shiftKey: true, code: 'Digit1' }), press('!', { shiftKey: true, code: 'Digit1' }), press('=', { ctrlKey: true, code: 'Equal' }), press('-', { ctrlKey: true, code: 'Minus' }), press('0', { ctrlKey: true, code: 'Digit0' }), press('e', { ctrlKey: true }), press('Enter'), press('Enter', { shiftKey: true }), press('Enter', { on: 'board-action' }), press('x'), press('x', { ctrlKey: true }), call('setViewOnly', true), press('ArrowLeft'), press('ArrowRight', { repeat: true }), press('Enter'), press('Enter', { on: 'board-action' }), press('Escape', { repeat: true }), press('ArrowLeft', { altKey: true }), press('d'), ...click('board-shield', 300, 200), advance(400), ...click('board-shield', 300, 200), ...click('board-shield', 300, 200, 2), pointer('dblclick', 'canvas', 300, 200), advance(400), call('setToolKeys', null), call('setToolKeys', { combos: [] }), pointer('mouseup', 'canvas', 1, 1, { button: 3 }), pointer('mouseup', 'canvas', 1, 1), page] },
  // A live board, and what its page sends.
  { query: QUERY, steps: [...opened, ...click('board-action', 500, 80), page, post(0, { kngGesture: { kind: 'pan', dx: 10, dy: -20 } }), post(1, { kngGesture: { kind: 'pan', dx: 10, dy: -20 } }), post(0, { kngGesture: { kind: 'pan', dx: NaN, dy: 1 } }), post(0, { kngGesture: { kind: 'zoom', deltaY: -100, x: 40, y: 50 } }), post(0, { kngGesture: { kind: 'back' } }), post(0, { kngGesture: { kind: 'escape' } }), call('setLive', 1), call('setLive', 1), pointer('pointerdown', 'board-frame', 300, 200, { nth: 1 }), pointer('pointerdown', 'canvas', 300, 200), call('setLive', 0), call('setLive', 7), call('setLive', 0), call('setLive', 0.5), ...click('board-action board-copy', 400, 80, 1, 1), page] },
  // Play's tip.
  { query: QUERY, steps: [...opened, pointer('pointerenter', 'board-action', 500, 80), advance(399), advance(1), page, pointer('pointerleave', 'board-action', 500, 80), pointer('pointerenter', 'board-action', 500, 80), pointer('pointerdown', 'board-action', 500, 80), advance(500), { do: 'focus', on: 'board-action', nth: 1, visible: true }, page, { do: 'event', type: 'keydown', on: 'active', key: 'Escape' }, { do: 'focus', on: 'board-action board-copy', visible: true }, { do: 'focus', on: 'board-action', visible: true }, wheel(0, 30), { do: 'focus', on: 'board-action board-copy' }, { do: 'focus', on: 'board-action' }, page, pointer('pointerenter', 'board-action', 500, 80), advance(400), ...click('board-action', 500, 80), page] },
  // A board that turns tall, with the focus in its tab.
  { query: QUERY, steps: [...opened, { do: 'focus', on: 'board-action', visible: true }, height(0, 1800, true), page, call('zoomBy', 3), wheel(0, 900), page, call('zoomBy', -1), call('zoomBy', 0.1), height(0, 200, true), height(0, '7'), height(0, 1e9), height(0, NaN), page] },
  // A saved picture over the first board.
  { query: QUERY, steps: [...opened, call('showPicture', PICTURE), { do: 'picture', ok: true }, page, call('showPicture', PICTURE), call('showPicture', PICTURE), { do: 'picture', ok: true }, { do: 'picture', ok: false }, show({ version: 2 }), answer('/v2/canvas.json', 200, TALL), advance(500), call('showPicture', PICTURE), { do: 'picture', ok: true }, page, advance(2000), page, call('showPicture', PICTURE), { do: 'picture', ok: true }, show({ version: 3 }), answer('/v3/canvas.json', 500), page] },
  { query: QUERY, steps: [call('next'), call('next'), advance(20_000), call('next'), call('setLive', 0), advance(20_001), ...opened.slice(1), call('next'), wheel(0, 50), call('next'), advance(250), call('next'), wheel(10, 0, { ctrlKey: true }), wheel(0, -1, { deltaMode: 1, metaKey: true }), wheel(3, 1, { deltaMode: 1, shiftKey: true }), wheel(0, 1, { deltaMode: 2 }), call('next')] },
  // A mark's menu, opened by a right-click on the mark, and what closes it.
  { query: QUERY, steps: [...opened, call('setMarks', [...MARKS, { number: 8, board: 0, rects: [], strokes: [[]] }]), page, pointer('contextmenu', 'board-shield', 120, 170), press('Escape'), press('Escape'), pointer('contextmenu', 'board-shield', 88, 142), pointer('pointerdown', 'canvas', 5, 5), pointer('pointerup', 'canvas', 5, 5), pointer('contextmenu', 'board-shield', 120, 170), press('a'), press('a', {}, 'keyup'), pointer('contextmenu', 'board-shield', 120, 600, { nth: 1 }), show({ version: 2, pdf: 'x.pdf' }), answer('canvas.json', 404), pointer('contextmenu', 'canvas', 120, 170), { do: 'resize', width: 700, height: 500 }] },
  // Gestures whose board goes away before they end, and a box that is cancelled.
  { query: QUERY, steps: [...opened, call('setTool', 'select'), ...drag('board-shield', [[300, 200], [301, 201]]), pointer('pointerdown', 'board-shield', 300, 200), pointer('pointermove', 'canvas', 301, 201), pointer('pointermove', 'canvas', 380, 260, { pointerId: 9 }), pointer('pointermove', 'canvas', 380, 260), page, pointer('pointercancel', 'canvas', 380, 260), pointer('pointerdown', 'board-shield', 300, 600, { nth: 1 }), pointer('pointermove', 'canvas', 380, 660), show({ version: 2 }), answer('/v2/canvas.json', 200, TALL), advance(500), pointer('pointermove', 'canvas', 390, 5000), pointer('pointerup', 'canvas', 390, 5000), ...click('board-shield', 200, 200).slice(0, 2), show({ version: 3, pdf: 'x.pdf' }), answer('/v3/canvas.json', 404), pointer('click', 'canvas', 200, 200, { detail: 1 }), ...click('canvas', 200, 200), page] },
  { query: QUERY, steps: [...opened, pointer('pointerdown', 'board-shield', 300, 600, { nth: 1 }), pointer('pointermove', 'canvas', 380, 660), show({ version: 2 }), answer('/v2/canvas.json', 200, TALL), advance(500), pointer('pointermove', 'canvas', 390, 640), pointer('pointerup', 'canvas', 390, 640), page] },
  // A show replaced while it waits for digests, and a place on a board the next version does not have.
  { query: QUERY, steps: [...opened, call('setView', { x: 0, y: -900, zoom: 1 }), show({ version: 2 }), answer('/v2/canvas.json', 200, THREE), advance(100), show({ version: 3 }), answer('/v3/canvas.json', 200, TALL), advance(400), advance(200), page, load(0), load(1), load(2), height(2, 900), advance(2000), page] },
  { query: QUERY, steps: [...opened, call('setView', { x: 0, y: -900, zoom: 1 }), show({ version: 2, kind: 'canvas' }), answer('/v2/canvas.json', 200, TALL), answer('/d/', 200, CHANGED), load(2), height(2, 1500), advance(2000), call('getView'), page] },
  // An address without `keep`, whose viewer asks for no digest.
  { query: `?a=${TOKEN}`, steps: [pump, show({ version: 1 }), answer('canvas.json', 200, TWO), load(0), load(1), height(0, 400), height(1, 400), show({ version: 2 }), answer('canvas.json', 200, TWO), page, advance(2000), page] },
  // The zoom shortcuts.
  { query: QUERY, steps: [...opened, call('setToolKeys', KEYS), press('!', { shiftKey: true }), press('+', { ctrlKey: true }), press('+', { ctrlKey: true, repeat: true }), call('setToolKeys', { combos: { draw: 'x'.repeat(41), select: 7 }, zoom: 'no', isMac: true }), press('=', { ctrlKey: true }), call('setMarking', false), call('setToolKeys', { combos: { select: 'Mod+V' }, zoom: { reset: 'Mod+K' }, isMac: true }), press('v', { metaKey: true }), press('k', { metaKey: true })] },
  // Many shows that wait for the digest of the version on screen, which lands last.
  { query: QUERY, steps: [
    pump, { do: 'resize', width: 1000, height: 700 }, show({ version: 1, kind: 'canvas' }), answer('/v1/canvas.json', 200, TWO), load(0), height(0, 500), load(1), height(1, 900), painted(0), painted(1), advance(500),
    ...[2, 3, 4, 5, 6, 7].flatMap((version) => [show({ version }), answer(`/v${version}/canvas.json`, 200, THREE), answer(`/v${version}`, 200, SAME)]), answer('/v1', 200, SAME), page,
  ] },
  // A page in a window with no room, and in a very wide one.
  { query: QUERY, steps: [pump, ...[2500, 0, 96, 97].flatMap((width) => [{ do: 'resize', width, height: 700 }, show({ version: 1, kind: 'page' }), page])] },
  // What a board posts that is not what the viewer asked for, and colors from the boards that leave.
  { query: QUERY, steps: [
    ...opened, post(0, { kngBoardColor: '#fff' }), page, post(0, { kngBoardColor: null }), page, post(0, { kngBoardColor: undefined, kngBoardHeight: 333 }), post(0, { kngBoardColor: 7, kngBoardHeight: 334 }), post(0, { kngBoardColor: `#${'f'.repeat(80)}` }), post(0, { kngBoardColor: `#${'f'.repeat(79)}` }), page,
    post(0, 'x'), post(0, null), post(0, [{ kngBoardHeight: 335 }]), post(0, { kngBoardPainted: 1, kngBoardHeight: 600 }), post(0, { kngGesture: 'pan', kngBoardHeight: 700 }), post(0, { kngGesture: [1], kngBoardHeight: 710 }), post(0, { kngGesture: {}, kngBoardHeight: 720 }), post(0, { kngBoardHeight: 730, kngOwnChange: 1 }), page,
    show({ version: 2, reduceMotion: true }), answer('/v2/canvas.json', 200, THREE), answer('/v2', 404), post(0, { kngBoardColor: '#abc' }), post(1, { kngBoardColor: 'no color' }), page, advance(2000), call('fitWidth'), call('getView'), page,
    call('showPicture', 'data:image/jpeg;base64,AAAA'), { do: 'picture', ok: true }, page, call('showPicture', 'data:image/gif;base64,AAAA'), { do: 'picture', ok: true }, page,
  ] },
  // Lists and texts at their limits. A text is as long as its UTF-16 units.
  { query: QUERY, steps: [
    ...opened,
    call('setMarks', [
      { number: 1, board: 0, rects: ['no', ...Array.from({ length: 21 }, (_, index) => ({ x: 30 * index, y: 5, width: 10, height: 10 }))] },
      { number: 2, board: 1, strokes: ['no', ...Array.from({ length: 41 }, (_, index) => [{ x: 30 + index, y: 5 }])] },
      { number: 3, board: 1, strokes: [['no', ...Array.from({ length: 601 }, (_, index) => ({ x: index, y: 300 }))]] },
      ...Array.from({ length: 195 }, () => null), { number: 199, board: 0, rects: [{ x: 40, y: 300, width: 10, height: 10 }] }, null, { number: 201, board: 0, rects: [{ x: 80, y: 300, width: 10, height: 10 }] },
    ]), page,
    call('setToolKeys', { combos: { draw: '\u{1f3a8}'.repeat(21), select: 'v' } }), press('v'),
    show({ version: 2, revision: 'a1b2c3d4e5f6', labels: { play: '\u{1f3a8}'.repeat(30), copy: '\u{1f3a8}'.repeat(31) } }), answer('/v2', 200, TWO), answer('/d/', 'cut'), advance(2000), page, show({ version: 3, revision: 'a1b2c3d4e5f67' }),
  ] },
  // Keys and buttons that do nothing here, and a second pointer while the first one drags.
  { query: QUERY, steps: [
    ...opened, press(' ', { on: 'board-action' }), ...drag('board-shield', [[300, 200], [360, 160]]), press(' ', {}, 'keyup'), press('Enter', { altKey: true }), ...drag('board-shield', [[300, 200], [360, 260]], { button: 2 }), page,
    ...['draw', 'select'].flatMap((tool) => [call('setTool', tool), pointer('pointerdown', 'board-shield', 300, 200), pointer('pointermove', 'canvas', 340, 230), pointer('pointerdown', 'board-shield', 500, 300, { pointerId: 2 }), pointer('pointerup', 'canvas', 500, 300, { pointerId: 2 }), pointer('pointercancel', 'canvas', 500, 300, { pointerId: 2 }), pointer('pointermove', 'canvas', 390, 260), page, pointer('pointerup', 'canvas', 390, 260)]),
    pointer('pointerdown', 'canvas', 10, 10, { button: 1 }), pointer('pointermove', 'canvas', 60, 40, { button: 1 }), pointer('pointerdown', 'canvas', 90, 60, { button: 1, pointerId: 2 }), pointer('pointerup', 'canvas', 90, 60, { button: 1, pointerId: 2 }), pointer('pointermove', 'canvas', 70, 50, { button: 1 }), pointer('pointerup', 'canvas', 70, 50, { button: 1 }), page,
  ] },
  // A picture of the first of two boards, which never says its height, and what a picture leaves out.
  { query: `${QUERY}&v=1&still=1&b=12345`, steps: [
    { do: 'resize', width: 600, height: 400 }, answer('canvas.json', 200, TWO), load(1), height(1, 700), post(1, { kngBoardColor: '#222' }), page, pointer('pointerenter', 'board-action', 500, 80), advance(400), { do: 'focus', on: 'board-action', visible: true }, pointer('contextmenu', 'canvas', 5, 5),
    call('setMarks', MARKS), call('showMarks'), call('returnFromMarks'), call('markPlaces'), load(0), page, advance(699), advance(1), page,
  ] },
  // A picture that failed stays so, whatever is shown after it.
  { query: `${QUERY}&v=1&still=1`, steps: [answer('canvas.json', 500), page, show({ version: 2 }), answer('canvas.json', 200, TWO), load(0), height(0, 300), advance(800), page] },
  { query: `${QUERY}&v=1&still=1`, steps: [answer('canvas.json', 200, TWO), show({ version: 2 }), load(0), height(0, 300), advance(800), page] },
  { query: `?a=${TOKEN.toUpperCase()}`, steps: [pump, show({ version: 1 }), page] },
  // A browser that cannot move a frame without loading it again.
  { query: QUERY, cannotMove: true, steps: [...opened, show({ version: 2, kind: 'canvas' }), answer('/v2/canvas.json', 200, THREE), answer('/v2', 200, SAME), load(2), painted(2), advance(2000), page] },
];

/** The dots while the Designer works. Kept apart, so that the mixed ones after the list above stay the same. */
const designer: Scenario[] = [
  // What the first word after a load shows, a fade, and a turn that starts inside one.
  { query: QUERY, steps: [...opened, call('setDesignerWorking', true, false), page, call('setDesignerWorking', false, false), page, advance(499), page, advance(1), page, call('setDesignerWorking', true, false), call('setDesignerWorking', false, false), advance(200), call('setDesignerWorking', true, false), page, advance(600), page, call('setDesignerWorking', false, false), advance(300), call('setDesignerWorking', false, false), page, advance(300), page, advance(200), page] },
  { query: QUERY, steps: [call('setDesignerWorking', false, false), page, call('setDesignerWorking', true, false), page, call('setDesignerWorking', 'yes', false), page, call('setDesignerWorking', 1), advance(500), page] },
  // With less motion there is no fade and no breath, and Animations can be switched while it works.
  { query: QUERY, reducedMotion: true, steps: [call('setDesignerWorking', true), page, call('setDesignerWorking', true, false), page, call('setDesignerWorking', true, true), page, call('setDesignerWorking', false, true), page, call('setDesignerWorking', true, false), call('setDesignerWorking', false, true), page, advance(500), page] },
  { query: `${QUERY}&accent=%23abcdef`, steps: [page, call('setTheme', 'light', { accent: 'white' }), page, call('setTheme', 'light', { accent: 'no color' }), call('setTheme', 'dark', { dot: '#222' }), page] },
];

/** Steps picked at random, the same ones on every run. */
function mixed(seed: number): Scenario {
  let state = seed * 7919 + 1;
  const random = (): number => {
    state = Math.imul(state ^ (state >>> 15), 0x2c1b3c6d) + 0x6d2b79f5 | 0;
    return ((state ^ (state >>> 13)) >>> 0) / 4294967296;
  };
  const whole = (below: number): number => Math.floor(random() * below);
  const pick = <Item>(items: readonly Item[]): Item => items[whole(items.length)];
  const on = (): string => pick(['canvas', 'board-shield', 'board-shield', 'board-action', 'board-action board-copy', 'mark-badge', 'board-title', 'board', 'board-beside-shield']);
  const spot = (): [number, number] => [whole(1000), whole(700)];
  let version = 1;
  const kinds: (() => Step[])[] = [
    () => { version += 1; return [show({ version: pick([version, version, 'original']), ...pick([{ kind: 'canvas' }, { kind: 'canvas' }, {}, { kind: 'page' }, { pdf: 'x.pdf' }]), ...(random() < 0.2 ? { beside: 'original' } : {}), ...(random() < 0.2 ? { view: { x: whole(400) - 300, y: -whole(900), zoom: random() * 2, ...(random() < 0.4 ? { fit: pick(['view', 'width']) } : {}) } } : {}), ...(random() < 0.3 ? { insets: { top: whole(80), bottom: whole(80) } } : {}) })]; },
    () => [answer('canvas.json', pick([200, 200, 200, 200, 404, 500]), pick([TWO, THREE, TALL]))],
    () => [answer('/d/', pick([200, 200, 200, 404]), pick([SAME, CHANGED]))],
    () => [answer('canvas.json', 200, pick([TWO, THREE])), answer('/d/', 200, SAME), load(0), load(1), load(2)],
    () => [load(whole(4)), load(whole(4))],
    () => [painted(whole(4)), painted(whole(4))],
    () => [height(whole(4), whole(1800) + 60, random() < 0.4), height(whole(4), whole(700) + 60)],
    () => [advance(pick([16, 40, 130, 260, 700, 1600]))],
    () => [call(pick(['fitView', 'fitWidth', 'reset', 'getView', 'markPlaces', 'returnFromMarks', 'showMarks']))],
    () => [call(pick(['fitView', 'fitWidth', 'reset']), pick([true, false]))],
    () => [call('setView', { x: whole(900) - 600, y: whole(900) - 800, zoom: random() * 3, ...(random() < 0.3 ? { fit: pick(['view', 'width', 'no']) } : {}) })],
    () => [call('setTool', pick(['draw', 'select', 'none'])), call('setMarking', random() < 0.8)],
    () => [call('setViewOnly', random() < 0.4)],
    () => [call('setMarks', MARKS.slice(whole(3)))],
    () => [call('glideTo', 1 + whole(3))],
    () => [call('setLive', pick([0, 1, 2, null]))],
    () => [call('zoomBy', 0.3 + random() * 2)],
    () => [call('setInsets', { top: whole(90), bottom: whole(90) })],
    () => [{ do: 'resize', width: 300 + whole(1200), height: 200 + whole(900) }],
    () => [wheel(whole(200) - 100, whole(400) - 200, { ctrlKey: random() < 0.3, clientX: whole(1000), clientY: whole(700) })],
    () => drag(on(), [spot(), spot(), spot()], { nth: whole(3), button: pick([0, 0, 0, 1]) }),
    () => drag(on(), [spot(), spot(), spot()], { nth: whole(3) }),
    () => click(on(), ...spot(), 1, whole(3)),
    () => [pointer('dblclick', on(), ...spot(), { nth: whole(3) })],
    () => [pointer('contextmenu', on(), ...spot(), { nth: whole(3) })],
    () => [pointer(pick(['pointerenter', 'pointerleave']), 'board-action', 1, 1, { nth: whole(3) }), advance(pick([100, 400]))],
    () => [{ do: 'focus', on: pick(['board-action', 'board-action board-copy']), nth: whole(3), visible: random() < 0.6 }],
    () => [press(pick([' ', 'Escape', 'Enter', '0', '=', '-', 'ArrowLeft']), { ctrlKey: random() < 0.4 }), press(' ', {}, 'keyup')],
    () => [call('showPicture', pick([PICTURE, null])), { do: 'picture', ok: random() < 0.8 }],
    () => [post(whole(4), { kngGesture: { kind: pick(['pan', 'zoom', 'escape']), dx: whole(80) - 40, dy: whole(80) - 40, deltaY: whole(200) - 100, x: whole(300), y: whole(300) } })],
  ];
  const steps = seed % 3 === 0 ? [pump] : [...opened];
  while (steps.length < 130) steps.push(...pick(kinds)());
  return { query: QUERY, steps: [...steps.slice(0, 70), page, ...steps.slice(70), page] };
}

const scenarios = [...written, ...Array.from({ length: LOADS.length - written.length - designer.length }, (_, seed) => mixed(seed)), ...designer];

export const viewerRecordings = {
  viewer: {
    call: (index: number, scenario: Scenario): Promise<unknown[]> => play(LOADS[index], scenario),
    inputs: scenarios.map((scenario, index): [number, Scenario] => [index, scenario]),
  },
  'number-of': {
    call: (text: string): string => String(Number(text)),
    inputs: ['', ' ', '7', ' 12 ', '-3.5', '+4', '.5', '5.', '1e3', '1e400', '-0', '0x1F', '0X1f', '-0x1', '0b101', '0o17', '0x', '0b2', 'Infinity', '-Infinity', 'infinity', 'inf', 'NaN', 'nan', '1_000', '1,5', '12px', '1e', '--1', '+-1', '1 2', '99999999999999999999', '0x20000000000001', '0x20000000000003', '0x200000000000011', '0b1' + '0'.repeat(52) + '1' + '0'.repeat(200), '0b1' + '0'.repeat(52) + '1' + '0'.repeat(200) + '1', '0x' + 'f'.repeat(300)].map((text): [string] => [text]),
  },
};

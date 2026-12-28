/**
 * The dev tools' view of the terminals. The original fills its list only in a development build, which the
 * recorder does not make, so each case puts its terminals in the list itself. Reading it has no such check.
 */
import * as grids from '../../../../../../src/renderer/utils/terminal-grid-registry';
import { onPage, type FakeNode, type FakePage, type OpenPage } from './fake-page';

interface FakeTerminal {
  sessionId: string | null;
  element: string | null;
  cols: number;
  rows: number;
  /** Each row's text and whether it goes on from the one above. Null for a row the terminal does not have. */
  lines: ([string, boolean] | null)[];
  viewportRow?: number;
  isAlternate?: boolean;
  scroll?: [number, number];
  /** Reading its text fails. */
  isGone?: boolean;
}

// The recorder exports this name too.
const { registered } = grids as unknown as { registered: Map<string, unknown> };

function terminalOn(page: OpenPage, { element, cols, rows, lines, viewportRow, isAlternate, scroll, isGone }: FakeTerminal) {
  const active = {
    length: lines.length,
    viewportY: viewportRow ?? 0,
    type: isAlternate ? 'alternate' : 'normal',
    cursorX: 4,
    cursorY: 2,
    getLine: (row: number) => {
      const line = lines[row];
      return line ? { isWrapped: line[1], translateToString: (_trimRight: boolean, start: number, end: number) => line[0].slice(start, end) } : undefined;
    },
  };
  return {
    cols, rows,
    element: page.maybe(element) ?? undefined,
    get buffer() { if (isGone) throw new Error('the terminal is gone'); return { active }; },
    _core: scroll && { buffers: { active: { scrollTop: scroll[0], scrollBottom: scroll[1] } } },
  };
}

/** Everything the dev tools can ask of these terminals. */
function read(data: FakePage, terminals: FakeTerminal[], sessions: string[], targets: (string | null)[]) {
  return onPage(data, (page) => {
    registered.clear();
    terminals.forEach((terminal, index) => registered.set(`term-${index + 1}`, { terminal: terminalOn(page, terminal), sessionId: terminal.sessionId }));
    try {
      return [
        grids.readTerminalGrids(),
        sessions.map(grids.readTerminalGridRows),
        sessions.map(grids.readSessionScrollRegion),
        sessions.map(grids.readSessionTerminalRect),
        targets.map((target) => grids.sessionIdOfTerminalTarget(page.maybe(target))),
      ];
    } finally {
      registered.clear();
    }
  });
}

type Rect = FakeNode['rect'];
/** A terminal's element in a part of the app, with its viewport and its cells. */
const mounted = (id: string, place: string | null, host: Rect, viewport: Rect | null, screen: Rect | null): FakeNode[] => [
  { id: `${id}-host`, tag: 'DIV', matches: place ? [place] : [], rect: host },
  { id, tag: 'DIV', parent: `${id}-host` },
  ...(viewport ? [{ id: `${id}-viewport`, tag: 'DIV', parent: id, matches: ['.xterm-viewport'], rect: viewport }] : []),
  ...(screen ? [{ id: `${id}-screen`, tag: 'DIV', parent: id, matches: ['.xterm-screen'], rect: screen }] : []),
];
const page: FakePage = {
  nodes: [
    ...mounted('board', '#window-layer-root', [0, 0, 100.5, 60.4], [0, 0, 100, 50], [3, 4, 95.6, 48.2]),
    // The cells end 5.5 pixels before the room for them does.
    ...mounted('monitor', '#monitor-detail-layer-root', [0, 0, 100, 60.5], [0, 0, 100, 50], [3, 4, 84.5, 48.5]),
    ...mounted('command', '#command-terminal-layer-root', [0, 0, 80, 40], [0, 0, 80.5, 40], [0, 0, 70.25, 40]),
    ...mounted('panel', '[data-testid="terminal-session-pane"]', [0, 0, 0, 0], null, [0, 0, 0, 0]),
    ...mounted('nowhere', null, [1, 2, 3, 4], [0, 0, 30, 10], null),
  ],
};
const text: FakeTerminal['lines'] = [['zero', false], ['one   more', true], ['   ', false], null, ['two \u00a0', false], ['     past the columns', true]];
const terminal = (sessionId: string | null, element: string | null, more: Partial<FakeTerminal> = {}): FakeTerminal => ({ sessionId, element, cols: 5, rows: 3, lines: text, ...more });
const targets = [null, 'board', 'board-host', 'board-screen', 'monitor-viewport', 'command', 'panel-screen', 'nowhere'];

export default {
  'terminal-grids': {
    call: read,
    inputs: [
      [page, [], ['one'], targets],
      [page, [
        terminal('one', 'board', { viewportRow: 1, isAlternate: true, scroll: [0, 2] }), terminal('two', 'monitor', { viewportRow: 3 }), terminal('three', 'command', { rows: 0, scroll: [1, 1] }),
        terminal(null, 'nowhere'), terminal('four', null),
      ], ['one', 'two', 'three', 'four', 'gone'], targets],
      // A session with two terminals, of which the first shows nothing, and one with an empty id.
      [page, [terminal('one', 'panel'), terminal('one', 'board', { rows: 2 }), terminal('', 'monitor'), terminal('two', 'command', { isGone: true })], ['one', '', 'two'], targets],
      [page, [terminal('one', null, { isGone: true }), terminal('one', 'nowhere'), terminal('one', 'monitor')], ['one'], targets],
    ] as [FakePage, FakeTerminal[], string[], (string | null)[]][],
  },
};

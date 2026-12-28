/**
 * What is played in the original and in the port, from the cases of the `tests/ui/command-terminal*.spec.ts` files.
 * `scripts/port-walk.ts` says how. TypeScript, because a browser runs it.
 */
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';
import { pair, terminal } from '../../fixtures/record/rows';

const USUAL: Answers = {
  'sessions.waitForCommandTerminalRestore': { ok: true },
  'sessions.listCommandTerminalHistory': { ok: [] },
  'sessions.killTransient': { ok: null },
  'sessions.setTransientBranch': { ok: null },
  'browser.getCommandTerminalState': { ok: null },
  'browser.setCommandTerminalState': { ok: null },
  'git.worktreeHead': { ok: { branch: 'main', sha: 'abc1234' } },
  'config.set': { ok: null },
  'window.captureRegion': { ok: null },
};
const drawn = (draw: string, name: string, state: State, steps: Step[] = [], answers: Answers = {}): Walk => ({
  name, draw, state, steps, answers: { ...USUAL, ...answers }, moves: true,
});
const panel = (name: string, state: State, steps?: Step[], answers?: Answers) => drawn('Panel', name, state, steps, answers);

const SLOTS = [1, 2, 3, 4];
/** This many terminals run, and their agents have drawn. */
const runs = (count: number, more: State = {}): State => {
  const slots = SLOTS.slice(0, count);
  return { sessions: slots.map((slot) => terminal(slot)), pairs: slots.map((slot) => pair(slot)), firstOutput: slots.map((slot) => `s${slot}`), ...more };
};
/** One runs in a project that no other walk has. */
const alone = (projectId: string): State => ({ project: projectId, sessions: [terminal(1, { projectId })], pairs: [pair(1, { projectId })], firstOutput: ['s1'] });
const BRANCHES: Answers = { 'git.listBranches': { ok: [{ name: 'main', local: true }, { name: 'other', local: true }] } };
const started = (slot: number, change: object = {}): Answers => ({
  'sessions.spawnTransient': { ok: { session: terminal(slot), slot: `slot-${slot}`, branch: 'main', ...change } },
});
const earlier = (agentSessionId: string, label: string | null, firstPrompt: string | null, endedAt: string) => ({ agentSessionId, label, firstPrompt, agentName: 'claude', endedAt });
const HISTORY = [
  earlier('a1', 'Fix the login page', 'the login page is broken', '2026-01-02T11:58:00.000Z'),
  earlier('a2', null, 'Write the release notes for the next version of the app', '2026-01-02T08:00:00.000Z'),
  earlier('a3', 'Tidy the tests', null, '2026-01-01T09:00:00.000Z'),
  earlier('a4', null, null, '2025-12-20T09:00:00.000Z'),
];
const WITH_HISTORY: Answers = { 'sessions.listCommandTerminalHistory': { ok: HISTORY } };
const long = Array.from({ length: 60 }, (_, index) => earlier(`long-${index}`, `Conversation ${index}`, null, new Date(Date.UTC(2026, 0, 1, 12) - index * 3_600_000).toISOString()));
const removed = (slot: number, change: object = {}): Step => ({ set: { push: ['sessions.onRemoved', `s${slot}`, terminal(slot, change), 'p'] } });
const railed = (width: number, collapsed: boolean): State => ({ config: { commandTerminalRail: { width, collapsed } } });
const drag = (from: string, ...places: [number, number][]): Step[] => [{ down: from }, ...places.map((place): Step => ({ moveTo: place }))];
const edge = (name: string) => `command-terminal-panel-resize-${name}`;
const frame = (slot: number) => `css:[data-testid="command-terminal-window"]@${slot - 1}`;
/** The kebab has no test id of its own. */
const KEBAB = 'css:[data-testid="command-bar-header"] [aria-label="Actions"]';
const FAIL = 'Something went wrong there';
const SHORTCUTS = [
  { id: 'one', label: 'Open Editor', icon: 'code', command: 'code .', display: 'both', source: 'team' },
  { id: 'two', label: 'Run Tests', icon: 'play', command: 'npm test {{branchName}}', display: 'menu', source: 'local' },
];

const OWNER = 'command-terminal::p::slot-1';
const PICTURE = 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
const TAKEN = 'CommandTerminalSlotTakenError: That terminal slot is taken';
const LINKED: State = { open: [OWNER], guests: [OWNER] };
/** One terminal, with the panel here. */
const placed = (x: number, y: number, w: number, h: number, more: object = {}): State => ({ config: { commandTerminalPanelByShape: { one: { x, y, w, h, maximized: false } }, ...more } });
const swapTo = (slot: number): Step[] => [{ down: 'command-bar-header' }, { moveTo: [12, 4] }, { moveInto: `command-bar-header@${slot - 1}` }];
const SHELL: Answers = { 'sessions.startShell': { ok: terminal(1, { id: 'shell-1', transient: false, commandTerminalSlot: undefined, commandTerminalBranch: undefined, shellFor: { kind: 'command-terminal', slot: 'slot-1' } }) } };
/** Two of them, the second one first, and neither has half. */
const LAYOUT = {
  version: 1, focusedTaskId: 'slot-2', tileTreeRect: { x: 0, y: 0, w: 1, h: 1 },
  tileTree: { kind: 'split', direction: 'horizontal', sizes: [0.4, 0.6], children: [{ kind: 'leaf', taskId: 'slot-2' }, { kind: 'leaf', taskId: 'slot-1' }] },
  windows: ['slot-2', 'slot-1'].map((taskId, index) => ({
    taskId, kind: 'command-terminal', title: '', geometry: { x: index * 0.4, y: 0, w: 0.4 + index * 0.2, h: 1 }, restoreGeometry: null, state: 'tiled',
  })),
};

const empty: Walk[] = [
  panel('empty: the target takes the focus', {}),
  panel('empty: with earlier ones', {}, [], WITH_HISTORY),
  panel('empty: a click starts one', {}, [{ click: 'command-terminal-start-new' }, { set: { sessions: [terminal(1)] } }, { set: { firstOutput: ['s1'] } }], started(1)),
  panel('empty: Enter starts one', {}, [{ key: 'Enter' }]),
  panel('empty: an Enter that is held starts none', {}, [{ key: 'Enter', repeats: true }, { key: ' ', repeats: true }]),
  panel('empty: a start that fails', {}, [{ click: 'command-terminal-start-new' }], { 'sessions.spawnTransient': { error: FAIL } }),
  panel('empty: a start that fails after the panel is hidden', {}, [{ click: 'command-terminal-start-new' }, { click: 'command-terminal-panel-hide' }, { wait: 400 }], { 'sessions.spawnTransient': { error: FAIL, after: 300 } }),
  panel('empty: a start that lands after the panel is open again', {}, [
    { click: 'command-terminal-start-new' }, { click: 'command-terminal-panel-hide' }, { set: { isVisible: true } }, { wait: 500 },
  ], { 'sessions.spawnTransient': { ...started(1)['sessions.spawnTransient'], after: 400 } }),
  panel('empty: an earlier one resumes', {}, [{ click: 'command-terminal-earlier-row@1' }], { ...WITH_HISTORY, ...started(1) }),
  panel('empty: no project', { project: null }),
  panel('empty: a phone starts one', {}, [{ set: { sessions: [terminal(1)], pairs: [pair(1)] } }]),
];

const held: Walk[] = [
  panel('start: a slot that is taken gives the next one', {}, [
    { click: 'command-terminal-start-new' }, { answers: started(2) }, { wait: 300 },
  ], { 'sessions.spawnTransient': { error: 'CommandTerminalSlotTakenError: That terminal slot is taken', after: 100 } }),
  panel('start: Add terminal shows it while it starts', runs(1), [{ click: 'command-terminal-new' }]),
  panel('start: Add terminal, and it lands', runs(1), [{ click: 'command-terminal-new' }, { set: { sessions: [terminal(1), terminal(2)], firstOutput: ['s1', 's2'] } }], started(2)),
  panel('start: a slot between two others', { ...runs(3), sessions: [terminal(1), terminal(3)], pairs: [pair(1), pair(3)] }, [{ click: 'command-terminal-new' }]),
  panel('start: four are enough', runs(4), [{ moveOn: 'command-terminal-new' }, { wait: 500 }, { click: 'command-terminal-new' }], WITH_HISTORY),
  panel('start: beside the branch it aimed for', {}, [{ click: 'command-terminal-start-new' }], started(1, { branch: 'other', checkoutError: 'Your changes would be overwritten' })),
  panel('start: a prompt that waits', { launches: ['prompt-1'] }, [], started(1)),
  panel('start: two prompts beside one', { ...runs(1), launches: ['prompt-1', 'prompt-2'] }),
  panel('start: a prompt with no room', { ...runs(4), launches: ['prompt-1'] }),
  panel('start: every slot is taken', {}, [{ click: 'command-terminal-start-new' }, { wait: 300 }], { 'sessions.spawnTransient': { error: 'CommandTerminalSlotTakenError: That terminal slot is taken' } }),
  panel('start: one to bring to the front', { ...runs(3), reveal: 's2' }),
];

const shapes: Walk[] = [
  ...SLOTS.map((count) => panel(`shape: ${count} run`, runs(count))),
  panel('shape: working, waiting and resting', runs(4, { activity: { s1: 'thinking', s2: 'idle', s3: 'permission' } })),
  panel('shape: queued and resuming', { sessions: [terminal(1, { status: 'queued' }), terminal(2, { resuming: true })], pairs: [pair(1), pair(2)] }),
  panel('shape: with names', { ...runs(2), sessions: [terminal(1, { commandTerminalLabel: 'A name that is far too long for the header of a terminal that stands beside another one' }), terminal(2, { commandTerminalLabel: 'Short' })] }),
  panel('shape: a saved place', runs(2, { config: { commandTerminalPanelByShape: { two: { x: 0.1, y: 0.1, w: 0.85, h: 0.7, maximized: false } } } })),
  panel('stop: one of two', runs(2), [{ click: 'command-bar-terminate-button@1' }, removed(2), { set: { sessions: [terminal(1)] } }]),
  panel('stop: the last one hides the panel', runs(1), [{ click: 'command-bar-terminate-button' }, removed(1), { set: { sessions: [] } }]),
  panel('stop: it takes its time', runs(2), [{ click: 'command-bar-terminate-button' }, { wait: 300 }], { 'sessions.killTransient': { ok: null, after: 200 } }),
  panel('stop: it fails', runs(2), [{ click: 'command-bar-terminate-button' }], { 'sessions.killTransient': { error: FAIL } }),
  panel('stop: the tip', runs(1), [{ moveOn: 'command-bar-terminate-button' }, { wait: 500 }]),
  panel('end: one that ends by itself closes', runs(3), [{ ...removed(2) }, { set: { sessions: [terminal(1), terminal(3)] } }]),
  panel('end: one that moves to another account stays', runs(2), [removed(2, { commandTerminalRespawn: true }), { set: { sessions: [terminal(1), terminal(2, { id: 'n2' })], pairs: [pair(1), pair(2, { sessionId: 'n2' })] } }]),
  panel('end: the agent exits before it drew', { ...runs(1), firstOutput: [] }, [{ set: { push: ['sessions.onExit', 's1', 1, 'p', false] } }]),
];

const panels: Walk[] = [
  panel('panel: maximize and back', runs(2), [{ click: 'command-terminal-panel-maximize' }, { moveOn: 'command-terminal-panel-maximize' }, { wait: 500 }, { click: 'command-terminal-panel-maximize' }]),
  panel('panel: a double click on its header', runs(1), [{ doubleClick: 'command-terminal-panel-header' }]),
  panel('panel: the keys', runs(1), [{ key: 'Mod+Shift+M' }, { key: 'Mod+Shift+M' }, { key: 'Mod+Shift+W' }]),
  panel('panel: its button hides it', runs(1), [{ moveOn: 'command-terminal-panel-hide' }, { wait: 500 }, { click: 'command-terminal-panel-hide' }]),
  panel('panel: a click beside it', runs(1), [{ down: 'command-window-backdrop' }, { up: true }, { click: 'command-window-backdrop' }]),
  panel('panel: Escape stays', runs(1), [{ key: 'Escape' }]),
  panel('panel: moved by its header', runs(2), [...drag('command-terminal-panel-header', [20, 10], [60, 40]), { up: true }]),
  panel('panel: a move that is let go', runs(2), [...drag('command-terminal-panel-header', [60, 40]), { key: 'Escape' }, { up: true }]),
  panel('panel: moved past the edge', runs(1), [...drag('command-terminal-panel-header', [900, -700]), { up: true }]),
  ...['n', 'e', 's', 'w', 'ne', 'nw', 'se', 'sw'].map((name) => panel(`panel: sized by ${name}`, runs(1), [...drag(edge(name), [30, 20], [-40, -30]), { up: true }])),
  panel('panel: sized below its least', runs(4), [...drag(edge('se'), [-900, -700]), { up: true }]),
  panel('panel: a size that is let go', runs(2), [...drag(edge('e'), [60, 0]), { key: 'Escape' }, { up: true }]),
  panel('panel: hidden by its button while it is sized', runs(1), [
    ...drag(edge('e'), [-120, 0]), { click: 'command-terminal-panel-hide' }, { set: { isVisible: true } }, { key: 'Mod+Shift+M' }, { up: true },
  ]),
  panel('panel: hidden by the key while it is sized', runs(1), [...drag(edge('e'), [-120, 0]), { key: 'Mod+Shift+W' }, { set: { isVisible: true } }, { key: 'Mod+Shift+M' }, { up: true }]),
  panel('panel: pops out', runs(1), [{ click: 'command-terminal-panel-pop-out' }], { 'popOut.open': { ok: true } }),
  panel('panel: pops out, and that fails', runs(1), [{ click: 'command-terminal-panel-pop-out' }], { 'popOut.open': { error: FAIL } }),
  panel('panel: stays while one starts', { ...runs(1) }, [{ click: 'command-terminal-new' }, { moveOn: 'command-terminal-panel-pop-out' }, { wait: 500 }, { click: 'command-terminal-panel-pop-out' }]),
  panel('panel: hides and shows again', runs(2), [{ set: { isVisible: false } }, { set: { isVisible: true } }]),
  panel('panel: another project', runs(2), [{ set: { project: 'q' } }]),
];

const tiles: Walk[] = [
  panel('expand: and restore', runs(3), [{ click: 'command-bar-expand@1' }, { wait: 400 }, { click: 'command-bar-expand@1' }, { wait: 400 }]),
  panel('expand: from a row, and another one', runs(3), [{ click: 'command-bar-expand' }, { click: 'command-terminal-running-expand@2' }, { wait: 400 }]),
  panel('expand: and that one stops', runs(2), [{ click: 'command-bar-expand' }, { click: 'command-bar-terminate-button' }, { set: { sessions: [terminal(2)] } }]),
  panel('expand: and add one', runs(2), [{ click: 'command-bar-expand' }, { click: 'command-terminal-new' }]),
  panel('focus: a press on another one', runs(2), [{ press: `${frame(2)}` }, { press: `${frame(1)}` }]),
  panel('seam: dragged', runs(2), [...drag('css:[data-testid^="tile-splitter"]', [20, 0], [50, 0]), { up: true }]),
  panel('seam: evened by a double click', runs(2), [...drag('css:[data-testid^="tile-splitter"]', [50, 0]), { up: true }, { doubleClick: 'css:[data-testid^="tile-splitter"]' }]),
  panel('seam: in a panel at its least, and in one that grew again', runs(2), [
    ...drag('css:[data-testid^="tile-splitter"]', [60, 0]), { up: true }, ...drag(edge('e'), [-900, 0]), { up: true }, ...drag('css:[data-testid^="tile-splitter"]', [40, 0]), { up: true },
    ...drag(edge('e'), [150, 0]), { up: true }, ...drag('css:[data-testid^="tile-splitter"]', [-300, 0]), { up: true },
  ]),
  panel('expand: smaller than two need, and restore', runs(2), [{ click: 'command-bar-expand' }, { wait: 400 }, ...drag(edge('se'), [-900, -300]), { up: true }, { click: 'command-bar-expand' }, { wait: 400 }]),
  panel('expand: add one to a panel that is too small for it', runs(1), [...drag(edge('se'), [-900, -700]), { up: true }, { click: 'command-terminal-new' }, { wait: 400 }]),
  panel('swap: two of them', runs(2), [
    { down: 'command-bar-header' }, { moveTo: [12, 4] }, { moveInto: 'command-bar-header@1' }, { up: true }, { wait: 400 },
  ], { 'window.captureRegion': { ok: 'data:image/gif;base64,R0lGODlhAQABAAAAACw=' } }),
  panel('swap: without a picture', runs(2), [{ down: 'command-bar-header' }, { moveTo: [12, 4] }, { moveInto: 'command-bar-header@1' }, { up: true }, { wait: 400 }]),
  panel('swap: Escape puts them back', runs(3), [{ down: 'command-bar-header' }, { moveTo: [12, 4] }, { moveInto: 'command-bar-header@2' }, { key: 'Escape' }, { up: true }, { wait: 400 }]),
  panel('swap: let go over nothing', runs(2), [{ down: 'command-bar-header' }, { moveTo: [12, 4] }, { moveTo: [-700, 30] }, { up: true }, { wait: 400 }]),
];

const history: Walk[] = [
  panel('earlier: newest first', runs(1), [
    // The row's frame first: it looks whether the name is cut when the pointer comes in.
    { hover: 'css:div:has(> [data-agent-session-id="a2"])' }, { moveOn: 'command-terminal-earlier-row@1' }, { wait: 500 },
  ], WITH_HISTORY),
  panel('earlier: a long list scrolls', runs(1), [{ scroll: ['command-terminal-earlier', 900] }, { scroll: ['command-terminal-earlier', 5000] }], { 'sessions.listCommandTerminalHistory': { ok: long } }),
  panel('earlier: resumed beside a used one', { ...runs(1), sessions: [terminal(1, { hasUserInput: true })] }, [{ click: 'command-terminal-earlier-row' }], WITH_HISTORY),
  panel('earlier: resumed in place', runs(1), [{ click: 'command-terminal-earlier-row' }], WITH_HISTORY),
  panel('earlier: a resume that is refused', { ...runs(1), sessions: [terminal(1, { hasUserInput: true })] }, [{ click: 'command-terminal-earlier-row' }], { ...WITH_HISTORY, 'sessions.spawnTransient': { error: 'conversation-gone' } }),
  panel('earlier: four run already', { ...runs(4), sessions: SLOTS.map((slot) => terminal(slot, { hasUserInput: true })) }, [
    { click: 'command-terminal-earlier-row' }, { rightClick: 'command-terminal-earlier-row' }, { key: 'Escape' },
  ], WITH_HISTORY),
  panel('earlier: its menu', runs(1), [{ rightClick: 'command-terminal-earlier-row' }, { press: 'page' }, { rightClick: 'command-terminal-earlier-row@1' }, { click: 'command-terminal-earlier-menu-resume' }], WITH_HISTORY),
  panel('earlier: renamed', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-rename' }, { type: 'Another name' }, { key: 'Enter' },
    { answers: { 'sessions.listCommandTerminalHistory': { ok: [{ ...HISTORY[0], label: 'Another name' }, ...HISTORY.slice(1)] } } }, { set: { push: ['sessions.onCommandTerminalHistoryChanged', 'p'] } },
  ], { ...WITH_HISTORY, 'sessions.renameCommandTerminalHistory': { ok: true } }),
  panel('earlier: a rename that is let go', runs(1), [{ rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-rename' }, { type: 'Another name' }, { key: 'Escape' }], WITH_HISTORY),
  panel('earlier: a rename that fails', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-rename' }, { type: 'Another name' }, { key: 'Enter' },
  ], { ...WITH_HISTORY, 'sessions.renameCommandTerminalHistory': { error: FAIL } }),
  panel('earlier: a rename that main refuses', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-rename' }, { type: 'Another name' }, { key: 'Enter' }, { wait: 200 },
  ], { ...WITH_HISTORY, 'sessions.renameCommandTerminalHistory': { ok: false, after: 100 } }),
  panel('earlier: a name field whose row scrolls away', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-rename' }, { type: 'Typed name' }, { scroll: ['command-terminal-earlier', 5000] }, { key: 'Enter' }, { scroll: ['command-terminal-earlier', 0] },
  ], { 'sessions.listCommandTerminalHistory': { ok: long }, 'sessions.renameCommandTerminalHistory': { ok: true } }),
  panel('earlier: a name field whose row scrolls away and comes back', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-rename' }, { type: 'Typed name' }, { scroll: ['command-terminal-earlier', 1200] }, { scroll: ['command-terminal-earlier', 0] }, { key: 'Escape' },
  ], { 'sessions.listCommandTerminalHistory': { ok: long } }),
  panel('earlier: removed', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-remove' }, { answers: { 'sessions.listCommandTerminalHistory': { ok: HISTORY.slice(1) } } },
    { click: 'command-terminal-earlier-remove-confirm' }, { set: { push: ['sessions.onCommandTerminalHistoryChanged', 'p'] } },
  ], { ...WITH_HISTORY, 'sessions.removeCommandTerminalHistory': { ok: true } }),
  panel('earlier: a removal that is let go', runs(1), [{ rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-remove' }, { key: 'Escape' }], WITH_HISTORY),
  panel('earlier: a removal that fails', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-remove' }, { click: 'command-terminal-earlier-remove-confirm' },
  ], { ...WITH_HISTORY, 'sessions.removeCommandTerminalHistory': { error: FAIL } }),
  panel('earlier: a removal that main refuses', runs(1), [
    { rightClick: 'command-terminal-earlier-row' }, { click: 'command-terminal-earlier-menu-remove' }, { click: 'command-terminal-earlier-remove-confirm' },
  ], { ...WITH_HISTORY, 'sessions.removeCommandTerminalHistory': { ok: false } }),
  panel('search: another project starts with none', runs(1), [
    { focus: 'command-terminal-earlier-search' }, { type: 'the' }, { wait: 300 }, { set: { project: 'q', sessions: [terminal(1), terminal(1, { id: 'q1', projectId: 'q' })], pairs: [pair(1), pair(1, { projectId: 'q', sessionId: 'q1' })] } }, { set: { isVisible: true } }, { wait: 300 },
  ], { ...WITH_HISTORY, 'sessions.searchCommandTerminalHistory': { ok: { indexingOff: false, hits: [] } } }),
  panel('search: names, then what was said', runs(1), [{ focus: 'command-terminal-earlier-search' }, { type: 'the' }, { wait: 600 }, { click: 'command-terminal-earlier-search-clear' }], {
    ...WITH_HISTORY, 'sessions.searchCommandTerminalHistory': { ok: { indexingOff: false, hits: [{ agentSessionId: 'a4', snippet: 'and then the cat sat down', matchStart: 9, matchEnd: 12 }] } },
  }),
  panel('search: while it looks', runs(1), [{ focus: 'command-terminal-earlier-search' }, { type: 'zebra' }, { wait: 600 }], WITH_HISTORY),
  panel('search: an answer that comes too late', runs(1), [
    { focus: 'command-terminal-earlier-search' }, { type: 'cat' }, { wait: 300 },
    { answers: { 'sessions.searchCommandTerminalHistory': { ok: { indexingOff: false, hits: [{ agentSessionId: 'a3', snippet: 'a dog ran by', matchStart: 2, matchEnd: 5 }] } } } },
    { type: 'dog' }, { wait: 300 }, { wait: 600 }, { type: 'dogs' }, { wait: 100 }, { type: 'do' }, { wait: 300 },
  ], { ...WITH_HISTORY, 'sessions.searchCommandTerminalHistory': { ok: { indexingOff: false, hits: [{ agentSessionId: 'a4', snippet: 'the cat sat', matchStart: 4, matchEnd: 7 }] }, after: 700 } }),
  panel('search: nothing', runs(1), [{ focus: 'command-terminal-earlier-search' }, { type: 'zebra' }, { wait: 600 }, { key: 'Escape' }], { ...WITH_HISTORY, 'sessions.searchCommandTerminalHistory': { ok: { indexingOff: false, hits: [] } } }),
  panel('search: with indexing off', runs(1), [{ focus: 'command-terminal-earlier-search' }, { type: 'zebra' }, { wait: 600 }], { ...WITH_HISTORY, 'sessions.searchCommandTerminalHistory': { ok: { indexingOff: true, hits: [] } } }),
];

const rail: Walk[] = [
  panel('rail: made wider', runs(2), [...drag('command-terminal-rail-edge', [20, 0], [60, 0]), { up: true }], WITH_HISTORY),
  panel('rail: wider than it can be', runs(1), [...drag('command-terminal-rail-edge', [400, 0]), { up: true }]),
  panel('rail: held at its least', runs(1), [...drag('command-terminal-rail-edge', [-130, 0]), { up: true }]),
  panel('rail: folded by a drag, and opened by one', runs(2), [
    ...drag('command-terminal-rail-edge', [-130, 0], [-230, 0]), { up: true }, ...drag('command-terminal-rail-edge', [100, 0], [240, 0]), { up: true },
  ], WITH_HISTORY),
  panel('rail: Escape puts it back', runs(1), [...drag('command-terminal-rail-edge', [60, 0]), { key: 'Escape' }, { up: true }]),
  panel('rail: folded and opened by its button', runs(3), [{ moveOn: 'command-terminal-rail-toggle' }, { wait: 500 }, { click: 'command-terminal-rail-toggle' }, { click: 'command-terminal-rail-toggle' }], WITH_HISTORY),
  panel('rail: folded in a panel that fills the area', runs(2), [{ click: 'command-terminal-panel-maximize' }, { click: 'command-terminal-rail-toggle' }, { click: 'command-terminal-rail-toggle' }]),
  panel('rail: folded, with what the agents do', runs(4, { ...railed(300, true), activity: { s1: 'thinking', s2: 'idle', s3: 'permission' }, guests: ['command-terminal::p::slot-1'], open: ['command-terminal::p::slot-1'] }), [
    { moveOn: 'command-terminal-running-chip' }, { wait: 500 }, { click: 'command-terminal-running-chip@2' }, { rightClick: 'command-terminal-running-chip' },
  ]),
  panel('rail: a saved width', runs(1, railed(380, false))),
  panel('rail: a saved width with no room for it', runs(1, { config: { commandTerminalRail: { width: 480, collapsed: false }, commandTerminalPanelByShape: { one: { x: 0.2, y: 0.2, w: 0.5, h: 0.4, maximized: false } } } }), [
    { click: 'command-terminal-rail-toggle' }, ...drag(edge('w'), [300, 0]), { up: true }, { click: 'command-terminal-rail-toggle' }, ...drag(edge('w'), [-200, 0]), { up: true },
  ], WITH_HISTORY),
  panel('rail: a row stops its terminal', runs(2), [{ click: 'command-terminal-running-stop@1' }, { set: { sessions: [terminal(1)] } }]),
  panel('rail: a row and its menu', runs(2), [{ rightClick: 'command-terminal-running-row@1' }, { key: 'Escape' }, { rightClick: 'command-terminal-running-row' }, { press: 'page' }]),
  panel('rail: Show changes from a row', runs(2), [{ rightClick: 'command-terminal-running-row@1' }, { click: 'command-terminal-row-menu-toggle-changes' }]),
  panel('rail: a row and its tip', { ...runs(1), sessions: [terminal(1, { commandTerminalLabel: 'A name that is far too long for a row of the rail beside the terminals' })] }, [{ moveOn: 'command-terminal-running-expand' }, { wait: 500 }]),
];

const names: Walk[] = [
  panel('rename: by the pencil', runs(1), [{ click: 'command-bar-rename' }, { type: 'My terminal' }, { key: 'Enter' }, { set: { sessions: [terminal(1, { commandTerminalLabel: 'My terminal' })] } }], { 'sessions.renameTransient': { ok: true } }),
  panel('rename: Escape', runs(1), [{ click: 'command-bar-rename' }, { type: 'My terminal' }, { key: 'Escape' }]),
  panel('rename: to nothing', { ...runs(1), sessions: [terminal(1, { commandTerminalLabel: 'Old' })] }, [{ click: 'command-bar-rename' }, { type: '' }, { key: 'Enter' }], { 'sessions.renameTransient': { ok: true } }),
  panel('rename: a click elsewhere saves', runs(1), [{ click: 'command-bar-rename' }, { type: 'My terminal' }, { press: 'command-terminal-running' }], { 'sessions.renameTransient': { ok: true } }),
  panel('rename: a click elsewhere with nothing new', runs(1), [{ click: 'command-bar-rename' }, { press: 'command-terminal-running' }]),
  panel('rename: from the menu', runs(1), [{ click: KEBAB }, { click: 'command-bar-kebab-rename' }]),
  panel('rename: a row', runs(2), [{ rightClick: 'command-terminal-running-row@1' }, { click: 'command-terminal-row-menu-rename' }, { type: 'Second' }, { key: 'Enter' }], { 'sessions.renameTransient': { ok: true } }),
  panel('rename: it fails', runs(1), [{ click: 'command-bar-rename' }, { type: 'My terminal' }, { key: 'Enter' }], { 'sessions.renameTransient': { error: FAIL } }),
  panel('rename: not while it starts', {}, [{ click: 'command-terminal-start-new' }, { moveOn: 'command-bar-rename' }, { wait: 500 }]),
];

const windows: Walk[] = [
  panel('menu: what it offers', runs(1, { shortcuts: SHORTCUTS }), [{ click: KEBAB }, { key: 'Escape' }]),
  panel('menu: with buttons that have no room', runs(1, { shortcuts: SHORTCUTS, hidePills: ['changes', 'browser', 'shell', 'folder'] }), [{ click: KEBAB }]),
  panel('menu: commands', runs(1), [{ click: KEBAB }, { click: 'command-bar-kebab-commands' }, { click: 'CommandPalettePopover' }]),
  panel('menu: find', runs(1), [{ click: 'command-bar-find-toggle' }, { click: KEBAB }, { click: 'command-bar-kebab-find' }]),
  panel('menu: the folder', runs(1), [{ click: KEBAB }, { click: 'command-bar-kebab-open-folder' }], { 'shell.openPath': { ok: '' } }),
  panel('menu: stops it', runs(2), [{ click: KEBAB }, { click: 'command-bar-kebab-stop' }]),
  panel('shortcut: runs', runs(1, { shortcuts: SHORTCUTS }), [{ click: 'command-bar-shortcut-open-editor' }], { 'shell.exec': { ok: {} } }),
  panel('shortcut: fails', runs(1, { shortcuts: SHORTCUTS }), [{ click: 'command-bar-shortcut-open-editor' }], { 'shell.exec': { error: FAIL } }),
  panel('changes: beside the terminal', runs(2), [{ moveOn: 'command-bar-changes-toggle' }, { wait: 500 }, { click: 'command-bar-changes-toggle' }, { click: 'command-bar-changes-toggle@1' }, { click: 'command-bar-changes-toggle' }]),
  panel('changes: by the key', runs(1), [{ key: 'Mod+Shift+D' }, { key: 'Mod+Shift+D' }]),
  panel('changes: the split', runs(1), [{ click: 'command-bar-changes-toggle' }, { press: 'command-bar-split-divider' }, { press: 'command-bar-split-divider' }]),
  panel('shell: opens, fills and closes', runs(1), [{ click: 'command-bar-shell-toggle' }, { click: 'ShellPane' }, { click: 'ShellPane' }, { click: 'command-bar-shell-toggle' }], { 'sessions.startShell': { ok: terminal(1, { id: 'shell-1', transient: false, commandTerminalSlot: undefined, commandTerminalBranch: undefined, shellFor: { kind: 'command-terminal', slot: 'slot-1' } }) } }),
  panel('shell: cannot start', runs(1), [{ click: 'command-bar-shell-toggle' }], { 'sessions.startShell': { error: FAIL } }),
  panel('browser: opens and closes', runs(1), [{ moveOn: 'command-bar-browser-toggle' }, { wait: 500 }, { click: 'command-bar-browser-toggle' }, { wait: 400 }, { click: 'command-bar-browser-toggle' }, { wait: 400 }]),
  panel('browser: Changes takes its place', runs(1), [{ click: 'command-bar-browser-toggle' }, { wait: 400 }, { click: 'command-bar-changes-toggle' }, { wait: 400 }]),
  panel('browser: stays while the panel is hidden', runs(1), [{ click: 'command-bar-browser-toggle' }, { wait: 400 }, { click: 'command-terminal-panel-hide' }, { wait: 400 }, { set: { isVisible: true } }, { wait: 400 }]),
  panel('browser: ends with its terminal', runs(2), [{ click: 'command-bar-browser-toggle@1' }, { wait: 400 }, { click: 'command-bar-terminate-button@1' }, removed(2), { set: { sessions: [terminal(1)] } }, { wait: 400 }]),
  panel('browser: an agent opens it', runs(1), [{ set: { push: ['browser.onPaneOpenRequest', 'p', 'command-terminal::p::slot-1', 'for-user'] } }, { wait: 400 }]),
  panel('browser: an agent opens it for itself', runs(1), [
    { set: { push: ['browser.onPaneOpenRequest', 'p', 'command-terminal::p::slot-1', 'own-work'] } }, { wait: 400 }, { set: { push: ['browser.onPaneCloseRequest', 'p', ['command-terminal::p::slot-1']] } }, { wait: 400 },
  ]),
  panel('browser: with the panel hidden', runs(1, { isVisible: false }), [{ set: { push: ['browser.onPaneOpenRequest', 'p', 'command-terminal::p::slot-1', 'for-user'] } }, { wait: 400 }, { set: { isVisible: true } }, { wait: 400 }]),
  // In a project of its own, because a saved layout is read once.
  panel('browser: a saved layout opens it', alone('r'), [{ wait: 400 }], { 'browser.getCommandTerminalState': { ok: { open: true, ratio: 0.4 } } }),
  panel('browser: behind one that fills the panel', runs(2), [{ click: 'command-bar-browser-toggle' }, { wait: 400 }, { click: 'command-bar-expand@1' }, { wait: 400 }]),
  panel('browser: it broke', runs(1, { open: ['command-terminal::p::slot-1'], guests: ['command-terminal::p::slot-1'], crashed: [['command-terminal::p::slot-1', 'crashed']] }), [{ moveOn: 'command-bar-browser-toggle' }, { wait: 500 }]),
  panel('browser: a link in the terminal', runs(1), [{ click: 'terminal-link' }]),
  panel('branch: another one', runs(2), [{ click: 'branch-picker-chip' }, { wait: 100 }], { 'git.listBranches': { ok: [{ name: 'main', local: true }, { name: 'other', local: true }, { name: 'far', local: false }] } }),
  // Each in a project of its own, because the original keeps the list of branches it read.
  panel('branch: it switches to another one', alone('s'), [
    { click: 'branch-picker-chip' }, { wait: 100 }, { type: 'oth' }, { click: 'css:[data-testid="branch-picker-dropdown"] button' }, { wait: 300 },
    { set: { sessions: [terminal(1, { id: 'n1', projectId: 's', commandTerminalBranch: 'other' })], firstOutput: ['n1'] } },
  ], { ...BRANCHES, 'sessions.spawnTransient': { ok: { session: terminal(1, { id: 'n1', projectId: 's', commandTerminalBranch: 'other' }), slot: 'slot-1', branch: 'other' }, after: 150 } }),
  panel('branch: the switch is refused', alone('t'), [
    { click: 'branch-picker-chip' }, { wait: 100 }, { type: 'oth' }, { click: 'css:[data-testid="branch-picker-dropdown"] button' }, { wait: 300 },
  ], { ...BRANCHES, 'sessions.spawnTransient': { error: FAIL } }),
  panel('branch: somebody moved it', runs(2), [
    { answers: { 'git.worktreeHead': { ok: { branch: 'other', sha: 'def5678' } } } }, { set: { push: ['git.onDiffChanged', '/work/p'] } }, { wait: 300 },
  ]),
  panel('drop: a file', runs(1), [{ click: 'FileDropOverlay' }]),
];

/** What the first walks left out. */
const more: Walk[] = [
  panel('more: the keys of the browser and the shell', runs(2), [{ key: 'Mod+Shift+B' }, { wait: 400 }, { key: 'Mod+Shift+T' }, { wait: 400 }, { press: frame(2) }, { key: 'Mod+Shift+B' }, { wait: 400 }], SHELL),
  panel('more: a browser in a window of its own', runs(1, { ...LINKED, poppedOut: [`browser:p:${OWNER}`] }), [{ click: 'terminal-link' }, { moveOn: 'command-bar-browser-toggle' }, { wait: 500 }, { click: 'command-bar-changes-toggle' }]),
  panel('more: a shell in a window of its own', runs(1), [{ click: 'command-bar-shell-toggle' }, { wait: 200 }, { set: { poppedOut: ['shell:p:command-terminal.slot-1'] } }, { wait: 200 }], SHELL),
  panel('more: a link with the browser off', runs(1, { config: { browser: { enabled: false } } }), [{ click: 'terminal-link' }, { wait: 200 }]),
  ...['commands', 'switch-branch', 'toggle-shell', 'toggle-browser', 'open-folder', 'open-editor', 'stop'].map((item) => panel(
    `more: a row's menu, ${item}`, runs(3, { shortcuts: SHORTCUTS }), [{ click: 'command-bar-expand' }, { rightClick: 'command-terminal-running-row@1' }, { click: `command-terminal-row-menu-${item}` }, { wait: 400 }],
    { ...BRANCHES, 'shell.openPath': { ok: '' }, 'shell.exec': { ok: {} } },
  )),
  panel('more: a row closes its browser', runs(2, LINKED), [{ wait: 400 }, { rightClick: 'command-terminal-running-row' }, { click: 'command-terminal-row-menu-close-browser' }, { wait: 200 }]),
  panel('more: the header closes its browser', runs(1, LINKED), [{ wait: 400 }, { click: KEBAB }, { click: 'command-bar-kebab-close-browser' }, { wait: 200 }]),
  panel('more: rename from a folded rail', runs(2, railed(300, true)), [{ rightClick: 'command-terminal-running-chip@1' }, { click: 'command-terminal-row-menu-rename' }, { type: 'Second' }, { key: 'Enter' }], { 'sessions.renameTransient': { ok: true } }),
  panel('more: a menu with no room under it', { ...runs(1), ...placed(0.2, 0.62, 0.5, 0.38) }, [{ rightClick: 'command-terminal-running-row' }]),
  panel('more: a menu with no room beside it', { ...runs(1), ...placed(0.86, 0.62, 0.5, 0.38, { commandTerminalRail: { width: 300, collapsed: true } }) }, [{ rightClick: 'command-terminal-running-chip' }]),
  panel('more: a cut name after its field', { ...runs(1), sessions: [terminal(1, { commandTerminalLabel: 'A name that is far too long for a row of the rail beside the terminals' })] }, [
    { hover: 'command-terminal-running-row' }, { moveOn: 'command-terminal-running-expand' }, { wait: 500 }, { rightClick: 'command-terminal-running-row' }, { click: 'command-terminal-row-menu-rename' }, { key: 'Escape' },
    { hover: 'command-terminal-running-row' }, { moveOn: 'command-terminal-running-expand' }, { wait: 500 },
  ]),
  panel('more: an earlier name after its field', runs(1), [
    { hover: 'css:div:has(> [data-agent-session-id="a2"])' }, { rightClick: 'command-terminal-earlier-row@1' }, { click: 'command-terminal-earlier-menu-rename' }, { key: 'Escape' },
    { hover: 'css:div:has(> [data-agent-session-id="a2"])' }, { moveOn: 'command-terminal-earlier-row@1' }, { wait: 500 },
  ], WITH_HISTORY),
  panel('more: a picture that comes in time', runs(2), [...swapTo(2), { wait: 300 }, { up: true }, { wait: 400 }], { 'window.captureRegion': { ok: PICTURE, after: 150 } }),
  panel('more: a picture that comes too late', runs(2), [...swapTo(2), { up: true }, { wait: 900 }], { 'window.captureRegion': { ok: PICTURE, after: 600 } }),
  panel('more: a picture that fails', runs(2), [...swapTo(2), { wait: 200 }, { up: true }, { wait: 400 }], { 'window.captureRegion': { error: FAIL } }),
  panel('more: a press on a header that hardly moves', runs(2), [{ down: 'command-bar-header' }, { moveTo: [3, 0] }, { key: 'Escape' }, { up: true }, { wait: 200 }]),
  panel('more: a swap with a browser open', runs(2, LINKED), [{ wait: 400 }, ...swapTo(2), { wait: 400 }, { up: true }, { wait: 400 }]),
  panel('more: a panel moved and sized with a browser open', runs(1, LINKED), [{ wait: 400 }, ...drag('command-terminal-panel-header', [60, 40]), { wait: 400 }, { up: true }, ...drag(edge('w'), [-60, 0]), { wait: 400 }, { up: true }, { wait: 400 }]),
  ...['blur', 'pointercancel'].flatMap((gives) => [
    panel(`more: a move ended by ${gives}`, runs(2), [...drag('command-terminal-panel-header', [60, 40]), { set: { gives } }, { moveTo: [90, 60] }, { up: true }]),
    panel(`more: a size ended by ${gives}`, runs(1), [...drag(edge('w'), [-60, 0]), { set: { gives } }, { moveTo: [-90, 0] }, { up: true }]),
    panel(`more: the rail's edge ended by ${gives}`, runs(1), [...drag('command-terminal-rail-edge', [40, 0]), { set: { gives } }, { moveTo: [70, 0] }, { up: true }]),
    panel(`more: a swap ended by ${gives}`, runs(2), [...swapTo(2), { set: { gives } }, { wait: 400 }, { up: true }, { wait: 400 }]),
  ]),
  panel('more: hidden while the rail is dragged', runs(1), [...drag('command-terminal-rail-edge', [40, 0]), { key: 'Mod+Shift+W' }, { moveTo: [70, 0] }, { up: true }, { set: { isVisible: true } }]),
  panel('more: the rail opens at the right edge', { ...runs(1), ...placed(0.5, 0.2, 0.5, 0.5, { commandTerminalRail: { width: 300, collapsed: true } }) }, [{ click: 'command-terminal-rail-toggle' }, { wait: 200 }, { click: 'command-terminal-rail-toggle' }, { wait: 200 }]),
  panel('more: a saved layout', runs(2, { config: { commandTerminalWorkspace: LAYOUT } })),
  panel('more: a refused slot keeps its prompt', { launches: ['prompt-1'] }, [{ answers: started(2) }, { wait: 800 }], { 'sessions.spawnTransient': { error: TAKEN, after: 600 } }),
  panel('more: a refused slot keeps its conversation', {}, [{ click: 'command-terminal-earlier-row' }, { answers: started(2) }, { wait: 800 }], { ...WITH_HISTORY, 'sessions.spawnTransient': { error: TAKEN, after: 600 } }),
  panel('more: a start that lands beside others', runs(2), [
    { click: 'command-terminal-new' }, { click: 'command-terminal-panel-hide' }, { set: { reconciles: true } }, { set: { isVisible: true } }, { wait: 2000 },
  ], { 'sessions.spawnTransient': { ...started(3)['sessions.spawnTransient'], after: 1800 } }),
  panel('more: a start that lands behind one that fills the panel', runs(2), [
    { click: 'command-terminal-new' }, { click: 'command-terminal-panel-hide' }, { set: { reconciles: true } }, { set: { isVisible: true } }, { click: 'command-bar-expand' }, { wait: 2500 },
  ], { 'sessions.spawnTransient': { ...started(3)['sessions.spawnTransient'], after: 2200 } }),
  panel('more: a page that ran out of memory', runs(1, { ...LINKED, crashed: [[OWNER, 'out-of-memory']] }), [{ moveOn: 'command-bar-browser-toggle' }, { wait: 500 }]),
  panel('more: an agent works in a page out of sight', runs(1, { offscreen: [OWNER], driven: [OWNER] }), [{ wait: 400 }, { moveOn: 'command-bar-browser-toggle' }, { wait: 500 }, { set: { open: [OWNER], guests: [OWNER], offscreen: [] } }, { wait: 400 }]),
  panel('more: other fonts, colors and pictures', runs(1, {
    config: { terminal: { shell: null, fontFamily: 'Courier New', fontSize: 18, showPreview: false, panelHeight: 250, panelCollapsed: false, cursorStyle: 'bar', lineHeight: 1.2, colors: { foreground: '#ffeedd' } } },
    agents: [{ name: 'claude', displayName: 'Claude Code', found: true, path: '/bin/claude', version: '1.0.0', permissions: [], defaultPermission: 'default', pastedImageNativeExtensions: ['png'], pastedImageReferenceTemplate: '@{path}' }],
  })),
  panel('more: a name field open as the panel hides', runs(1), [{ click: 'command-bar-rename' }, { type: 'Half a name' }, { key: 'Mod+Shift+W' }, { wait: 200 }, { set: { isVisible: true } }], { 'sessions.renameTransient': { ok: true } }),
  panel('more: a name field open as the project changes', runs(1), [{ click: 'command-bar-rename' }, { type: 'Half a name' }, { set: { project: 'q' } }, { wait: 200 }], { 'sessions.renameTransient': { ok: true } }),
  panel('more: a name field open as its window closes', runs(2), [{ click: 'command-bar-rename@1' }, { type: 'Half a name' }, removed(2), { set: { sessions: [terminal(1)] } }], { 'sessions.renameTransient': { ok: true } }),
  drawn('Control', 'more: the button while terminals come back', runs(2, { isVisible: false, opening: true })),
];

const elsewhere: Walk[] = [
  drawn('Detached', 'detached: two run', runs(2)),
  drawn('Detached', 'detached: none runs', {}, [{ click: 'command-terminal-start-new' }], WITH_HISTORY),
  drawn('Detached', 'detached: the rail', runs(1), [{ click: 'command-terminal-rail-toggle' }, { click: 'command-terminal-rail-toggle' }, ...drag('command-terminal-rail-edge', [50, 0]), { up: true }], WITH_HISTORY),
  drawn('Detached', 'detached: expand and stop', runs(2), [{ click: 'command-bar-expand' }, { click: 'command-bar-terminate-button' }, { set: { sessions: [terminal(2)] } }]),
  drawn('Detached', 'detached: an agent opens a page', runs(1), [
    { set: { push: ['browser.onPaneOpenRequest', 'p', 'command-terminal::p::slot-1', 'for-user'] } }, { wait: 400 }, { set: { push: ['browser.onPaneOpenRequest', 'q', 'command-terminal::q::slot-1', 'for-user'] } },
  ]),
  drawn('Control', 'control: none', { isVisible: false }),
  drawn('Control', 'control: resting', runs(1, { isVisible: false })),
  drawn('Control', 'control: working', runs(2, { isVisible: false, activity: { s1: 'thinking' } })),
  drawn('Control', 'control: waiting', runs(3, { isVisible: false, activity: { s1: 'thinking', s2: 'permission' } })),
  drawn('Control', 'control: the panel shows', runs(1)),
  // Last, because a window that closes never opens again.
  drawn('Detached', 'detached: the last one stops', runs(1), [{ click: 'command-bar-terminate-button' }, { set: { sessions: [] } }]),
];

export const walks: Walk[] = [...empty, ...held, ...shapes, ...panels, ...tiles, ...history, ...rail, ...names, ...windows, ...more, ...elsewhere];

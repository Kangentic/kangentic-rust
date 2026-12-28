/** What needs no page: which windows stand, what fits, what a search finds, and what the panes and the panel do. */
import type { Step } from '../../../../hooks/fixtures/record/page';
import * as browser from '../../../../../../src/renderer/components/command-bar/command-terminal-browser';
import { COMMAND_TERMINAL_FLOOR, commandTerminalAreaMinWidth, commandTerminalGridMinimum } from '../../../../../../src/renderer/components/command-bar/command-terminal-grid-fit';
import { runCommandTerminalShortcut, runnableShortcuts } from '../../../../../../src/renderer/components/command-bar/command-terminal-shortcuts';
import { planCommandWindowReconciliation } from '../../../../../../src/renderer/components/command-bar/command-window-reconcile';
import { matchEarlierEntries } from '../../../../../../src/renderer/components/command-bar/earlier-search';
import * as reopen from '../../../../../../src/renderer/components/command-bar/reopen-panel';
import { killCommandTerminalInSlot } from '../../../../../../src/renderer/components/command-bar/stop-command-terminal';
import type { CommandTerminalHistoryEntry, Session } from '../../../../../../src/shared/types';
import { inWorld, pair, terminal, type World } from './scene';

type Windows = { windowId: string; slot: string }[];
const plan = (windows: Windows, pairs: ReturnType<typeof pair>[], sessions: Session[], maxWindows = 4) =>
  planCommandWindowReconciliation({ windows, transientSessions: Object.fromEntries(pairs.map((one) => [`${one.projectId}::${one.slot}`, one])), sessions, projectId: 'p', maxWindows });
const windowOf = (slot: number) => ({ windowId: `w${slot}`, slot: `slot-${slot}` });
const running = [1, 2, 3, 4].map((slot) => terminal(slot));

const entry = (id: string, label: string | null, firstPrompt: string | null = null): CommandTerminalHistoryEntry => ({ agentSessionId: id, label, firstPrompt, agentName: 'claude', endedAt: '2026-04-30T00:00:00Z' });
const entries = [
  entry('1', 'Fix the login page'), entry('2', null, 'Why does the login redirect loop forever when the session is gone?'), entry('3', null, null), entry('4', 'Release notes', 'Write the release notes for the LOGIN change, one line each'),
  entry('5', 'Caf\u00e9 menu \u{1F980}', '\u{1F980} twelve letters more to come and then the crab \u{1F980} again'), entry('6', '', '  login  '),
  // A capital I with a dot is two letters in lower case, and the emoji is two units at the cut.
  entry('7', 'Istanbul', '\u0130\u0130\u0130 the trip to \u0130stanbul has a very long list of places to see'), entry('8', 'x', 'abcdefg\u{1F980}ijklmnopqrstuvwxyz needle and thread'),
];

const functions: Record<string, (...values: never[]) => unknown> = {
  browser: browser.toggleCommandTerminalBrowser,
  changes: browser.toggleCommandTerminalChanges,
  shell: browser.toggleCommandTerminalShell,
  show: browser.showCommandTerminalBrowser,
  failed: browser.dropBrowserOfFailedStart,
  hydrate: browser.hydrateCommandTerminalBrowser,
  stop: killCommandTerminalInSlot,
  shortcut: (command: string, path: string | null, branch: string | null) => runCommandTerminalShortcut({ command }, path, branch),
  reopen: reopen.reopenCommandTerminalPanelAfterRestart,
};
const hooks = {
  bridge: browser.useCommandTerminalBrowserBridge,
  alive: browser.useCommandTerminalBrowserAlive,
  crash: browser.useCommandTerminalBrowserCrash,
};
const playLogic = inWorld(hooks as never, ({ note }) => {
  reopen.clearPanelEnterSkip();
  return {
    call: (name: string, ...values: unknown[]) => {
      const answer = functions[name](...(values as never[]));
      if (answer instanceof Promise) void answer.then(() => note('over', name));
    },
    detached: (project: string) => note('detached', browser.isCommandTerminalPanelDetached(project)),
    skipped: () => note('skipped', reopen.isPanelEnterSkipped()),
    clear: reopen.clearPanelEnterSkip,
  } as never;
});

const [ONE, TWO] = ['command-terminal::p::slot-1', 'command-terminal::p::slot-2'];
const [GET, SET, WAIT] = ['browser.getCommandTerminalState', 'browser.setCommandTerminalState', 'sessions.waitForCommandTerminalRestore'];
const [OPEN, CLOSE] = ['browser.onPaneOpenRequest', 'browser.onPaneCloseRequest'];
const world = (change: World = {}): World => ({ project: 'p', sessions: [terminal(1)], pairs: [pair(1)], ...change });
const toggles = (...names: string[]): Step[] => names.map((name) => ['call', name, 'p', 'slot-1']);
/** Another slot for each, since a pane is read back once for as long as the page is there. */
const hydrate = (slot: string, saved: object | null, start: World = {}, before: Step[] = []): [World, Step[]] =>
  [world(start), [['call', 'hydrate', 'p', slot], ...before, ['answer', GET, saved], ['call', 'hydrate', 'p', slot]]];
const keyOf = (slot: string) => `command-terminal::p::${slot}`;

const caches = ['sessions.getUsage', 'sessions.getActivity', 'sessions.getActivityReasons', 'sessions.getEventsCache', 'sessions.getFirstOutput', 'tasks.getSpawnProgress', 'sessions.getMessageTrails'].map((name): Step => ['answer', name, {}]);
/** Everything a re-list of the sessions asks for. */
const relist = (sessions: Session[]): Step[] => [
  ['answer', 'sessions.list', sessions], ...caches,
];
const reopening = (change: World = {}): World => ({ project: 'p', sessions: [], config: { commandTerminalOpenProjectId: 'p' }, updates: { launchChecked: true }, ...change });
const toRelist: Step[] = [['call', 'reopen', 'p'], ['answer', WAIT, true]];

export const logicRecordings = {
  'window-reconciliation': {
    call: plan,
    inputs: [
      [[], [], []],
      [[], [pair(1)], [terminal(1)]],
      [[windowOf(1)], [pair(1)], [terminal(1)]],
      [[windowOf(1)], [], []],
      [[windowOf(1), windowOf(2)], [pair(2)], [terminal(2), terminal(1, { status: 'exited' })]],
      [[], [pair(3), pair(1), pair(2)], running],
      [[], [pair(1), pair(1, { projectId: 'q', sessionId: 'other' })], [terminal(1), terminal(1, { id: 'other', projectId: 'q' })]],
      [[], [pair(1)], [terminal(1, { status: 'queued' }), terminal(2, { status: 'suspended' }), terminal(3, { status: 'exited' })]],
      [[], [], [terminal(2), terminal(1, { commandTerminalSlot: '' }), terminal(4, { transient: false }), terminal(3, { workflowId: 'w' } as Partial<Session>)]],
      [[windowOf(1), windowOf(2)], pairs(4), running, 3],
      [[windowOf(1), windowOf(2)], pairs(4), running, 1],
      [[{ windowId: 'a', slot: 'slot-1' }, { windowId: 'b', slot: 'slot-1' }], [pair(1)], [terminal(1)]],
      [[], [], [terminal(10), terminal(2, { commandTerminalSlot: 'mine' }), terminal(9)]],
    ] as never,
  },
  'grid-fit': {
    call: (count: number, expanded: boolean, rail: number) => {
      const least = commandTerminalGridMinimum(count, expanded, COMMAND_TERMINAL_FLOOR);
      return [least, commandTerminalAreaMinWidth(least.width, rail)];
    },
    inputs: [0, 1, 2, 3, 4].flatMap((count) => [[count, false, 200], [count, true, 37]]),
  },
  'earlier-matches': {
    call: matchEarlierEntries,
    inputs: ['', '  ', 'login', 'LOGIN page', 'page login', 'release login', 'gone redirect', 'loop\u00a0forever', 'caf\u00e9', '\u{1F980}', 'crab', 'istanbul', 'places', 'needle', 'nothing', 'x'].map((query) => [entries, query]),
  },
  'runnable-shortcuts': {
    call: runnableShortcuts,
    inputs: [[[]], [[{ id: 'a', label: 'A', icon: 'play', command: 'npm test', source: 'team' }, { id: 'b', label: 'B', icon: 'x', command: '', source: 'local' }]]] as never,
  },
  'terminal-panes': {
    call: playLogic,
    inputs: [
      [world(), toggles('browser', 'browser', 'changes', 'browser', 'changes', 'changes')],
      [world(), toggles('shell', 'browser', 'shell', 'changes', 'shell', 'shell')],
      [world({ held: [ONE] }), toggles('browser', 'changes')],
      [world({ changes: [ONE], shell: ['shell::p::slot-1'] }), toggles('show', 'show')],
      [world({ open: [ONE, TWO] }), [['call', 'failed', 'p', 'slot-1'], ['call', 'failed', 'p', 'slot-2']]],
      [world({ poppedOut: ['command-terminal:p'] }), [['detached', 'p'], ['detached', 'q']]],
      [world(), [['mount', 'alive', 'p', 'slot-1'], ['state', { guests: [ONE] }], ['state', { guests: [] }], ['state', { offscreen: [ONE] }], ['state', { offscreen: [] }], ['state', { poppedOut: [`browser:${ONE}`] }], ['update', 'alive', null, 'slot-1'], ['update', 'alive', 'p', 'slot-2']]],
      [world(), [['mount', 'crash', 'p', 'slot-1'], ['state', { crashed: [[ONE, 'crashed']] }], ['update', 'crash', null, 'slot-1'], ['update', 'crash', 'p', 'slot-2']]],
      hydrate('a', null),
      hydrate('b', { open: true, ratio: 0.6 }),
      hydrate('c', { open: false, ratio: 0.9 }),
      hydrate('d', { open: true }),
      hydrate('e', { open: true, ratio: 0.6 }, { ratio: { [keyOf('e')]: 0.4 } }),
      hydrate('f', { open: true, ratio: 0.6 }, {}, [['state', { held: [keyOf('f')] }]]),
      hydrate('g', { open: true, ratio: 0.6 }, {}, [['state', { open: [keyOf('g')] }]]),
      [world(), [['call', 'hydrate', 'p', 'h'], ['fail', GET, 'closed']]],
      [world(), [['mount', 'bridge'], ...toggles('browser'), ['answer', SET, null], ['state', { ratio: { [ONE]: 0.3 } }], ...toggles('changes'), ['state', { open: [TWO, 'a-task'] }], ['state', { sessions: [] }], ['state', { open: [ONE] }], ['closing'], ['state', { open: [] }], ['unmount', 'bridge'], ['state', { open: [ONE] }]]],
      [world({ open: [ONE] }), [['mount', 'bridge'], ['closing'], ['push', CLOSE, 'p', [ONE]]]],
      [world(), [['mount', 'bridge'], ...['own-work', 'for-user', 'own-work'].map((purpose): Step => ['push', OPEN, 'p', ONE, purpose]), ['push', CLOSE, 'p', [ONE, 'a-task']]]],
      [world({ open: ['a-task'] }), [['mount', 'bridge'], ['push', OPEN, 'p', 'a-task', 'for-user'], ['push', CLOSE, 'p', ['a-task']]]],
      [world({ poppedOut: ['command-terminal:p'] }), [['mount', 'bridge'], ['push', OPEN, 'p', ONE, 'for-user'], ['push', OPEN, 'q', 'command-terminal::q::slot-1', 'for-user']]],
      [world({ poppedOut: ['command-terminal:p'] }), [['mount', 'bridge', 'p'], ['push', OPEN, 'p', ONE, 'for-user'], ['push', OPEN, 'q', 'command-terminal::q::slot-1', 'for-user'], ['push', CLOSE, 'q', [ONE]], ['push', CLOSE, 'p', [ONE]]]],
    ] as [World, Step[]][],
  },
  'terminal-stop': {
    call: playLogic,
    inputs: [
      [world(), [['call', 'stop', 'slot-1'], ['answer', 'sessions.killTransient', null]]],
      [world(), [['call', 'stop', 'slot-1'], ['fail', 'sessions.killTransient', 'no such session']]],
      [world(), [['call', 'stop', 'slot-2']]],
      [world({ project: null }), [['call', 'stop', 'slot-1']]],
      [world(), [['call', 'shortcut', 'code "{{cwd}}" {{branchName}} [{{taskTitle}}] {{projectPath}}', '/work/p', 'main'], ['answer', 'shell.exec', null], ['call', 'shortcut', 'echo {{branchName}} {{cwd}}', null, null], ['answer', 'shell.exec', null]]],
    ] as [World, Step[]][],
  },
  'panel-reopening': {
    call: playLogic,
    inputs: [
      [reopening(), [...toRelist, ...relist([terminal(1)]), ['skipped'], ['clear'], ['skipped']]],
      [reopening({ config: { commandTerminalOpenProjectId: 'q' } }), [['call', 'reopen', 'p']]],
      [reopening({ config: {} }), [['call', 'reopen', 'p']]],
      [reopening(), [...toRelist, ...relist([]), ['skipped']]],
      [reopening(), [...toRelist, ...relist([terminal(1, { status: 'exited' }), terminal(2, { projectId: 'q' }), terminal(3, { workflowId: 'w' } as Partial<Session>), terminal(4, { transient: false })])]],
      [reopening(), [['call', 'reopen', 'p'], ['fail', WAIT, 'closed'], ...relist([terminal(1)])]],
      [reopening(), [['call', 'reopen', 'p'], ['answer', WAIT, false], ['answer', WAIT, false], ['answer', WAIT, true], ...relist([terminal(1)])]],
      [reopening(), [['call', 'reopen', 'p'], ...Array.from({ length: 7 }, (): Step => ['answer', WAIT, false]), ...relist([])]],
      [reopening(), [['call', 'reopen', 'p'], ['answer', WAIT, false], ['state', { project: 'q' }], ['answer', WAIT, false]]],
      [reopening(), [['call', 'reopen', 'p'], ['state', { isVisible: true }], ['answer', WAIT, true]]],
      [reopening({ updates: { launchChecked: false } }), [...toRelist, ['state', { updates: { launchChecked: true, landing: true, pageOpen: true } }], ['state', { updates: { landing: false, pageOpen: false } }], ...relist([terminal(1)])]],
      [reopening({ updates: { launchChecked: false } }), [...toRelist, ['state', { project: 'q' }], ['state', { updates: { launchChecked: true } }]]],
      [reopening({ usagePage: true }), toRelist],
      [reopening(), [...toRelist, ['state', { project: 'q' }], ...relist([terminal(1)])]],
      [reopening(), [...toRelist, ['fail', 'sessions.list', 'closed'], ...caches, ...relist([terminal(1)])]],
    ] as [World, Step[]][],
  },
};

function pairs(count: number): ReturnType<typeof pair>[] {
  return Array.from({ length: count }, (_, index) => pair(index + 1));
}

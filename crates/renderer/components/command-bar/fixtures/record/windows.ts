/**
 * The terminal of a window, and which windows there are. No panel is drawn, so a refused start finds it gone. What
 * needs the panel is in the walks of `examples/original/walks.ts`.
 */
import type { ReactNode } from 'react';
import { LinguiContext } from '@lingui/react';
import { i18n } from '@lingui/core';
import { page, type Step } from '../../../../hooks/fixtures/record/page';
import * as context from '../../../../../../src/renderer/components/command-bar/command-terminal-context';
import * as layer from '../../../../../../src/renderer/components/command-bar/CommandTerminalLayer';
import { CommandTerminalWindow } from '../../../../../../src/renderer/components/command-bar/CommandTerminalWindow';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import * as windowContext from '../../../../../../src/renderer/window-manager/context';
import { commandWindowManager } from '../../../../../../src/renderer/window-manager/store/window-store';
import { DEFAULT_CONFIG, type Session } from '../../../../../../src/shared/types';
import { inWorld, pair, terminal, type World } from './scene';

type Context = { _currentValue: unknown };
type Drawn = { props: Record<string, unknown> & { children?: ReactNode } };
type LayerParts = Record<'CommandBridges' | 'openCommandTerminalWindowInSlot' | 'spawnAdditionalCommandTerminal' | 'resumeCommandTerminalConversation' | 'resumeCommandTerminalBeside' | 'restoreCommandWindows' | 'showLandedStart', (...values: unknown[]) => unknown>;
const parts = layer as unknown as LayerParts;

/** The first element that has this property, from the outside in. */
function find(node: unknown, name: string): Drawn['props'] | undefined {
  if (Array.isArray(node)) {
    for (const child of node) {
      const found = find(child, name);
      if (found) return found;
    }
    return undefined;
  }
  const props = (node as Drawn | null)?.props;
  if (!props) return undefined;
  return name in props ? props : find(props.children, name);
}

const windowIn = (windowId: string, slot: string) => {
  const drawn = CommandTerminalWindow({ managedWindow: { id: windowId, anchor: slot } as never, isMaximized: false });
  const pane = find(drawn, 'gridGetterRef');
  const stop = find(drawn, 'disabled');
  const branches = find(drawn, 'defaultBranch');
  return {
    sessionId: pane?.sessionId ?? null,
    isReady: pane?.ready ?? false,
    isResuming: (pane?.launchLabel ?? allLabels(drawn)) === 'Resuming conversation...',
    isStopping: stop?.disabled,
    changeBranch: branches?.onChange,
    terminate: stop?.onClick,
  };
};

/** What the cover of a start says, which stands where the terminal will be. */
function allLabels(drawn: unknown): unknown {
  let said: unknown;
  const walk = (node: unknown): void => {
    if (Array.isArray(node)) {
      for (const child of node) walk(child);
      return;
    }
    const props = (node as Drawn | null)?.props;
    if (!props) return;
    if (typeof props.label === 'string' && props.label.endsWith('...')) said = props.label;
    walk(props.children);
  };
  walk(drawn);
  return said;
}

const functions: Record<string, (...values: never[]) => unknown> = {
  open: parts.openCommandTerminalWindowInSlot,
  spawn: parts.spawnAdditionalCommandTerminal,
  resume: parts.resumeCommandTerminalConversation,
  beside: parts.resumeCommandTerminalBeside,
  reconcile: (skipWhenEmpty: boolean) => layer.reconcileCommandTerminalWindows({ skipWhenEmpty }),
  restore: parts.restoreCommandWindows,
  landed: parts.showLandedStart,
  close: layer.closeCommandTerminalWindowInSlot,
  focus: (id: string) => commandWindowManager.store.getState().focusWindow(id),
  expand: (id: string | null) => commandWindowManager.store.getState().setExpandedWindow(id),
  askResume: (slot: string, id: string) => useSessionStore.getState().requestCommandTerminalResume('p', slot, id),
  askPrompt: (slot: string, id: string) => useSessionStore.getState().requestCommandTerminalPrompt('p', slot, id),
};

type Play = ReturnType<typeof inWorld>;
/** The original reads back the pane of a slot once for each page load, so a later case would not ask. */
const withoutPaneReads = (play: Play): Play => (start, steps) => play(start, steps).then((moments) => moments.map((lines) => lines.filter(([, method]) => method !== 'browser.getCommandTerminalState')));

const playWindows = inWorld({
  window: windowIn,
  removal: layer.useCloseCommandWindowOnRemoval,
} as never, ({ note }) => {
  page.getElementById = () => null;
  (LinguiContext as unknown as Context)._currentValue = { i18n, _: i18n._.bind(i18n) };
  (windowContext as unknown as { WindowManagerContext: Context }).WindowManagerContext._currentValue = { manager: commandWindowManager };
  (context as unknown as { CommandTerminalLayerContext: Context }).CommandTerminalLayerContext._currentValue = {
    hideLayer: () => note('hides'),
    resumeBeside: parts.resumeCommandTerminalBeside,
    startInNextSlot: () => 'panel-gone',
    showLandedStart: parts.showLandedStart,
  };
  return { call: (name: string, ...values: unknown[]) => { functions[name](...(values as never[])); } } as never;
});

let bridgeNote: (line: string) => void = () => undefined;
const heard = { onHide: () => bridgeNote('hides'), onReady: () => bridgeNote('ready'), onEmptied: () => bridgeNote('emptied') };
const bridges = () => parts.CommandBridges(heard);
const playLayer = inWorld({ bridges, removal: layer.useCloseCommandWindowOnRemoval } as never, ({ note }) => {
  bridgeNote = note;
  return {
    call: (name: string, ...values: unknown[]) => { functions[name](...(values as never[])); },
  } as never;
});

const world = (change: World = {}): World => ({ project: 'p', sessions: [], pairs: [], ...change });
const call = (...values: unknown[]): Step => ['call', ...values];
const OPEN: Step[] = [call('open', 'slot-1')];
const MOUNT: Step = ['mount', 'window', 'cmd-window-1', 'slot-1'];
const SPAWN = 'sessions.spawnTransient';
const KILL = 'sessions.killTransient';
const started = (session: Session, more: object = {}): Step => ['answer', SPAWN, { session, slot: session.commandTerminalSlot, branch: 'main', ...more }];
const window = (start: World, ...steps: Step[]): [World, Step[]] => [world(start), [...OPEN, MOUNT, ...steps]];
const asked = (kind: 'askResume' | 'askPrompt', ...steps: Step[]): [World, Step[]] => [world(), [...OPEN, call(kind, 'slot-1', 'x1'), MOUNT, ...steps]];
const runs = (change: Partial<Session> = {}): World => ({ sessions: [terminal(1, change)], pairs: [pair(1)] });
const next = (change: Partial<Session> = {}): Session => terminal(1, { id: 'n1', ...change });
const again = (change: Partial<Session> = {}): Session => terminal(1, { id: 'n2', ...change });
const branch = (name: string): Step => ['use', 'window', 'changeBranch', name];
const STOP: Step = ['use', 'window', 'terminate'];
const TAKEN = `Error invoking remote method 'session:spawnTransient': CommandTerminalSlotTakenError: That terminal is taken.`;
const REFUSED = `Error invoking remote method 'session:spawnTransient': RefusalError: No agent is installed.`;
const removed = (session: Session, change: Partial<Session> = {}): Step => ['push', 'sessions.onRemoved', session.id, { ...session, ...change }, session.projectId];

const HEAD = 'git.worktreeHead';
const saved = { version: 1, windows: [], focusedTaskId: null, tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 } };
const savedWindow = (slot: string) => ({ taskId: slot, title: slot, geometry: { x: 0, y: 0, w: 0.5, h: 1 }, restoreGeometry: null, state: 'floating' as const });

export const windowRecordings = {
  'window-terminal': {
    call: withoutPaneReads(playWindows),
    inputs: [
      // A start, and what the answer brings.
      window({}, started(next())),
      window({}, started(next(), { checkoutError: 'The branch is in use.' })),
      window({}, started(next({ status: 'queued' })), ['push', 'sessions.onExit', 'other', 1, 'p', false], ['push', 'sessions.onExit', 'n1', 1, 'p', false]),
      window({}, ['fail', SPAWN, REFUSED]),
      window({}, ['fail', SPAWN, 'the shell is gone']),
      window({}, ['fail', SPAWN, TAKEN]),
      window({ open: ['command-terminal::p::slot-1'] }, ['fail', SPAWN, 'the shell is gone']),
      // The window goes, or the project changes, before the answer.
      window({}, ['unmount', 'window'], call('close', 'slot-1'), started(next())),
      window({}, ['state', { project: 'q' }], started(next())),
      window({}, ['state', { project: null }], ['fail', SPAWN, 'late']),
      window({ project: null }),
      // A terminal that is there already.
      window(runs()),
      window(runs({ status: 'queued' })),
      window(runs({ resuming: true })),
      window(runs({ status: 'exited' }), started(next())),
      window({ sessions: [terminal(1)] }),
      window({ sessions: [terminal(1, { resuming: true })] }),
      window({ sessions: [terminal(1, { projectId: 'q' }), terminal(2)] }),
      // A conversation that continues in a new window.
      asked('askResume', started(next({ resuming: true }))),
      asked('askResume', ['fail', SPAWN, REFUSED]),
      asked('askResume', ['fail', SPAWN, TAKEN]),
    ] as [World, Step[]][],
  },
  'window-prompt': {
    call: withoutPaneReads(playWindows),
    inputs: [
      asked('askPrompt', started(next())),
      asked('askPrompt', started(next(), { promptDeliveryError: true })),
      asked('askPrompt', started(next(), { checkoutError: 'The branch is in use.' })),
      // Its terminal shows before the start answers.
      asked('askPrompt', ['state', { sessions: [next()] }], started(next())),
      asked('askPrompt', ['state', { sessions: [next()] }], ['fail', SPAWN, 'the prompt is gone']),
      asked('askPrompt', ['state', { sessions: [next()] }], ['state', { pairs: [pair(1, { sessionId: 'n2' })] }], started(next())),
      asked('askPrompt', ['state', { sessions: [next()] }], ['state', { pairs: [] }], ['fail', SPAWN, 'the prompt is gone']),
      asked('askPrompt', ['fail', SPAWN, 'the prompt is gone']),
      asked('askPrompt', ['fail', SPAWN, TAKEN], started(next())),
      asked('askPrompt', ['fail', SPAWN, TAKEN], ['fail', SPAWN, REFUSED]),
      // A prompt goes before a conversation, which waits for the terminal.
      [world(), [...OPEN, call('askResume', 'slot-1', 'c1'), call('askPrompt', 'slot-1', 'x1'), MOUNT, started(next()), ['answer', KILL, null], started(again())]],
    ] as [World, Step[]][],
  },
  'window-changes': {
    call: withoutPaneReads(playWindows),
    inputs: [
      // Another branch.
      window(runs(), branch('dev'), ['answer', KILL, null], started(next(), { branch: 'dev' })),
      window(runs(), branch(''), ['answer', KILL, null], started(next(), { checkoutError: 'Uncommitted changes.' })),
      window(runs(), branch('dev'), ['fail', KILL, 'it will not go'], started(next())),
      window(runs(), branch('dev'), ['answer', KILL, null], ['fail', SPAWN, REFUSED], branch('main'), started(next())),
      window(runs(), branch('dev'), ['state', { project: null }], ['answer', KILL, null]),
      window(runs(), ['state', { project: null }], branch('dev')),
      window({ ...runs(), config: { git: { ...DEFAULT_CONFIG.git, defaultBaseBranch: 'trunk' } } }, branch(''), ['answer', KILL, null], started(next(), { branch: 'trunk' })),
      window({ ...runs(), config: { git: { ...DEFAULT_CONFIG.git, defaultBaseBranch: '' } } }, branch(''), ['answer', KILL, null], started(next())),
      // An ended conversation, in place of a terminal nobody typed into.
      window(runs(), call('askResume', 'slot-1', 'c1'), ['answer', KILL, null], started(next({ resuming: true }))),
      window(runs(), call('askResume', 'slot-1', 'c1'), ['fail', KILL, 'it will not go'], ['fail', SPAWN, REFUSED], started(next())),
      window(runs(), call('askResume', 'slot-1', 'c1'), ['answer', KILL, null], ['fail', SPAWN, REFUSED], ['fail', SPAWN, 'gone too']),
      window(runs(), call('askResume', 'slot-1', 'c1'), call('askResume', 'slot-1', 'c2'), ['answer', KILL, null], started(next()), ['answer', KILL, null], started(again())),
      window(runs({ hasUserInput: true }), call('askResume', 'slot-1', 'c1')),
      window(runs({ hasUserInput: true }), call('askResume', 'slot-2', 'c1')),
      window({}, call('askResume', 'slot-1', 'c1'), started(next()), ['answer', KILL, null], started(again())),
      // A terminal that comes back with another id, late, or not at all.
      window(runs(), ['state', { sessions: [next({ resuming: true })] }], ['push', 'sessions.onExit', 'n1', 0, 'p', false]),
      window(runs(), ['state', { sessions: [] }], ['wait', 59_999], ['state', { sessions: [next()] }], ['wait', 60_000]),
      window(runs(), ['state', { sessions: [] }], ['wait', 60_000]),
      // Too late: the window is gone, and what comes then does not bring it back.
      window(runs(), ['state', { sessions: [] }], ['wait', 60_000], ['state', { sessions: [next()] }], ['wait', 60_000]),
      // The minute counts from when it went, whatever else changes meanwhile.
      window(runs(), ['state', { sessions: [] }], ['wait', 30_000], ['state', { sessions: [terminal(2)] }], ['wait', 30_000]),
      window(runs(), ['state', { sessions: [] }], ['wait', 30_000], ['state', { sessions: [terminal(1)] }], ['wait', 60_000]),
      window(runs(), ['state', { sessions: [] }], ['unmount', 'window'], ['wait', 60_000]),
      window(runs(), ['state', { sessions: [], project: 'q' }], ['wait', 60_000]),
      window(runs(), ['state', { sessions: [terminal(2)] }], ['wait', 60_000]),
      // Its end.
      window(runs(), STOP, STOP, ['answer', KILL, null]),
      window(runs(), STOP, ['fail', KILL, 'it will not go']),
      window({}, STOP, started(next())),
    ] as [World, Step[]][],
  },
  'layer-windows': {
    call: withoutPaneReads(playWindows),
    inputs: [
      // Which slot is next, up to the last.
      [world(), Array.from({ length: 5 }, () => call('spawn'))],
      [world({ sessions: [terminal(1), terminal(3)], pairs: [pair(1), pair(3)] }), [call('spawn'), call('spawn'), call('spawn')]],
      [world(), [call('open', 'slot-2'), call('open', 'slot-1'), call('open', 'slot-2'), call('close', 'slot-2'), call('close', 'slot-3')]],
      // In the terminal in front, or beside it.
      [world(), [call('resume', 'c1')]],
      [world({ project: null }), [call('resume', 'c1'), call('beside', 'c1'), call('reconcile', false), call('spawn')]],
      [world(runs()), [call('open', 'slot-1'), call('resume', 'c1')]],
      [world(runs({ hasUserInput: true })), [call('open', 'slot-1'), call('resume', 'c1')]],
      [world(runs({ hasUserInput: true })), [call('open', 'slot-1'), call('open', 'slot-2'), call('resume', 'c1'), call('focus', 'cmd-window-1'), call('resume', 'c2')]],
      [world({ sessions: [1, 2, 3, 4].map((slot) => terminal(slot, { hasUserInput: true })), pairs: [1, 2, 3, 4].map((slot) => pair(slot)) }), [call('reconcile', false), call('resume', 'c1'), call('beside', 'c2')]],
      // Two are there and none is in front, so nobody's terminal is taken, not even one that was never used.
      [world({ sessions: [terminal(1), terminal(2)], pairs: [pair(1), pair(2)], config: { commandTerminalWorkspace: { ...saved, windows: ['slot-1', 'slot-2'].map(savedWindow) } } }), [call('restore'), call('resume', 'c1')]],
      // Windows for the terminals that run.
      [world({ sessions: [terminal(3), terminal(1)], pairs: [pair(3)] }), [call('reconcile', true), call('reconcile', false), ['state', { sessions: [terminal(3)], pairs: [pair(3)] }], call('reconcile', true), ['state', { sessions: [], pairs: [] }], call('reconcile', true)]],
      [world({ sessions: [terminal(1), terminal(2)] }), [call('restore'), call('expand', 'cmd-window-1'), call('restore')]],
      [world(), [call('restore')]],
      [world({ sessions: [terminal(1), terminal(2)], config: { commandTerminalWorkspace: saved } }), [call('restore')]],
      // No panel is there, so nothing shows.
      [world(runs()), [call('open', 'slot-2'), call('landed', 'p', 'slot-1')]],
      // A terminal that ends.
      [world({ sessions: [terminal(1), terminal(2)], pairs: [pair(1), pair(2)] }), [
        ['mount', 'removal'], call('reconcile', false), removed(terminal(1)), removed(terminal(2), { commandTerminalRespawn: true }), removed(terminal(3)),
      ]],
      [world(runs()), [['mount', 'removal'], call('open', 'slot-1'), removed(terminal(1), { transient: false }), ['state', { project: 'q' }], removed(terminal(1))]],
      [world(runs()), [['mount', 'removal'], call('open', 'slot-1'), ['unmount', 'removal'], removed(terminal(1))]],
    ] as [World, Step[]][],
  },
  'layer-bridges': {
    call: playLayer,
    inputs: [
      [world(), [['mount', 'bridges'], ['unmount', 'bridges']]],
      [world({ sessions: [terminal(1), terminal(2)], pairs: [pair(1), pair(2, { branch: 'dev' })] }), [
        ['mount', 'bridges'], ['answer', HEAD, { branch: 'other', sha: 'abc1234', detachedHead: null }], ['push', 'git.onDiffChanged', '/work/p'], ['fail', HEAD, 'no repository'],
        ['wait', 2000], call('close', 'slot-1'), call('close', 'slot-2'), ['unmount', 'bridges'], ['push', 'git.onDiffChanged', '/work/p'],
      ]],
      // A terminal that comes late gets its window, and so does each of another project.
      [world(), [['mount', 'bridges'], ['state', { sessions: [terminal(2)] }], ['state', { sessions: [terminal(2), terminal(3)] }]]],
      [world(runs()), [['mount', 'bridges'], ['state', { project: 'q' }], ['answer', HEAD, { branch: 'late', sha: 'abc1234', detachedHead: null }], ['state', { project: null }]]],
      // What was asked for a slot goes when it has no window.
      [world(), [call('open', 'slot-1'), ['mount', 'bridges'], call('askResume', 'slot-1', 'c1'), call('askResume', 'slot-2', 'c2'), call('askPrompt', 'slot-1', 'x1'), call('askPrompt', 'slot-3', 'x3'), call('open', 'slot-4'), call('close', 'slot-1')]],
      // The layout is saved after a while, and at once when the panel goes.
      [world(), [['mount', 'bridges'], call('open', 'slot-1'), ['wait', 100], call('open', 'slot-2'), ['unmount', 'bridges']]],
    ] as [World, Step[]][],
  },
};

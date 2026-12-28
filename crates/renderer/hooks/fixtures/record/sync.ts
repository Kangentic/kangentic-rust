/** What keeps the window up to date: agents' changes, a phone's terminals, a driven page, and which terminals get output. */
import { endings, play, type Step } from './page';
import { mount } from './hooks';
import { agent, project, reset, terminal } from './panels';
import { session } from './sessions';
import * as coalescer from '../../../../../src/renderer/lib/session-update-coalescer';
import * as projectCache from '../../../../../src/renderer/stores/project-cache';
import { useAgentDrivenInvalidation } from '../../../../../src/renderer/hooks/useAgentDrivenInvalidation';
import { useAgentDriveVeil } from '../../../../../src/renderer/hooks/useAgentDriveVeil';
import { useFocusedSessionsSync } from '../../../../../src/renderer/hooks/useFocusedSessionsSync';
import { useMobileTerminalStreamsSync } from '../../../../../src/renderer/hooks/useMobileTerminalStreamsSync';
import { useAgentDriveStore } from '../../../../../src/renderer/stores/agent-drive-store';
import { useBacklogStore } from '../../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../src/renderer/stores/workflows-page-store';
import { onTerminalRefocus, syncFocusedTerminals } from '../../../../../src/renderer/utils/focused-terminals';
import { onTerminalReveal, syncParkedTerminals } from '../../../../../src/renderer/utils/parked-terminals';
import { attachWebglRenderer, reserveWebglContext } from '../../../../../src/renderer/utils/terminal-webgl';
import { boardWindowManager, commandWindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import type { Session } from '../../../../../src/shared/types';

const setProject = (id: string | null): void => useProjectStore.setState({ currentProject: id === null ? null : project(id) });
const setSessions = useSessionStore.setState as (state: object) => void;

const playStreams = (before: string[], steps: Step[]) => play(steps, ({ note, push }) => {
  reset();
  setSessions({ mobileTerminalStreamedSessionIds: before });
  endings.push(useSessionStore.subscribe((now, last) => {
    if (now.mobileTerminalStreamedSessionIds !== last.mobileTerminalStreamedSessionIds) note('streamed', now.mobileTerminalStreamedSessionIds);
  }));
  let mounted: ReturnType<typeof mount> | undefined;
  return {
    mount: () => { mounted = mount(useMobileTerminalStreamsSync, undefined); },
    changed: (ids: string[]) => push('mobile.onTerminalStreamsChanged', ids),
    unmount: () => mounted?.unmount(),
  };
});
const STREAMS = 'mobile.getTerminalStreams';

const playPushes = (open: string | null, steps: Step[]) => play(steps, ({ note, push }) => {
  reset();
  coalescer.resetCoalescerForHmr();
  setProject(open);
  useBoardStore.setState({ loadBoard: () => note('board') } as never);
  useBacklogStore.setState({ loadBacklog: () => note('backlog') } as never);
  useConfigStore.setState({ loadConfig: () => note('config') } as never);
  let waits: string | null = null;
  let click: (() => void) | undefined;
  useSessionStore.setState({
    requestHideCommandBar: () => undefined,
    setDetailTaskId: (id: string) => note('opens', useProjectStore.getState().currentProject?.id, id),
    setPendingOpenTaskId: (id: string | null) => { waits = id; },
  } as never);
  useProjectStore.setState({ openProject: (id: string) => { note('opens', id, waits); return Promise.resolve('opened'); } } as never);
  useToastStore.setState({
    addToast: (({ onOpen, ...toast }: { onOpen?: () => void }) => {
      note('toast', toast);
      click = onOpen;
      onOpen?.();
      return 'toast';
    }) as never,
  });
  projectCache.seenProjects.clear();
  for (const id of ['a', 'b', 'c']) projectCache.markProjectSeen(id);
  const mounted = mount(useAgentDrivenInvalidation, undefined);
  return {
    push,
    /** A click on the last toast, some time after it came. */
    click: () => click?.(),
    project: setProject,
    begin: coalescer.beginBoardDrag,
    end: coalescer.endBoardDrag,
    stale: () => note('out of date', [...projectCache.dirtyProjects].sort()),
    unmount: () => mounted.unmount(),
  };
});
const pushed: Array<[string, ...unknown[]]> = [
  ['tasks.onCreatedByAgent', 'task-1', 'Fix login', 'To Do'], ['tasks.onUpdatedByAgent', 'task-1', 'Fix login'], ['tasks.onDeletedByAgent', 'task-1', 'Fix login'], ['tasks.onSessionResync'],
  ['tasks.onPrLinkChanged'], ['tasks.onMovedByMobile'], ['tasks.onMovedByAutomation'], ['tasks.onChangedInOtherWindow'], ['swimlanes.onUpdatedByAgent', 'lane-1', 'Review'], ['backlog.onChangedByAgent'],
];

interface VeilProps { sessionId: string | null; offscreen: boolean }
interface VeilStart { session?: string | null; offscreen?: boolean; sessions?: Session[]; activity?: Record<string, string>; driving?: string[]; interrupts?: Record<string, number> }
const playVeil = (start: VeilStart, steps: Step[]) => play(steps, ({ note }) => {
  reset();
  setSessions({ sessions: start.sessions ?? [session({ id: 's1' }), session({ id: 's2' })], sessionActivity: start.activity ?? {} });
  useAgentDriveStore.setState({ drivingSessionIds: start.driving ?? [], driveReasons: {}, userInterrupts: start.interrupts ?? {} });
  let last = '';
  const hook = ({ sessionId, offscreen }: VeilProps) => {
    const state = useAgentDriveVeil(sessionId, offscreen);
    const now = JSON.stringify(state);
    if (now !== last) note('shows', state);
    last = now;
  };
  let props: VeilProps = { sessionId: start.session === undefined ? 's1' : start.session, offscreen: start.offscreen ?? false };
  let mounted: ReturnType<typeof mount<VeilProps, void>> | undefined;
  const draw = (change: Partial<VeilProps>): void => { props = { ...props, ...change }; mounted?.update(props); };
  return {
    mount: () => { mounted = mount(hook, props); },
    drive: (id: string, driving: boolean) => useAgentDriveStore.getState().setAgentDriving(id, driving),
    interrupt: (id: string) => useAgentDriveStore.getState().noteUserInterrupt(id),
    activity: (sessionActivity: object) => setSessions({ sessionActivity }),
    sessions: (sessions: Session[]) => setSessions({ sessions }),
    session: (sessionId: string | null) => draw({ sessionId }),
    offscreen: (offscreen: boolean) => draw({ offscreen }),
    unmount: () => mounted?.unmount(),
  };
});
const M: Step = ['mount'];
const [ON, OFF, NOW]: Step[] = [['drive', 's1', true], ['drive', 's1', false], ['wait', 0]];

type FakeWindow = { id: string; anchor: string; sessionId?: string | null; kind?: string; state?: string; zIndex?: number };
const playFocused = (start: { sessions: Session[]; panel: boolean; terminals: string[] }, steps: Step[]) => play(steps, ({ note }) => {
  reset();
  setProject('a');
  setSessions({ sessions: start.sessions });
  useBoardStore.setState({ activeView: 'board' } as never);
  const open = new Map<string, Array<() => void>>();
  const close = (id: string): void => { for (const end of open.get(id) ?? []) end(); open.delete(id); };
  const attach = (id: string): void => {
    open.set(id, [
      onTerminalReveal(id, () => note('back in view', id)),
      onTerminalRefocus(id, () => note('gets output again', id)),
      attachWebglRenderer({ loadAddon: () => undefined } as never, id, {
        createAddon: () => ({ onContextLoss: () => undefined, dispose: () => undefined, clearTextureAtlas: () => undefined }) as never,
        onRendererChange: (renderer) => note('draws with', id, renderer),
      }),
    ]);
  };
  start.terminals.forEach(attach);
  let mounted: ReturnType<typeof mount<boolean, void>> | undefined;
  endings.push(() => {
    mounted?.unmount();
    for (const id of [...open.keys()]) close(id);
    syncParkedTerminals(new Set());
    syncFocusedTerminals(new Set());
  });
  let releaseGraph: (() => void) | undefined;
  endings.push(() => releaseGraph?.());
  const windows = (manager: typeof boardWindowManager, usualKind: string) => (all: FakeWindow[]) => {
    manager.store.setState({
      windows: Object.fromEntries(all.map((one) => [one.id, { kind: usualKind, state: 'floating', sessionId: null, zIndex: 0, ...one }])),
      order: all.map(({ id }) => id),
    } as never);
  };
  return {
    mount: () => { mounted = mount(useFocusedSessionsSync, start.panel); },
    panel: (isShown: boolean) => mounted?.update(isShown),
    'panel in settings': (terminalPanelVisible: boolean) => useConfigStore.setState(({ config }) => ({ config: { ...config, terminalPanelVisible } })),
    view: (activeView: string) => useBoardStore.setState({ activeView } as never),
    project: setProject,
    state: setSessions,
    'board windows': windows(boardWindowManager, 'task-detail'),
    'terminal windows': windows(commandWindowManager as never, 'command-terminal'),
    workflows: (pageOpen: boolean, agentPaneSessionId: string | null) => {
      useWorkflowsPageStore.setState({ pageOpen });
      useWorkflowStore.setState({ agentPaneSessionId });
    },
    graph: (isOpen: boolean) => {
      releaseGraph?.();
      releaseGraph = isOpen ? reserveWebglContext('graph') : undefined;
    },
    terminal: attach,
    close,
    unmount: () => mounted?.unmount(),
  };
});
const [A1, A2, B1] = [agent('a', 'one'), agent('a', 'two'), agent('b', 'one')];
const shell = (id: string, shellFor: Session['shellFor']): Session => session({ id, taskId: id, projectId: 'a', transient: true, shellFor });
const focused = (terminals: string[] = [], change: object = {}) => ({ sessions: [A1, A2, terminal('a', 1), terminal('a', 2), B1, terminal('b', 1)], panel: true, terminals, ...change });
const detail = (name: string, change: Partial<FakeWindow> = {}): FakeWindow => ({ id: `window-${name}`, anchor: `task-a-${name}`, sessionId: `a-${name}`, ...change });
const slot = (number: number, change: Partial<FakeWindow> = {}): FakeWindow => ({ id: `terminal-window-${number}`, anchor: `slot-${number}`, ...change });
const transient = (projectId: string, ...slots: number[]) => slots.map((number) => [`${projectId}::slot-${number}`, { projectId, slot: `slot-${number}`, sessionId: `${projectId}-terminal-${number}`, branch: null }]);
const many = Array.from({ length: 10 }, (_, index) => agent('a', `n${index}`));

export default {
  'mobile-terminal-streams': {
    call: playStreams,
    inputs: [
      [[], [M, ['answer', STREAMS, ['s1', 's2']], ['changed', ['s2', 's1']], ['changed', ['s1']], ['changed', ['s2']], ['changed', []], ['changed', []]]],
      [['s1'], [M, ['answer', STREAMS, ['s1']], ['changed', ['s1', 's1']], ['changed', ['s1', 's2']], ['changed', ['s2', 's2']]]],
      [[], [M, ['fail', STREAMS, 'boom'], ['changed', ['s1']]]],
      [[], [M, ['changed', ['s1']], ['answer', STREAMS, []]]],
      [[], [M, ['unmount'], ['answer', STREAMS, ['s1']], ['changed', ['s1']]]],
    ],
  },
  'agent-pushes': {
    call: playPushes,
    inputs: [
      ...pushed.flatMap((push) => [['a', 'a'], ['a', 'b'], ['a', ''], ['a', undefined], [null, 'b'], [null, undefined]].map(([open, target]) => [open, [
        ['push', ...push, ...(target === undefined ? [] : [target])], ['wait', 249], ['wait', 1], ['stale'],
      ]])),
      ['a', [['push', 'backlog.onLabelColorsChanged'], ['stale'], ['wait', 250]]],
      ['a', [['push', ...pushed[0], 'a'], ['wait', 200], ['push', ...pushed[0], 'a'], ['wait', 200], ['push', ...pushed[1], 'a'], ['wait', 50], ['wait', 200]]],
      ['a', [['push', ...pushed[0], 'a'], ['wait', 100], ['project', 'b'], ['wait', 150], ['push', ...pushed[1], 'a'], ['stale']]],
      ['a', [['begin'], ['push', ...pushed[0], 'a'], ['push', 'backlog.onLabelColorsChanged'], ['wait', 250], ['end']]],
      // It goes while a drag holds its reload back.
      ['a', [['begin'], ['push', ...pushed[0], 'a'], ['wait', 250], ['unmount'], ['end']]],
      // A toast opens its task in the project that was open when it came.
      ...[[], ['a'], ['']].map((target) => ['a', [['push', ...pushed[0], ...target], ['project', 'b'], ['click']]]),
      [null, [['push', ...pushed[1]], ['project', 'b'], ['click']]],
      ['a', [['push', ...pushed[0], 'a'], ['unmount'], ['wait', 250], ['push', ...pushed[0], 'a'], ['push', 'backlog.onLabelColorsChanged'], ['stale']]],
    ],
  },
  'agent-drive-veil': {
    call: playVeil,
    inputs: [
      [{}, [M, ON, NOW, OFF, ['wait', 4999], ['wait', 1]]],
      [{}, [M, ON, NOW, OFF, ['wait', 3000], ON, NOW, OFF, ['wait', 4999], ON, ['wait', 5000], OFF, ['wait', 5000]]],
      [{}, [M, ON, OFF, NOW, ['wait', 5000]]],
      [{ driving: ['s1'] }, [M, NOW, ['drive', 's2', true], OFF, ['wait', 5000]]],
      [{}, [M, ['offscreen', true], NOW, ON, ['offscreen', false], ['wait', 5000], OFF, ['wait', 5000]]],
      [{}, [M, ON, NOW, ['interrupt', 's1'], NOW, OFF, ['wait', 5000], ON, NOW, ['interrupt', 's1'], NOW]],
      [{}, [M, ON, NOW, ['interrupt', 's2'], NOW, OFF, ['interrupt', 's1'], NOW, ['wait', 5000]]],
      [{ interrupts: { s1: 2 }, driving: ['s1'] }, [M, NOW, ['wait', 5000]]],
      ...['idle', 'permission', 'thinking'].map((state) => [{}, [M, ON, NOW, ['activity', { s1: state }], NOW, OFF, ['activity', { s1: 'thinking' }], NOW, ON, NOW]]),
      [{ activity: { s1: 'idle' }, driving: ['s1'] }, [M, NOW, ['activity', {}], NOW]],
      ...['exited', 'suspended', 'queued'].map((status) => [{}, [M, ON, NOW, ['sessions', [session({ id: 's1', status: status as never })]], NOW, ['sessions', []], NOW]]),
      [{}, [M, ON, NOW, ['session', 's2'], NOW, ['wait', 5000], ['session', 's1'], NOW]],
      [{}, [M, ON, OFF, ['session', 's2'], ['wait', 5000], ON]],
      [{ driving: ['s1', 's2'] }, [M, NOW, ['session', 's2'], NOW, ['session', null], NOW, ['wait', 5000]]],
      [{ interrupts: { s1: 1, s2: 1 }, driving: ['s1', 's2'] }, [M, NOW, ['session', 's2'], NOW]],
      [{ session: null, offscreen: true, activity: { s1: 'idle' } }, [M, NOW, ['session', 's1'], NOW]],
      [{ session: '', driving: [''], interrupts: { '': 1 } }, [M, NOW]],
      [{}, [M, ON, ['unmount'], NOW, OFF, ['wait', 5000]]],
    ],
  },
  'focused-sessions': {
    call: playFocused,
    inputs: [
      [focused(['a-one']), [M, ['panel', false], ['panel', true], ['panel in settings', false], ['panel in settings', true], ['view', 'backlog'], ['view', 'board'], ['project', 'b'], ['project', null], ['project', 'a'], ['unmount']]],
      [focused(['a-one', 'a-two']), [M, ['state', { activeSessionId: 'a-two' }], ['state', { activeSessionId: 'a-one' }], ['state', { mobileTerminalStreamedSessionIds: ['a-one'] }], ['state', { sessions: [A1] }], ['state', { sessions: [A1, B1] }], ['state', { sessions: [] }]]],
      [focused(['a-one', 'a-two']), [
        M, ['state', { dialogSessionIds: ['a-one'] }], ['board windows', [detail('one')]], ['view', 'backlog'], ['view', 'board'], ['state', { dialogSessionIds: ['a-one', 'a-two'] }],
        ['board windows', [detail('one'), detail('two', { state: 'maximized', zIndex: 1 })]], ['board windows', [detail('two', { state: 'maximized' }), detail('one', { zIndex: 1 })]],
        ['board windows', [detail('two'), detail('one', { state: 'maximized', zIndex: 1 })]], ['board windows', [detail('two', { state: 'maximized' }), detail('one', { state: 'maximized' })]], ['board windows', []],
      ]],
      // The task has another session by now than the one its window was opened with.
      [focused(['a-one', 'a-new']), [M, ['state', { sessions: [agent('a', 'new', { taskId: A1.taskId })], dialogSessionIds: ['a-new'] }], ['board windows', [detail('one')]], ['view', 'backlog'], ['view', 'board']]],
      [focused(['a-one', 'a-two']), [
        M, ['state', { dialogSessionIds: ['a-one'] }], ['board windows', [detail('one'), detail('two', { kind: 'conversation', anchor: 'a-two', state: 'maximized', zIndex: 1 })]],
        ['board windows', [detail('one', { zIndex: 2 }), detail('two', { kind: 'conversation', anchor: 'a-two', state: 'maximized', zIndex: 1 })]],
      ]],
      [focused(['a-one', 'a-terminal-1', 'a-terminal-2']), [
        M, ['state', { transientSessions: Object.fromEntries([...transient('a', 1, 2), ...transient('b', 1)]) }], ['terminal windows', [slot(1), slot(2, { zIndex: 1 })]], ['state', { commandBarVisible: true }],
        ['terminal windows', [slot(2), slot(1, { state: 'maximized', zIndex: 1 })]], ['view', 'backlog'], ['state', { commandBarVisible: false }], ['view', 'board'], ['state', { commandBarVisible: true }],
        ['state', { transientSessions: Object.fromEntries(transient('a', 2)) }], ['project', 'b'], ['project', null],
      ]],
      [focused(['shell-1', 'shell-2', 'shell-3'], { panel: false, sessions: [A1, shell('shell-1', { kind: 'task', taskId: A1.taskId }), shell('shell-2', { kind: 'command-terminal', slot: 'slot-1' }), shell('shell-3', null)] }), [
        M, ['state', { mountedShellPanes: { 'shell-3': 1, 'shell-1': 1, 'shell-2': 2 } }], ['view', 'backlog'], ['view', 'board'], ['state', { mountedShellPanes: { 'shell-2': 1 } }], ['state', { mountedShellPanes: {} }],
      ]],
      [focused(['a-one', 'a-two']), [M, ['state', { remoteDetailTaskIds: [A1.taskId] }], ['state', { dialogSessionIds: ['a-one', 'a-two'] }], ['state', { remoteDetailTaskIds: [] }], ['state', { remoteDetailTaskIds: [A1.taskId] }], ['state', { remoteDetailTaskIds: [A1.taskId, 'gone'] }], ['state', { remoteDetailTaskIds: [] }]]],
      [focused(['a-one']), [M, ['workflows', false, 'agent'], ['workflows', true, 'agent'], ['workflows', true, 'other'], ['workflows', true, null], ['workflows', false, null]]],
      // A change that the lists do not depend on.
      [focused(['a-one']), [M, ['state', { detailTaskId: 'x' }], ['state', { dialogSessionIds: ['a-two'] }], ['state', { dialogSessionIds: ['a-two'] }], ['state', { sessionActivity: { 'a-one': 'idle' } }]]],
      // What a window shows is told by its session in the board and by its slot in the Command Terminal.
      [focused(['a-one', 'a-two']), [M, ['state', { dialogSessionIds: ['a-one'] }], ['board windows', [detail('one')]], ['board windows', [detail('one', { anchor: 'other' })]], ['board windows', [detail('one', { anchor: 'other', sessionId: null })]]]],
      [focused(['a-terminal-1']), [M, ['state', { transientSessions: Object.fromEntries(transient('a', 1)), commandBarVisible: true }], ['terminal windows', [slot(1)]], ['terminal windows', [slot(1, { sessionId: 'a-terminal-1' })]], ['terminal windows', [slot(1, { sessionId: 'a-terminal-1', kind: 'conversation' })]]]],
      [focused([...many.slice(0, 9).map(({ id }) => id)], { sessions: many, panel: false }), [
        ['board windows', many.map((one, index) => ({ id: `window-${index}`, anchor: one.taskId, sessionId: one.id, zIndex: index }))], M, ['graph', true], ['terminal', 'a-n9'], ['close', 'a-n9'], ['close', 'a-n5'],
        ['board windows', many.slice(0, 4).map((one, index) => ({ id: `window-${index}`, anchor: one.taskId, sessionId: one.id, zIndex: index }))], ['graph', false], ['unmount'], ['close', 'a-n0'], ['terminal', 'a-n5'],
      ]],
    ],
  },
};

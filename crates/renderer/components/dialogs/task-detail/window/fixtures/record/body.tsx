/**
 * What a task's window shows under its header, and the small parts beside it. The cases of
 * `tests/ui/queued-placeholder.spec.ts`, `browser-pane-hold-on-hide.spec.ts` and `task-detail-*.spec.ts` are among them.
 */
import { playDrawn } from './draw';
import type { Step } from '../../../../../../hooks/fixtures/record/page';
import { write } from '../stand-ins/parts';
import { HOST } from './scene';
import { lane, task } from './small';
import { ArtifactsHeaderButton, TaskArtifactsButton } from '../../../../../../../../src/renderer/components/dialogs/task-detail/ArtifactsHeaderButton';
import { CommandPalettePopover } from '../../../../../../../../src/renderer/components/dialogs/task-detail/CommandPalettePopover';
import { CommandSearchList } from '../../../../../../../../src/renderer/components/dialogs/task-detail/CommandSearchList';
import { HandoffTimeline } from '../../../../../../../../src/renderer/components/dialogs/task-detail/HandoffTimeline';
import { ImagePreviewOverlay } from '../../../../../../../../src/renderer/components/dialogs/task-detail/ImagePreviewOverlay';
import { QueuedPlaceholder } from '../../../../../../../../src/renderer/components/dialogs/task-detail/QueuedPlaceholder';
import { TaskDetailBody } from '../../../../../../../../src/renderer/components/dialogs/task-detail/TaskDetailBody';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useAgentDriveStore } from '../../../../../../../../src/renderer/stores/agent-drive-store';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import type { AgentCommand, Swimlane, Task } from '../../../../../../../../src/shared/types';

// The small parts.
type Small =
  | { part: 'commands' | 'palette'; cwd?: string }
  | { part: 'handoffs'; taskId: string }
  | { part: 'picture' }
  | { part: 'button'; open: boolean; designerState: 'working' | 'waiting' | null }
  | { part: 'task button'; open: boolean; projectId: string };
const NO_TRIGGER = { current: null };
function SmallPart(shown: Small) {
  const list = { onSelect: ({ name }: AgentCommand) => write('selected', name), onClose: () => write('closed') };
  switch (shown.part) {
    case 'commands': return <CommandSearchList cwd={shown.cwd} {...list} />;
    case 'palette': return <CommandPalettePopover triggerRef={NO_TRIGGER} cwd={shown.cwd} {...list} />;
    case 'handoffs': return <HandoffTimeline taskId={shown.taskId} />;
    case 'picture': return <ImagePreviewOverlay url="data:image/png;base64,AA" filename="shot.png" onClose={list.onClose} />;
    case 'button': return <ArtifactsHeaderButton open={shown.open} designerState={shown.designerState} onToggle={() => write('toggled')} />;
    case 'task button': return <TaskArtifactsButton open={shown.open} projectId={shown.projectId} taskId="task-1" onToggle={() => write('toggled')} />;
  }
}
const small = playDrawn({ view: (shown: Small) => <SmallPart {...shown} /> });

const command = (name: string, change: object = {}) => ({ name, displayName: `/${name}`, description: '', argumentHint: '', source: 'command', ...change });
const COMMANDS = [command('commit', { description: 'Create a local commit', argumentHint: '[message]' }), command('test', { description: 'Run the tests' }), command('Preview')];
const [LIST, HANDOFFS] = ['agent.listCommands', 'handoffs.list'];
const FIELD = 'command-search-input';
const key = (name: string): Step => ['key', FIELD, name];
const handoff = (id: string, from: string, to: string) => ({ id, task_id: 'task-1', from_session_id: null, to_session_id: null, from_agent: from, to_agent: to, trigger: 'move', session_history_path: null, created_at: '2026-10-20T17:00:00.000Z' });

const smallScenes: Step[][] = [
  [
    ['show', { part: 'commands', cwd: '/mock/project' }], key('ArrowDown'), ['answer', LIST, COMMANDS], key('ArrowDown'), key('ArrowDown'), key('ArrowDown'), key('ArrowUp'), key('Enter'), ['enter', 'data-command-item', 0],
    ['click', 'data-command-item', { at: 2 }], key('Tab'), key('Escape'), ['gone'],
  ],
  [['show', { part: 'commands' }], ['answer', LIST, COMMANDS], key('ArrowDown'), ['type', FIELD, 'COMMIT'], key('Enter'), ['type', FIELD, 'run'], ['type', FIELD, 'nothing'], key('Enter'), key('ArrowDown'), key('Enter'), ['type', FIELD, ''], key('ArrowUp'), ['gone']],
  // The key down in the empty list leaves nothing selected.
  [['show', { part: 'commands' }], key('ArrowDown'), key('ArrowDown'), ['answer', LIST, COMMANDS], key('Enter'), key('ArrowDown'), ['gone']],
  [['show', { part: 'commands', cwd: '/a' }], ['show', { part: 'commands', cwd: '/b' }], ['answer', LIST, [command('of-a')]], ['answer', LIST, [command('of-b')]], ['show', { part: 'commands', cwd: '/c' }], ['fail', LIST, 'gone'], ['gone']],
  [['show', { part: 'commands' }], ['fail', LIST, 'gone'], ['gone']],
  [['show', { part: 'palette', cwd: '/mock/project' }], ['answer', LIST, COMMANDS], ['click', 'data-command-item'], key('Escape'), ['gone']],
  [['show', { part: 'handoffs', taskId: 'task-1' }], ['answer', HANDOFFS, [handoff('h1', 'claude', 'codex'), handoff('h2', 'codex', 'gemini'), handoff('h3', 'gemini', 'something-new')]], ['show', { part: 'handoffs', taskId: 'task-2' }], ['answer', HANDOFFS, []], ['gone']],
  [['show', { part: 'handoffs', taskId: 'task-1' }], ['show', { part: 'handoffs', taskId: 'task-2' }], ['answer', HANDOFFS, [handoff('h1', 'claude', 'codex')]], ['answer', HANDOFFS, [handoff('h2', 'codex', 'claude')]], ['gone']],
  [['show', { part: 'picture' }], ['click', '<img'], ['click', '<p'], ['click', '<button'], ['gone']],
  ...([null, 'working', 'waiting'] as const).map((designerState): Step[] => [['show', { part: 'button', open: false, designerState }], ['click', 'artifacts-view-toggle'], ['show', { part: 'button', open: true, designerState }], ['gone']]),
  [['show', { part: 'task button', open: false, projectId: 'p1' }], ['show', { part: 'task button', open: true, projectId: 'p2' }], ['click', 'artifacts-view-toggle'], ['gone']],
  // A command and a skill of one name.
  [['show', { part: 'commands' }], ['answer', LIST, [command('deploy'), command('deploy', { source: 'skill', description: 'The skill' }), command('test')]], key('ArrowDown'), key('Enter'), ['gone']],
];

// The line a task waits in.
const LANES = [lane('executing', 2, { name: 'Executing', color: '#3b82f6' }), lane('review', 3, { name: 'Review', color: '#f59e0b', icon: 'wrench' })];
type Stored = { limit?: number; sessions?: object[]; [name: string]: unknown };
const session = (id: string, change: object = {}) => ({ id, taskId: 'task-1', projectId: 'p1', pid: 7, status: 'running', shell: 'bash', cwd: '/mock/wt', startedAt: '2026-10-20T17:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...change });
const steps = ({ note }: { note: (...line: unknown[]) => void }) => ({
  // The parts of the session store by their names, and `limit`: how many agents may run.
  store: ({ limit, ...sessions }: Stored) => {
    const sets = ['browserHeldTasks', 'shellOpenEntities'];
    useSessionStore.setState(Object.fromEntries(Object.entries(sessions).map(([name, value]) => [name, sets.includes(name) ? new Set(value as string[]) : value])) as never);
    if (limit !== undefined) useConfigStore.setState((state) => ({ config: { ...state.config, agent: { ...state.config.agent, maxConcurrentSessionsEnabled: limit > 0, maxConcurrentSessions: limit } } }) as never);
  },
  drives: (sessionId: string, isDriving: boolean) => useAgentDriveStore.getState().setAgentDriving(sessionId, isDriving),
  modes: () => {
    const { changesViewMode, shellViewMode } = useSessionStore.getState();
    note('modes', changesViewMode, shellViewMode);
  },
  settings: () => {
    const { settingsOpen, lastSettingsTab } = useConfigStore.getState();
    note('settings', settingsOpen, lastSettingsTab);
  },
});
const host = (change: object) => ({ ...HOST, useLiveTaskTitle: (id: string) => (id === 'renamed' ? 'The new title' : undefined), ...change }) as unknown as TaskDetailHostValue;

interface Waits { sessionId: string | null; swimlanes: Swimlane[]; hasColumnManager?: boolean }
const queued = playDrawn({
  view: ({ sessionId, swimlanes, hasColumnManager }: Waits) => (
    <TaskDetailHostProvider value={host({ swimlanes, openColumnManager: hasColumnManager ? (id: string) => write('column manager', id) : undefined })}>
      <QueuedPlaceholder sessionId={sessionId} />
    </TaskDetailHostProvider>
  ),
  steps,
});
const waits = (sessionId: string | null, change: object = {}) => ({ sessionId, taskId: `task-${sessionId}`, projectId: 'p1', projectName: 'Mock', title: `Title of ${sessionId}`, displayId: 7, ...change });
const HOLDER = waits('h1');
const LINE = [waits('q1', { taskId: 'renamed' }), waits('q2'), waits('q3', { projectId: 'p2', projectName: 'Other' })];
const line = (change: object = {}) => ({ projectId: 'p1', swimlaneId: 'review', columnName: 'Review', maxAgents: 1, holders: [HOLDER], waiting: LINE, ...change });
const inColumn = (change: object = {}): Step => ['store', { queueSnapshot: { columns: [line(change)], global: [] } }];
const inApp = (global: object[]): Step => ['store', { limit: 3, queueSnapshot: { columns: [], global } }];
const queuedScenes: Step[][] = [
  [['show', { swimlanes: LANES, sessionId: null }], ['show', { swimlanes: LANES, sessionId: 'q1' }], inColumn(), ['show', { swimlanes: LANES, sessionId: 'q2' }], ['show', { swimlanes: LANES, sessionId: 'q3', hasColumnManager: true }], ['click', 'queue-reason'], ['click', 'queue-row'], ['click', 'queue-row', { at: 1 }], inColumn({ waiting: LINE.slice(1) }), ['store', { queueSnapshot: { columns: [], global: [] } }], ['gone']],
  // Who holds the slot.
  [
    inColumn({ maxAgents: 2, swimlaneId: 'gone', columnName: 'Old', holders: [HOLDER, waits(null, { taskId: 'restarts' }), waits('h3', { title: null, displayId: null })], waiting: [waits('q1')] }), ['show', { swimlanes: LANES, sessionId: 'q1', hasColumnManager: true }],
    ['store', { sessionActivity: { h1: 'thinking', h3: 'permission' }, sessionActivityReason: { h3: { kind: 'permission', since: 1 } } }], ['store', { sessionActivity: { h1: 'idle', h3: 'thinking' } }], ['gone'],
  ],
  [inColumn({ swimlaneId: 'executing', columnName: 'Executing', holders: [], waiting: [waits('q1')] }), ['show', { swimlanes: LANES, sessionId: 'q1' }], ['gone']],
  // For any slot of the app.
  [inApp(LINE), ['show', { swimlanes: LANES, sessionId: 'q2' }], ['click', 'queue-reason'], ['settings'], ['store', { limit: 1 }], ['store', { limit: 0 }], ['gone']],
  [inApp([waits('t1', { taskId: '', title: null, displayId: null }), waits('q9')]), ['show', { swimlanes: LANES, sessionId: 't1' }], ['show', { swimlanes: LANES, sessionId: 'q9' }], ['gone']],
];

// The body.
type Attached = { id: string; task_id: string; filename: string; file_path: string; media_type: string; size_bytes: number; created_at: string; previewUrl?: string };
const attached = (id: string, filename: string, media_type: string, previewUrl?: string): Attached => ({ id, task_id: 'task-1', filename, file_path: `/files/${filename}`, media_type, size_bytes: 4, created_at: '2026-10-20T17:00:00.000Z', previewUrl });
const FILES = [attached('a1', 'shot.png', 'image/png', 'data:image/png;base64,AA'), attached('a2', 'notes.txt', 'text/plain')];
const DEFAULTS = {
  isFocused: false, isArchived: false, isInTodo: false, isInDone: false, laneRole: null, hasSessionContext: true, sessionId: 's1', displayKind: 'running', isSuspended: false, toggling: false, pendingAction: null,
  pendingCommandLabel: null, savedAttachments: [] as Attached[], changesOpen: false, projectPath: '/mock/project', browserOpen: false,
};
interface Body { task: Task; host?: object; linksInBrowser?: boolean; canReset?: boolean; [name: string]: unknown }
const body = playDrawn({
  view: ({ task: of, host: change = {}, linksInBrowser, canReset, ...given }: Body) => (
    <TaskDetailHostProvider value={host(change)}>
      <TaskDetailBody
        {...(DEFAULTS as unknown as Parameters<typeof TaskDetailBody>[0])}
        {...given}
        task={of}
        handlePreview={({ id }) => write('previews', id)}
        handleOpenExternal={({ id }) => { write('opens', id); return Promise.resolve(); }}
        handleToggle={() => write('toggled')}
        onResetSession={canReset ? () => write('reset') : undefined}
        linkBrowser={linksInBrowser ? { open: (url: string) => write('browser', url) } : null}
      />
    </TaskDetailHostProvider>
  ),
  steps,
});
const plain = task();
const written = task({ description: 'Fix the **strip**.', priority: 2, labels: ['bug', 'ui'], worktree_path: '/mock/wt', base_branch: 'develop' });
const show = (change: object = {}, of: Task = plain): Step => ['show', { task: of, ...change }];
const SHELL = session('shell-1', { taskId: 'shell', transient: true, shellFor: { kind: 'task', taskId: 'task-1' } });
const SHELL_OPEN: Step = ['store', { sessions: [session('s1'), SHELL], shellOpenEntities: ['task-1'] }];
const [CHANGES, SHELL_PANE, DIVIDER] = ['ChangesPanel', 'ShellPane', 'task-detail-split-divider'];
const paused = { isSuspended: true, displayKind: 'suspended', sessionId: 's1' };
const none = { sessionId: null, displayKind: 'none', hasSessionContext: false };
const starts = { sessionId: null, displayKind: 'preparing' };

const bodyScenes: Step[][] = [
  // The terminal, alone and with one panel after the other.
  [show(), ['click', 'TerminalTab'], show({ linksInBrowser: true, isFocused: true }), ['click', 'TerminalTab'], show({ host: { defaultAgent: 'codex' } }), show({ sessionId: 's2' }), show({ dormant: true }), show({ retainedProjectId: 'p9' }), show({ retainedProjectId: 'p9', dormant: false }), ['gone']],
  [show({}, written), show({ descriptionPeekOpen: true, savedAttachments: FILES }, written), ['click', 'attachment-open'], ['click', 'attachment-open', { at: 1 }], ['press', DIVIDER], ['press', DIVIDER], show({ descriptionPeekOpen: true, changesOpen: true }, written), show({ descriptionPeekOpen: true, browserOpen: true, changesOpen: true }, written), ['gone']],
  // A panel takes the whole row and gives it back.
  [
    show({ changesOpen: true }, written), ['click', CHANGES], ['modes'], ['wait', 15], ['wait', 1], ['wait', 259], ['wait', 1], ['click', CHANGES], ['modes'], ['wait', 16], ['wait', 260], ['click', CHANGES], ['wait', 16], ['wait', 100], ['click', CHANGES], ['wait', 16], ['wait', 260],
    show({ changesOpen: false }, written), ['gone'],
  ],
  // One that was large already does not move.
  [['store', { changesViewMode: { 'task-1': 'expanded' } }], show({ changesOpen: true }), show({ changesOpen: true, dormant: true }), show({ changesOpen: true, isFocused: true, host: { projectId: '', config: { ...HOST.config, defaultBaseBranch: '' } } }), show({ changesOpen: true, browserOpen: true }), ['gone']],
  [show({ changesOpen: true }), ['click', CHANGES], ['gone'], ['modes']],
  [show({ changesOpen: true, host: { config: { ...HOST.config, defaultBaseBranch: 'trunk' } } }), ['gone']],
  // The Browser pane is one and the same as long as the window keeps it.
  [
    show({ browserOpen: true, linksInBrowser: true }, written), ['store', { browserHeldTasks: ['task-1'] }], show({ browserOpen: false }, written), show({ changesOpen: true }, written), ['click', CHANGES], ['wait', 16], ['wait', 260], show({ changesOpen: true, dormant: true, parked: true }, written),
    show({ browserOpen: true, dormant: true, retainedProjectId: 'p9' }, written), show({ browserOpen: true, concealed: true, dormant: true }, written), show({ browserOpen: true }, written), ['press', DIVIDER], ['press', DIVIDER], show({}, written), ['store', { browserHeldTasks: [] }], ['gone'],
  ],
  [show({ browserOpen: true }), ['popOuts', ['browser:p1:task-1']], show({ browserOpen: true, changesOpen: true }), ['popOuts', ['browser:p1:task-1', 'changes:p1:task-1']], ['popOuts', []], ['store', { browserHeldTasks: ['task-1'] }], show(), ['popOuts', ['browser:p1:task-1']], ['gone']],
  // An agent works in it.
  [show({ browserOpen: true }), ['drives', 's1', true], ['wait', 0], ['drives', 's1', false], ['wait', 4999], ['wait', 1], ['drives', 's1', true], ['wait', 0], show(), ['store', { sessionActivity: { s1: 'idle' } }], show({ browserOpen: true }), ['drives', 's1', false], ['gone']],
  // The shell.
  [
    show(), SHELL_OPEN, ['click', SHELL_PANE], ['modes'], ['wait', 16], ['wait', 260], ['click', SHELL_PANE], ['wait', 16], ['wait', 260], show({ dormant: true }), show({ changesOpen: true }), show(), ['popOuts', ['shell:p1:task-1']], ['popOuts', []], show({ retainedProjectId: 'p9', dormant: false }), show(),
    ['store', { sessions: [session('s1')] }], ['gone'],
  ],
  [SHELL_OPEN, show({ host: { projectId: '' } }), ['gone']],
  // It waits for its turn.
  [
    ['store', { queueSnapshot: { columns: [line({ waiting: [waits('s1')] })], global: [] } }], show({ displayKind: 'queued' }), show({ displayKind: 'queued', changesOpen: true }), ['press', DIVIDER], ['press', DIVIDER], ['click', CHANGES], ['wait', 300], show({ displayKind: 'queued', descriptionPeekOpen: true }, written),
    show({ displayKind: 'queued', sessionId: null }), ['gone'],
  ],
  // It starts.
  [show(starts, written), ['store', { spawnProgress: { 'task-1': 'Creating worktree...' } }], show({ ...starts, descriptionPeekOpen: true }, written), ['press', DIVIDER], show({ ...starts, changesOpen: true, descriptionPeekOpen: true }, written), show({ sessionId: 's1' }, written), ['gone']],
  // It is paused.
  ...(['user', 'low_memory', 'auto', 'system', null] as const).map((suspendedBy): Step[] => [show({ ...paused, suspendedBy }), ['gone']]),
  [show({ ...paused, suspendedBy: 'user', startBlockedReason: 'never_started' }), ['click', '<button'], show({ ...paused, toggling: true, pendingAction: 'pausing', suspendedBy: 'user' }), show({ ...paused, toggling: true, pendingAction: 'resuming' }), show({ ...paused, toggling: true }), ['gone']],
  [
    show({ ...paused, resumeFailed: true, suspendedBy: 'user' }), show({ ...paused, resumeFailed: true, canReset: true }), ['click', '<button', { at: 1 }], show({ ...paused, resumeFailed: true, canReset: true, resumeError: 'The folder is gone.' }), show({ ...paused, resumeFailed: true, canReset: true, resumeError: '' }),
    show({ ...paused, canReset: true }), ['gone'],
  ],
  [show({ ...paused, changesOpen: true }), ['click', CHANGES], ['wait', 300], SHELL_OPEN, show(paused), ['click', SHELL_PANE], ['gone']],
  [show({ ...paused, pendingCommandLabel: 'Running /test' }), show({ ...paused, pendingCommandLabel: 'Running /test', changesOpen: true }), ['click', CHANGES], show({ ...paused, pendingCommandLabel: '' }), ['gone']],
  // In To Do and in Done a paused session shows nothing of itself.
  [show({ ...paused, isInTodo: true, laneRole: 'todo' }), show({ ...paused, isInDone: true, laneRole: 'done' }, written), show({ laneRole: 'todo', isInTodo: true }), ['gone']],
  // No agent.
  [show(none), show(none, written), show({ ...none, savedAttachments: FILES }), show({ ...none, hasSessionContext: true }, written), show(none, task({ labels: ['bug'] })), show(none, task({ priority: 3 })), show(none, task({ description: 'Text', priority: 3 })), ['gone']],
  [show({ ...none, changesOpen: true }), show({ ...none, changesOpen: true, savedAttachments: FILES }, written), ['click', CHANGES], ['wait', 300], show({ ...none, changesOpen: false }, written), ['gone']],
  [show({ displayKind: 'exited' }, written), show({ displayKind: 'initializing' }, written), ['gone']],
  // Its work is done.
  [show({ isArchived: true, savedAttachments: FILES, retainedProjectId: 'p9' }, written), ['click', 'completed-task-tabs-description'], ['gone']],
  [show({ isArchived: true, isFocused: true }), ['gone']],
];

/** A panel's mode is saved a moment later. What still waits to be saved would reach the next scene. */
const SAVED: Step = ['wait', 1000];
const taskDetailBody = async (played: Step[]): Promise<unknown[]> => {
  // The panel of the changes is loaded once in the life of a page. The port has it from the start.
  await body([show({ changesOpen: true }), ['wait', 1000], ['gone']]);
  return body(played);
};
const inputs = (scenes: Step[][]) => scenes.map((played): [Step[]] => [played]);
export default {
  'body-parts': { call: small, inputs: inputs(smallScenes) },
  'queued-placeholder': { call: queued, inputs: inputs(queuedScenes) },
  'task-detail-body': { call: taskDetailBody, inputs: inputs(bodyScenes.map((played): Step[] => [...played, SAVED])) },
};

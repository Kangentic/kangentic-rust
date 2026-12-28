// The app's root on the real stores, with nothing drawn below it: what it loads, and what it does with each push.
import { turnDark } from './appearance';
import type { Scene, Step } from '../../../hooks/fixtures/record/page';
import { replaceGlobals } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { App } from '../../../../../src/renderer/App';
import { cancelAutoNameTimersAndClear } from '../../../../../src/renderer/lib/auto-name-scheduler';
import { resetCoalescerForHmr } from '../../../../../src/renderer/lib/session-update-coalescer';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import * as sounds from '../../../../../src/renderer/utils/event-sound-player';
import * as closing from '../../../../../src/renderer/utils/window-closing';
import { DEFAULT_CONFIG, type NotificationEventKey } from '../../../../../src/shared/types';
import { playStores, type Data } from './app-stores';
import { project, session, swimlane, task } from './rows';

// The root's own timing of its first drawing is for development builds.
process.env.NODE_ENV = 'production';

const { BUILT_IN_URLS } = sounds as unknown as { BUILT_IN_URLS: Record<string, unknown> };
const { windowClosingState } = closing as unknown as { windowClosingState: { closing: boolean } };
const EVENTS = Object.keys(DEFAULT_CONFIG.notifications.sounds) as NotificationEventKey[];

class QuietAudio {
  play(): Promise<void> { return Promise.resolve(); }
  pause(): void {}
  addEventListener(): void {}
  removeEventListener(): void {}
}

/** Lets the sound player forget when it last played. A time that is no number is never too soon after it. */
async function forgetSounds(): Promise<void> {
  const { now } = Date;
  Object.assign(globalThis, { Audio: QuietAudio });
  const { config } = useConfigStore.getState();
  const chosen = Object.fromEntries(EVENTS.map((event) => [event, 'chime']));
  useConfigStore.setState({ config: { ...config, notifications: { ...DEFAULT_CONFIG.notifications, sounds: chosen as never } } });
  sounds.previewEventSound('onAgentIdle', 'off');
  Date.now = () => Number.NaN;
  for (const event of EVENTS) sounds.playEventSound(event);
  Date.now = now;
  for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
  sounds.previewEventSound('onAgentIdle', 'off');
}

async function playApp(steps: Step[]): Promise<unknown[]> {
  cancelAutoNameTimersAndClear();
  resetCoalescerForHmr();
  windowClosingState.closing = false;
  await forgetSounds();
  return playStores(steps, (scene: Scene) => {
    replaceGlobals({
      Audio: class extends QuietAudio {
        constructor(source: unknown) {
          super();
          scene.note('sound', Object.entries(BUILT_IN_URLS).find(([, url]) => url === source)?.[0] ?? 'custom');
        }
      },
    });
    return {
      mount: () => { mount(() => App(), {}); },
      push: (method: string, ...values: unknown[]) => { scene.push(method, ...values); },
      online: () => { scene.dispatch('online'); },
      dark: turnDark,
      unload: () => {
        scene.dispatch('beforeunload');
        scene.note('closing', closing.isWindowClosing());
      },
    };
  });
}

const push = (method: string, ...values: unknown[]): Step => ['push', method, ...values];
const answer = (name: string, value: unknown): Step => ['answer', name, value];
const fail = (name: string, message: string): Step => ['fail', name, message];
const wait = (milliseconds: number): Step => ['wait', milliseconds];
const card: Step = ['click', 'card'];
const button: Step = ['click', 'button'];

// ---- What a window loads ----

const settings = (config: Data): Step[] => [answer('config.get', config), answer('config.getGlobal', config)];
const known = { onboardedProjectIds: ['alpha'], lastWhatsNewShownVersion: '0.73.0' };
const graphics = (more: Data = {}): Data => ({ softwareRendering: false, webglAvailable: true, webglFeatureStatus: 'enabled', noticePending: false, ...more });
const announcement = { announcement: { id: 'n1', title: 'News', body: 'Text', links: [] }, firstSeenAt: '2026-10-01T00:00:00.000Z', readAt: null };
const status = (phase: string, more: Data = {}): Data => ({ phase, passwordRequired: false, supported: true, ...more });

const launches: Record<string, Step[]> = {
  'a launch, all of it': [
    ['mount'], ...settings(known), answer('app.getVersion', '0.74.0'), answer('agents.list', []), answer('git.detect', { found: true, path: '/bin/git', version: '2.50.0', meetsMinimum: true }),
    answer('projects.list', [project('alpha')]), answer('projectGroups.list', []), answer('projects.getCurrent', project('alpha')), answer('projects.pausedTasks', {}), answer('popOut.listOpen', ['stats']),
    answer('updater.getStatus', status('up-to-date')), answer('gpuHealth.readStatus', graphics()), answer('crashNotice.take', null), answer('announcements.getHistory', [announcement]),
    answer('workflows.listAll', []), answer('browser.getOffscreenSurfaces', [{ taskId: 'a1', driving: true }]), answer('browser.getCrashedSurfaces', { a2: 'crashed' }), answer('accounts.list', { cards: [], checked: true, removedNames: {} }),
  ],
  'the version comes first': [['mount'], answer('app.getVersion', '0.74.0'), ...settings(known)],
  'no version was seen yet': [['mount'], ...settings({}), answer('app.getVersion', '0.74.0')],
  'the version cannot be read': [['mount'], ...settings(known), fail('app.getVersion', 'The host is gone')],
  'the settings cannot be read': [['mount'], fail('config.get', 'The host is gone'), answer('projects.list', [project('alpha')]), answer('app.getVersion', '0.74.0')],
  'projects from before the panel': [['mount'], answer('projects.list', [project('alpha'), project('beta')]), ...settings({ monitor: { layout: 'table' } })],
  'no projects from before the panel': [['mount'], ...settings({}), answer('projects.list', [])],
  'the panel of old projects cannot be saved': [['mount'], ...settings({}), answer('projects.list', [project('alpha')]), fail('config.set', 'The disk is full')],
  'the computer turns dark': [['mount'], ['dark', true], ['dark', true], ['dark', false]],
  'the projects cannot be read': [['mount'], ...settings({}), fail('projects.list', 'The host is gone')],
  'what may fail in silence': [
    ['mount'], fail('agents.list', 'The host is gone'), fail('git.detect', 'The host is gone'), fail('popOut.listOpen', 'The host is gone'), fail('announcements.getHistory', 'The host is gone'), fail('sessions.getQueueSnapshot', 'The host is gone'),
  ],
  'software graphics with a notice': [
    ['mount'], answer('gpuHealth.readStatus', graphics({ softwareRendering: true, webglAvailable: false, noticePending: true })), button,
  ],
  'software graphics with no notice': [['mount'], answer('gpuHealth.readStatus', graphics({ softwareRendering: true, webglAvailable: false }))],
  'graphics that cannot be read': [['mount'], fail('gpuHealth.readStatus', 'The host is gone')],
  'a crash of the last run': [['mount'], answer('crashNotice.take', { kind: 'app', crashedAt: '2026-10-04T11:30:00.000Z' })],
  'a crash that is told later': [['mount'], answer('crashNotice.take', null), push('crashNotice.onReady'), answer('crashNotice.take', { kind: 'window', crashedAt: null })],
  'a crash that cannot be read': [['mount'], fail('crashNotice.take', 'The host is gone')],
  'the MCP server is out of reach': [['mount'], push('mcpServer.onConnectionFailed', { error: 'connect ECONNREFUSED' }), button],
  'the network is back': [['mount'], ['online'], answer('updater.checkForUpdate', null), ['online'], fail('updater.checkForUpdate', 'The host is gone')],
  'the window goes': [['mount'], ['unload']],
  'pushes about the app': [
    ['mount'], push('projects.onAutoOpened', project('beta')), push('projects.onPathMissing', project('gamma')), push('projects.onPausedTasksChanged', { alpha: [{ taskId: 'a1', displayId: 1, title: 'One', columnName: 'Doing', suspendedBy: 'user' }] }),
    push('popOut.onChanged', ['stats']), push('updater.onStatus', status('ready', { version: '0.75.0' })), push('announcements.onChanged', { history: [announcement] }),
    push('browser.onOffscreenSurfaces', [{ taskId: 'a1', driving: false }]), push('browser.onCrashedSurfaces', { a1: 'crashed' }),
  ],
  'the list of projects changed': [
    ['mount'], answer('projects.list', []), answer('projects.getCurrent', null), push('projects.onListChanged'), answer('projects.list', [project('alpha')]), answer('projects.getCurrent', project('alpha')),
  ],
};

// ---- An open board ----

const alphaTasks = [task('a1', { session_id: 's1', agent: 'claude' }), task('a2'), task('a3', { agent: '' })];
const running = [session('s1', 'a1', 'alpha'), session('s2', 'a2', 'alpha', { agentSessionId: 'old' })];
/** The project `alpha` on the screen, with its board, its sessions and these settings. */
const board = (config: Data = {}, state: Data = {}): Step[] => [
  ['lay', 'project', { currentProject: project('alpha'), projects: [project('alpha'), project('beta')] }], ['mount'],
  ['lay', 'config', { config }], ['lay', 'board', { tasks: alphaTasks, swimlanes: [swimlane('todo', { role: 'todo' }), swimlane('doing', { position: 1 })] }],
  ['lay', 'session', { sessions: running, ...state }],
];
const nobody: Step[] = [['mount']];
const notices = (more: Data): Data => ({ notifications: more });
const quiet = notices({ toasts: Object.fromEntries(EVENTS.map((event) => [event, false])) });
const loud = notices({ sounds: Object.fromEntries(EVENTS.map((event, index) => [event, ['chime', 'rise', 'fall', 'tick'][index % 4]])) });
const muted = notices({ muted: true });

const usage = (id: string): Data => ({
  contextWindow: { usedPercentage: 10, usedTokens: 10, cacheTokens: 0, totalInputTokens: 10, totalOutputTokens: 1, contextWindowSize: 200000 },
  cost: { totalCostUsd: 0.5, totalDurationMs: 100 }, model: { id, displayName: id },
});
const idle = { kind: 'idle', since: 1 };
const busy = { kind: 'turn-active' };
const terminal = { transientSessions: { 'beta::one': { projectId: 'beta', slot: 'one', sessionId: 'c1', branch: null } } };

// ---- A task that gets its name from its text ----

const nameless = task('a4', { title: 'todo', description: 'Fix the login' });
const named = session('s4', 'a4', 'alpha');
/** The board with a task that has no name yet, and an agent that can name it. */
const naming: Step[] = [
  ...board(), ['lay', 'board', { tasks: [...alphaTasks, nameless] }],
  ['lay', 'config', { globalConfig: { automation: { agent: 'claude' } }, agentList: [{ name: 'claude', displayName: 'Claude', found: true, path: null, version: null, permissions: [], defaultPermission: 'default', supportsAnswerFromContext: true, supportsSummarize: true }] }],
  push('sessions.onStatus', 's4', named),
];
/** A workflow of one task, in this state. */
const workflowOf = (state: string): Data => ({
  workflow: {
    id: 'w1', title: 'Port', brief: null, source_task_id: null, state, draft: null, color_slot: 1, revision: 1, created_at: '2026-10-01T00:00:00.000Z', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null,
    agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
  },
  taskCount: 1, doneCount: 0, inProgressCount: 1, queuedCount: 0, blockedCount: 0, neverStartedCount: 0, boardTasks: {}, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [],
});
const inWorkflow = (state: string): Step[] => [
  ...board({}, { sessionActivity: { s1: 'thinking' } }), ['lay', 'board', { tasks: [task('a1', { session_id: 's1', workflow_id: 'w1', workflow_project_id: 'alpha' })] }], ['lay', 'workflow', { summaries: [workflowOf(state)] }],
];

const sessions: Record<string, Step[]> = {
  'a task gets its name': [
    ...naming, wait(29999), wait(1), answer('agent.summarize', { ok: true, title: 'Fix the login' }), push('sessions.onActivity', 's4', 'thinking', busy, 'alpha'), push('sessions.onActivity', 's4', 'idle', idle, 'alpha'),
    answer('tasks.update', { ...nameless, title: 'Fix the login' }), card, push('sessions.onStatus', 's4', named), wait(30000),
  ],
  'a task gets its name while its agent waits': [...naming, push('sessions.onActivity', 's4', 'idle', idle, 'alpha'), wait(30000), answer('agent.summarize', { ok: true, title: 'Fix the login' }), fail('tasks.update', 'The host is gone')],
  'the session of a task with no name ends': [...naming, wait(20000), push('sessions.onExit', 's4', 1, 'alpha'), push('sessions.onStatus', 's4', named), wait(20000), wait(10000)],
  'the numbers load again after a session': [...board(), ['lay', 'usageDashboard', { statsOpen: true }], push('sessions.onExit', 's1', 1, 'alpha', false), wait(999), wait(1), fail('usage.getDashboardStats', 'The host is gone')],
  'an agent goes idle in a running workflow': [...inWorkflow('running'), push('sessions.onActivity', 's1', 'idle', idle, 'alpha')],
  'an agent asks in a running workflow': [...inWorkflow('running'), push('sessions.onActivity', 's1', 'permission', { kind: 'permission', since: 1, waitKind: 'question' }, 'alpha')],
  'an agent goes idle in a paused workflow': [...inWorkflow('paused'), push('sessions.onActivity', 's1', 'idle', idle, 'alpha')],
  'a Command Terminal goes idle': [...board({}, { sessions: [session('c1', 'c', 'alpha', { transient: true })], sessionActivity: { c1: 'thinking' } }), push('sessions.onActivity', 'c1', 'idle', idle, 'alpha')],
  'an agent goes idle while a Design agent works': [
    ...board({}, { sessions: [...running, session('d1', 'design', 'alpha', { transient: true, designAgentFor: 'a1' })], sessionActivity: { s1: 'thinking', d1: 'thinking' } }),
    push('sessions.onActivity', 's1', 'idle', idle, 'alpha'), push('sessions.onActivity', 'd1', 'idle', idle, 'alpha'), card,
  ],
  'a session starts': [...board(), push('sessions.onStatus', 's3', session('s3', 'a3', 'alpha')), push('sessions.onRemoved', 's3', session('s3', 'a3', 'alpha'))],
  'a conversation moves': [...board(), push('sessions.onStatus', 's2', session('s2', 'a2', 'alpha', { agentSessionId: 'new' })), card],
  'a conversation gets its first name': [...board(), push('sessions.onStatus', 's1', session('s1', 'a1', 'alpha', { agentSessionId: 'new' }))],
  'a conversation loses its name': [...board(), push('sessions.onStatus', 's2', session('s2', 'a2', 'alpha'))],
  'a conversation moves for a task off the board': [
    ...board({}, { sessions: [session('s9', 'gone', 'alpha', { agentSessionId: 'old' })] }), push('sessions.onStatus', 's9', session('s9', 'gone', 'alpha', { agentSessionId: 'new' })),
  ],
  'a conversation moves elsewhere': [
    ...board({}, { sessions: [session('s9', 'b1', 'beta', { agentSessionId: 'old' })] }), push('sessions.onStatus', 's9', session('s9', 'b1', 'beta', { agentSessionId: 'new' })),
  ],
  'a conversation of a paused session moves': [...board(), push('sessions.onStatus', 's2', session('s2', 'a2', 'alpha', { status: 'suspended', agentSessionId: 'new' }))],
  'a conversation of a Command Terminal moves': [
    ...board({}, { sessions: [session('c1', 'c', 'alpha', { transient: true, agentSessionId: 'old' })] }), push('sessions.onStatus', 'c1', session('c1', 'c', 'alpha', { transient: true, agentSessionId: 'new' })),
  ],
  'the queue': [...board(), push('sessions.onQueueChanged', { columns: [], global: [] }), answer('sessions.getQueueSnapshot', { columns: [], global: [] })],
  'a session ends well': [...board(loud), push('sessions.onExit', 's1', 0, 'alpha'), card, wait(1000)],
  'a session ends badly': [...board(), push('sessions.onExit', 's1', 1)],
  'a session of a task known by the row alone ends': [...board(), push('sessions.onExit', 's2', 2, 'alpha'), card],
  'a session nobody knows ends': [...board(), push('sessions.onExit', 'a-long-session-id', 3, 'alpha')],
  'a session nobody knows ends, with no project': [...nobody, push('sessions.onExit', 'a-long-session-id', 3), wait(1000)],
  'a session ends with an empty project': [...board(), push('sessions.onExit', 's1', 1, '')],
  'a session ends elsewhere': [...board(), push('sessions.onExit', 's1', 1, 'beta'), wait(1000)],
  'a session is ended on purpose': [...board(), push('sessions.onExit', 's1', 1, 'alpha', true), wait(1000)],
  'a paused session ends': [...board({}, { sessions: [session('s1', 'a1', 'alpha', { status: 'suspended' })] }), push('sessions.onExit', 's1', 1, 'alpha'), wait(1000)],
  'a Command Terminal ends': [...board({}, { sessions: [session('c1', 'c', 'alpha', { transient: true })] }), push('sessions.onExit', 'c1', 1, 'alpha'), wait(1000)],
  'a session ends with its toast off': [...board(quiet), push('sessions.onExit', 's1', 1, 'alpha')],
  'every terminal ends at once': [
    ...board(loud), push('sessions.onExit', 's1', -2, 'alpha'), push('sessions.onExit', 's2', -2, 'alpha'), wait(4999), push('sessions.onExit', 's1', -2, 'alpha'), wait(5000), push('sessions.onExit', 's2', -2, 'beta'),
  ],
  'every terminal ends at once with the toast off': [
    ...board(quiet), push('sessions.onExit', 's1', -2, 'alpha'), ['lay', 'config', { config: { notifications: DEFAULT_CONFIG.notifications } }], push('sessions.onExit', 's2', -2, 'alpha'), wait(5000), push('sessions.onExit', 's2', -2, 'alpha'),
  ],
  'a first output and a trail': [...board(), push('sessions.onFirstOutput', 's1', 'alpha'), push('sessions.onMessageTrail', 's1', [{ uuid: 'u', ts: 1, text: 'Hello' }], 'alpha')],
  'usage teaches a model': [...board(), push('sessions.onUsage', 's1', usage('model-one'), 'alpha'), wait(16)],
  'usage of a session without a task': [...board(), push('sessions.onUsage', 's2', usage('model-one'), 'alpha'), wait(16)],
  'usage of a task with no agent': [
    ['lay', 'project', { currentProject: project('alpha') }], ['mount'], ['lay', 'board', { tasks: [task('a3', { session_id: 's3', agent: '' })] }], push('sessions.onUsage', 's3', usage('model-one'), 'alpha'), wait(16),
  ],
  'usage with no model': [...board(), push('sessions.onUsage', 's1', usage(''), 'alpha'), wait(16)],
  'usage from elsewhere': [...board({}, terminal), push('sessions.onUsage', 's1', usage('model-one'), 'beta'), push('sessions.onUsage', 'c1', usage('model-one'), 'beta'), push('sessions.onUsage', 's1', usage('model-two'), ''), wait(16)],
  'events': [
    ...board(), push('sessions.onEvent', 's1', { ts: 1, type: 'tool_start', tool: 'Bash' }, 'alpha'), push('sessions.onEvent', 's1', { ts: 2, type: 'tool_end', tool: 'Bash' }, 'beta'), push('sessions.onEvent', 's1', { ts: 3, type: 'tool_end', tool: 'Bash' }, ''), wait(16),
  ],
  'the monitor': [...board(), push('monitor.onChanged', { rows: [], generatedAt: '2026-10-04T12:00:00.000Z' })],
  'an agent goes idle': [...board(loud), push('sessions.onActivity', 's1', 'thinking', busy, 'alpha'), push('sessions.onActivity', 's1', 'idle', idle, 'alpha'), card, push('sessions.onActivity', 's1', 'idle', { ...idle, since: 2 }, 'alpha')],
  'an agent asks': [...board(), push('sessions.onActivity', 's1', 'thinking', busy, 'alpha'), push('sessions.onActivity', 's1', 'permission', { kind: 'permission', since: 1, waitKind: 'approval' }, 'alpha')],
  'an agent of a task off the board goes idle': [...board({}, { sessions: [session('a-long-session-id', 'gone', 'alpha')] }), push('sessions.onActivity', 'a-long-session-id', 'thinking', busy, 'alpha'), push('sessions.onActivity', 'a-long-session-id', 'idle', idle, 'alpha')],
  'an agent goes idle by its own call': [
    ...board({ autoFocusIdleSession: true }, { activeSessionId: 's2' }), push('sessions.onActivity', 's1', 'thinking', busy, 'alpha'), push('sessions.onActivity', 's1', 'idle', { ...idle, inOwnCall: true }, 'alpha'),
  ],
  'an agent goes idle with its toast off': [...board(quiet), push('sessions.onActivity', 's1', 'thinking', busy, 'alpha'), push('sessions.onActivity', 's1', 'idle', idle, 'alpha')],
  'the panel follows an idle agent': [
    ...board({ autoFocusIdleSession: true }, { activeSessionId: 's2', sessionActivity: { s1: 'thinking', s2: 'thinking' } }), push('sessions.onActivity', 's1', 'idle', idle, 'alpha'),
  ],
  'the panel stays when the setting is off': [
    ...board({ autoFocusIdleSession: false }, { activeSessionId: 's2', sessionActivity: { s1: 'thinking', s2: 'thinking' } }), push('sessions.onActivity', 's1', 'idle', idle, 'alpha'),
  ],
  'an open task goes idle': [
    ...board({ autoFocusIdleSession: true }, { activeSessionId: 's2', dialogSessionIds: ['s1'], sessionActivity: { s1: 'thinking', s2: 'thinking' } }), push('sessions.onActivity', 's1', 'idle', idle, 'alpha'),
  ],
  'an agent goes idle elsewhere': [
    ...board({ autoFocusIdleSession: true }, { activeSessionId: 's2', sessions: [...running, session('s9', 'b1', 'beta')], sessionActivity: { s9: 'thinking' } }), push('sessions.onActivity', 's9', 'idle', idle, 'beta'), push('sessions.onActivity', 's9', 'thinking', busy, ''), push('sessions.onActivity', 's9', 'idle', idle, ''),
  ],
  'an idle agent is paused': [...board(loud), push('sessions.onIdleTimeout', 's1', 'a1', 1, 'alpha'), card, push('sessions.onIdleTimeout', 'a-long-session-id', 'gone', 30, 'alpha')],
  'an idle agent is paused elsewhere': [...board(), push('sessions.onIdleTimeout', 's1', 'a1', 5, 'beta'), push('sessions.onIdleTimeout', 's1', 'a1', 5)],
  'an idle agent is paused while muted': [...board(muted), push('sessions.onIdleTimeout', 's1', 'a1', 5, 'alpha')],
  'an idle agent is paused with no project': [...nobody, push('sessions.onIdleTimeout', 's1', 'a1', 5)],
};

const progress = (id: string, label: string | null): Step => push('tasks.onSpawnProgress', id, label);
const stalls: Record<string, Step[]> = {
  'a slow start': [...board(loud), progress('a1', 'Creating worktree...'), wait(4000), progress('a1', 'Running setup script...'), wait(3999), wait(1), card, answer('window.isFocused', false), progress('a1', null)],
  'a start in time': [...board(), progress('a1', 'Creating worktree...'), wait(7999), progress('a1', null), wait(10000)],
  'a start that waits for the git queue': [...board(), progress('a1', 'Waiting for another task...'), progress('a2', 'Fetching (waiting 12s)'), progress('a3', 'Fetching (waiting for you)'), wait(8000)],
  'a slow start with nothing to say': [...board(), progress('a1', ''), wait(8000)],
  'a slow start of a task off the board': [...board(), progress('gone', 'Creating worktree...'), wait(8000)],
  'a slow start in a window that is looked at': [...board(), progress('a1', 'Creating worktree...'), wait(8000), answer('window.isFocused', true)],
  'a slow start when nobody can say who looks': [...board(), progress('a1', 'Creating worktree...'), wait(8000), fail('window.isFocused', 'The host is gone')],
  'a slow start with its toast off': [...board(quiet), progress('a1', 'Creating worktree...'), wait(8000), answer('window.isFocused', false)],
  'a slow start with its notice off': [...board(notices({ desktop: { onSpawnStalled: false } })), progress('a1', 'Creating worktree...'), wait(8000)],
  'a slow start with no project': [['mount'], ['lay', 'board', { tasks: alphaTasks }], progress('a1', 'Creating worktree...'), wait(8000)],
  'two slow starts of one task': [
    ...board(), progress('a1', 'One'), wait(8000), answer('window.isFocused', false), progress('a1', null), progress('a1', 'Two'), wait(8000), progress('a1', null), progress('a1', 'Three'), wait(8000), answer('window.isFocused', false),
  ],
};

const command = (more: Data = {}): Data => ({ taskId: 'a1', taskTitle: 'One', projectId: 'alpha', state: 'confirmed', command: '/review', reason: null, discardedDraft: null, interruptedTurn: false, escalated: false, ...more });
const tasks: Record<string, Step[]> = {
  'a start is blocked': [...board(), push('tasks.onSpawnBlocked', 'a1', 'One', '  Run `git init`\n', 'alpha'), card],
  'a start is blocked, whose project is not named': [...board(), push('tasks.onSpawnBlocked', 'a1', 'One', 'No.'), push('tasks.onSpawnBlocked', 'a1', 'One', 'No.', ''), push('tasks.onSpawnBlocked', 'b1', 'Two', 'No.', 'beta')],
  'a start is blocked with no project open': [...nobody, push('tasks.onSpawnBlocked', 'a1', 'One', 'No.'), push('tasks.onSpawnBlocked', 'a1', 'One', 'No.', 'alpha')],
  'a stop script fails': [
    ...board(), push('tasks.onStopScriptFailed', { projectId: 'alpha', taskId: 'a1', taskTitle: 'One', failure: { kind: 'exit-code', exitCode: 2, detail: 'no such file' } }), card,
    push('tasks.onStopScriptFailed', { projectId: 'beta', taskId: 'b1', taskTitle: 'Two', failure: { kind: 'timeout', timeoutMs: 60000 } }),
  ],
  'a conversation is gone': [
    ...board(), push('tasks.onConversationExpired', { projectId: 'beta', taskId: 'b1', taskTitle: 'Two', lastActiveAt: null }), push('tasks.onConversationExpired', { projectId: 'alpha', taskId: 'a1', taskTitle: 'One', lastActiveAt: null }),
    answer('tasks.takeConversationExpired', [{ projectId: 'alpha', taskId: 'a1', taskTitle: 'One', lastActiveAt: '2026-09-01T00:00:00.000Z' }]),
  ],
  'a conversation is gone with no project open': [...nobody, push('tasks.onConversationExpired', { projectId: '', taskId: 'a1', taskTitle: 'One', lastActiveAt: null })],
  'warnings of a start': [
    ...board(), push('tasks.onSpawnWarning', 'a1', 'Exit code 1.', 'alpha', 'setup-script-failed'), push('tasks.onSpawnWarning', 'a1', 'Offline', 'alpha', 'base-not-refreshed'), push('tasks.onSpawnWarning', 'a1', 'Offline', ''), push('tasks.onSpawnWarning', 'b1', 'Offline', 'beta'),
  ],
  'a command fails': [
    ...board(), push('tasks.onAutoCommandResult', command({ state: 'failed', reason: 'the agent is gone' })), card, push('tasks.onAutoCommandResult', command({ state: 'failed', reason: '' })), push('tasks.onAutoCommandResult', command({ state: 'failed', projectId: 'beta' })),
  ],
  'what a command cost': [
    ...board(), push('tasks.onAutoCommandResult', command()), push('tasks.onAutoCommandResult', command({ escalated: true, discardedDraft: 'text', interruptedTurn: true })), push('tasks.onAutoCommandResult', command({ escalated: true, interruptedTurn: true })),
    push('tasks.onAutoCommandResult', command({ state: 'escalated', escalated: true })), push('tasks.onAutoCommandResult', command({ discardedDraft: 'text', interruptedTurn: true })), push('tasks.onAutoCommandResult', command({ interruptedTurn: true, discardedDraft: '' })), push('tasks.onAutoCommandResult', command({ discardedDraft: '' })),
  ],
  'a command with no project': [...nobody, push('tasks.onAutoCommandResult', command({ projectId: '', interruptedTurn: true })), push('tasks.onAutoCommandResult', command({ projectId: null, interruptedTurn: true }))],
  'a plan is done': [...board(loud), push('tasks.onAutoMoved', 'a1', 'doing', 'One', 'alpha'), card, answer('window.isFocused', false), push('tasks.onAutoMoved', 'a1', 'gone', 'One', 'alpha')],
  'a plan is done, whose project is not named': [...board(), push('tasks.onAutoMoved', 'a1', 'doing', 'One'), push('tasks.onAutoMoved', 'a1', 'doing', 'One', '')],
  'a plan is done elsewhere': [...board(), push('tasks.onAutoMoved', 'b1', 'doing', 'Two', 'beta'), answer('window.isFocused', true)],
  'a plan is done with its notices off': [...board({ notifications: { toasts: { onPlanComplete: false }, desktop: { onPlanComplete: false } } }), push('tasks.onAutoMoved', 'a1', 'doing', 'One', 'alpha')],
  'a plan is done in a project nobody knows': [...board(), push('tasks.onAutoMoved', 'g1', 'doing', 'Three', 'gamma'), answer('window.isFocused', false)],
  'a plan is done twice': [
    ...board(), push('tasks.onAutoMoved', 'a1', 'doing', 'One', 'alpha'), answer('window.isFocused', false), wait(9999), push('tasks.onAutoMoved', 'a1', 'doing', 'One', 'alpha'), wait(1), push('tasks.onAutoMoved', 'a1', 'doing', 'One', 'alpha'), answer('window.isFocused', false),
  ],
};

/** What an agent did to a task or a column: about the open project, about another one, and with no project. */
const byAgent = (method: string, ...values: unknown[]): Step[] => [
  ...board(), push(method, ...values, 'alpha'), wait(249), push(method, ...values), wait(249), wait(1), push(method, ...values, 'beta'), push(method, ...values, ''), wait(250),
];
const byAgents: Record<string, Step[]> = {
  'a task is created by an agent': [...byAgent('tasks.onCreatedByAgent', 'a9', 'Nine', 'Doing'), card],
  'a task is changed by an agent': [...byAgent('tasks.onUpdatedByAgent', 'a1', 'One'), card],
  'a task of another project is changed by an agent': [...board(), push('tasks.onUpdatedByAgent', 'b1', 'Two', 'beta'), card],
  'a task is changed by an agent with no project open': [...nobody, push('tasks.onUpdatedByAgent', 'a1', 'One'), push('tasks.onCreatedByAgent', 'a1', 'One', 'Doing', 'alpha')],
  'a task is deleted by an agent': byAgent('tasks.onDeletedByAgent', 'a1', 'One'),
  'a session is found again': byAgent('tasks.onSessionResync'),
  'a pull request is linked': byAgent('tasks.onPrLinkChanged'),
  'a task is moved by a phone': byAgent('tasks.onMovedByMobile'),
  'a task is moved by an automation': byAgent('tasks.onMovedByAutomation'),
  'a task is changed in another window': byAgent('tasks.onChangedInOtherWindow'),
  'a column is changed by an agent': byAgent('swimlanes.onUpdatedByAgent', 'doing', 'Doing'),
  'the backlog is changed by an agent': byAgent('backlog.onChangedByAgent'),
  'the colors of labels change': [...board(), push('backlog.onLabelColorsChanged')],
};

const failure = (more: Data = {}): Data => ({ runId: 'r1', automationId: 'm1', automationName: 'Lint', columnName: 'Doing', taskId: 'a1', taskTitle: 'One', projectId: 'alpha', status: 'failed', detail: 'exit code 1', ...more });
const again = (state: string, detail: string | null = null): Data => ({ ok: true, runId: 'r2', automationName: 'Lint', columnName: 'Doing', status: state, detail });
const rerun = (outcome: Step): Step[] => [...board(), push('automations.onRunFailed', failure()), button, outcome];
const automations: Record<string, Step[]> = {
  'an automation fails': [...board(), push('automations.onRunFailed', failure()), card, push('automations.onRunFailed', failure({ detail: null })), push('automations.onRunFailed', failure({ detail: '' }))],
  'an automation fails that cannot run again': [...board(), push('automations.onRunFailed', failure({ runAgainOffered: false })), push('automations.onRunFailed', failure({ runAgainOffered: true }))],
  'an automation fails elsewhere': [...board(), push('automations.onRunFailed', failure({ projectId: 'beta' })), push('automations.onRunFailed', failure({ projectId: '' })), button],
  'an automation fails with no project open': [...nobody, push('automations.onRunFailed', failure({ projectId: '' })), button],
  'it runs again well': rerun(answer('automations.runAgain', again('succeeded', 'all good'))),
  'it runs again and fails': rerun(answer('automations.runAgain', again('failed', 'exit code 2'))),
  'it runs again and is skipped': rerun(answer('automations.runAgain', again('skipped'))),
  'it runs again and is cut short': rerun(answer('automations.runAgain', again('interrupted', ''))),
  'it still runs': rerun(answer('automations.runAgain', again('running'))),
  'it runs again to an end nobody knows': rerun(answer('automations.runAgain', again('later'))),
  'it cannot run again': rerun(answer('automations.runAgain', { ok: false, error: 'the automation is gone' })),
  'the second run breaks': rerun(fail('automations.runAgain', "Error invoking remote method 'automation:runAgain': Error: no")),
  'the second run breaks with no word': rerun(fail('automations.runAgain', '')),
  'the second run breaks and was reported': rerun(fail('automations.runAgain', "Error invoking remote method 'automation:runAgain': Error: no (kangentic:reported)")),
  'it runs again after another project opened': [
    ...board(), push('automations.onRunFailed', failure({ projectId: '' })), push('automations.onRunFailed', failure()), ['lay', 'project', { currentProject: project('beta') }], button, answer('automations.runAgain', again('succeeded')), button,
  ],
  'runs were cut short': [...board(), push('automations.onRunsInterrupted', { projectId: 'alpha', count: 1 }), push('automations.onRunsInterrupted', { projectId: '', count: 2 }), push('automations.onRunsInterrupted', { projectId: 'beta', count: 2 })],
};

const done = (more: Data = {}): Data => ({ workflowId: 'w1', title: 'Port', taskCount: 3, projectId: 'alpha', ...more });
const stalled = (more: Data = {}): Data => ({ workflowId: 'w1', projectId: 'alpha', taskId: 'a1', taskTitle: 'One', reason: 'It waits for you.', ...more });
const reopened = (more: Data = {}): Data => ({ projectId: 'beta', workflowId: 'w1', kind: 'paused', taskDisplayIds: [4], ...more });
const workflows: Record<string, Step[]> = {
  'a workflow is done': [...board(loud), push('tasks.onWorkflowCompleted', done()), card, answer('window.isFocused', false), push('tasks.onWorkflowCompleted', done({ workflowId: 'w2', taskCount: 1 }))],
  'a workflow is done elsewhere': [...board(), push('tasks.onWorkflowCompleted', done({ projectId: 'beta' })), answer('window.isFocused', true)],
  'a workflow is done with its notices off': [...board({ notifications: { toasts: { onWorkflowComplete: false }, desktop: { onWorkflowComplete: false } } }), push('tasks.onWorkflowCompleted', done())],
  'a workflow stalls': [...board(loud), push('tasks.onWorkflowStalled', stalled()), card, push('tasks.onWorkflowStalled', stalled({ taskTitle: '' })), push('tasks.onWorkflowStalled', stalled({ projectId: 'beta' }))],
  'a workflow stalls with its toast off': [...board(quiet), push('tasks.onWorkflowStalled', stalled())],
  'a workflow is paused and goes on': [
    ...board(), push('tasks.onWorkflowReopenNotice', reopened()), card, push('tasks.onWorkflowReopenNotice', reopened({ taskDisplayIds: [4, 12] })), push('tasks.onWorkflowReopenNotice', reopened({ kind: 'resumed' })), push('tasks.onWorkflowReopenNotice', reopened({ kind: 'resumed', taskDisplayIds: [4, 12] })), push('tasks.onWorkflowReopenNotice', reopened({ taskDisplayIds: [] })),
  ],
  'a workflow changes': [...board(), push('workflows.onChanged', { projectId: 'alpha', workflowId: 'w1' })],
};

const leftover = (outcome: string, reason: string | null = null): Data => ({ id: `p-${outcome}`, taskId: 'a1', taskTitle: 'One', pid: 7, label: 'node (vite)', outcome, reason, place: 'worktree' });
const report = (id: string, processes: Data[]): Data => ({ id, stoppingEnabled: true, processes, reportedAt: '2026-10-04T11:59:00.000Z' });
const published = { projectId: 'alpha', taskId: 'a1', artifactId: 'x1', version: 2, artifactName: 'Page', taskTitle: 'One', buttonShown: false, outcome: 'published', url: 'https://example.com/x1' };
const others: Record<string, Step[]> = {
  'a click on a notice': [...board(), push('notifications.onClicked', 'alpha', 'a1')],
  'a click on a notice of another project': [...board(), push('notifications.onClicked', 'beta', 'b1')],
  'a click on a notice while the updates show': [...board(), ['lay', 'updater', { pageOpen: true }], push('notifications.onClicked', 'alpha', 'a1'), push('notifications.onClicked', 'beta', '')],
  'a click on a notice without a task': [...board(), push('notifications.onClicked', 'beta', ''), answer('projects.open', null)],
  'a click on a notice of the Command Terminal': [...board(), push('notifications.onClicked', 'alpha', '__command_terminal__')],
  'a click on a notice of another Command Terminal': [...board(), push('notifications.onClicked', 'beta', '__command_terminal__'), answer('projects.open', null)],
  'a click on a notice of a project that does not open': [...board(), push('notifications.onClicked', 'beta', '__command_terminal__'), fail('projects.open', 'Error: the folder is gone')],
  'a sound for a notice': [...board(loud), push('notifications.onPlaySound', 'onAgentIdle'), push('notifications.onPlaySound', 'onAgentCrash')],
  'a sound of its own': [
    ...board(notices({ sounds: { onAgentIdle: 'custom' }, customSounds: { onAgentIdle: 'mine.wav' } })), push('notifications.onPlaySound', 'onAgentIdle'), answer('notifications.readSound', null), push('notifications.onPlaySound', 'onAgentIdle'), wait(1500), push('notifications.onPlaySound', 'onAgentIdle'), fail('notifications.readSound', 'The host is gone'),
  ],
  'the board config changes': [...board(), push('boardConfig.onChanged', 'beta')],
  'the board config changes with no question': [...board({ skipBoardConfigConfirm: true }), push('boardConfig.onChanged', 'alpha')],
  'the rest of the board config': [
    ...board(), push('boardConfig.onWarnings', 'alpha', ['A column is gone']), push('boardConfig.onWarnings', 'beta', ['Another']), push('boardConfig.onLocalApplied', 'beta'), push('boardConfig.onLocalApplied', 'alpha'), push('boardConfig.onBoardProfilesChanged', 'beta'), push('boardConfig.onBoardProfilesChanged', 'alpha'),
  ],
  'a change is not on the disk': [...board(), push('config.onWriteFailed', 'The disk is full.')],
  'programs were left running': [
    ...board(), push('leftoverProcesses.onReport', report('l1', [leftover('failed')])), button, push('leftoverProcesses.onReport', report('l2', [leftover('stopped')])), card, push('leftoverProcesses.onReport', report('l3', [])), push('leftoverProcesses.onStopSettled', { processId: 'p-failed', outcome: 'stopped' }),
  ],
  'many reports of programs': [...board(), ...Array.from({ length: 12 }, (_, index) => push('leftoverProcesses.onReport', report(`l${index}`, [leftover('kept', 'window')])))],
  'artifacts': [
    ...board(), push('localArtifacts.onChanged', { projectId: 'alpha', taskId: 'a1', artifactId: 'x1', version: 1, opens: true }), push('localArtifacts.onPublishEnded', published), push('localArtifacts.onBuildEnded', { projectId: 'alpha', taskId: 'a1', artifactId: 'x1', sessionId: 's1' }), push('localArtifacts.onDesignGuideChanged', { summary: 'Blue buttons' }),
  ],
  'agents and accounts': [
    ...board(), push('agents.onListChanged'), push('accounts.onChanged'), push('accounts.onLoginEnded', { loginId: 'g1', account: null, duplicateOf: null, cancelled: true }), push('accounts.onFollowing', { agent: 'claude', accountName: 'work' }),
  ],
  'an account switches': [
    ...board(), push('accounts.onSwitched', { projectId: 'alpha', taskId: 'a1', agent: 'claude', accountName: 'work', reason: 'limit' }), card, push('accounts.onSwitched', { projectId: 'beta', taskId: 'b1', agent: 'claude', accountName: null, reason: 'no-subscription' }),
  ],
  'every account is full': [
    ...board(), push('accounts.onAllFull', { reason: 'limit', agent: 'claude', resetsAt: 1791122400 }), push('accounts.onAllFull', { reason: 'limit', agent: 'claude', resetsAt: null }), push('accounts.onAllFull', { reason: 'no-subscription', agent: 'claude', resetsAt: null, projectId: 'alpha', taskId: 'a1' }), card,
  ],
};

const scenes = (cases: Record<string, Step[]>) => ({
  call: playApp,
  now: '2026-10-04T12:00:00.000Z',
  inputs: Object.entries(cases).map(([about, steps]) => [steps, about] as [Step[], string]),
});

export default {
  'app-launch': scenes(launches),
  'app-sessions': scenes(sessions),
  'app-stalls': scenes(stalls),
  'app-tasks': scenes(tasks),
  'app-by-agents': scenes(byAgents),
  'app-automations': scenes(automations),
  'app-workflows': scenes(workflows),
  'app-notices': scenes(others),
};

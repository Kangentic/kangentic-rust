// The system's notices, and the count on the app's icon.
import { EventEmitter } from 'node:events';
import { AppBadge } from '../../../../../../src/main/notifications/app-badge';
import { createAppBadgeDisplay } from '../../../../../../src/main/notifications/app-badge-display';
import * as overlays from '../../../../../../src/main/notifications/badge-overlay-image';
import { DesignAgentHold } from '../../../../../../src/main/notifications/design-agent-hold';
import { DesktopNotifier, waitTitle, workflowLabel, type WorkflowTaskNotice } from '../../../../../../src/main/notifications/desktop-notifier';
import { DEFAULT_CONFIG, type ActivityReason, type ActivityState, type Session } from '../../../../../../src/shared/types';
import { Fake, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { provideElectron } from './electron';

const live = (id: string, changes: Partial<Session> = {}): Session => ({
  id, taskId: 't', projectId: 'p', pid: null, status: 'running', shell: 'bash', cwd: '/p', startedAt: 't', exitCode: null, resuming: false, agentSessionId: null, ...changes,
});

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  const events = new EventEmitter();
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const sessionManager = Object.assign(events, {
    listSessions: sessions,
    getSession: (id: string) => sessions().find((session) => session.id === id),
    getActivityCache: () => fake.quiet('activity') ?? {},
    getActivityReason: (id: string) => fake.quiet('reason', id),
  }) as never;
  const config = () => (fake.quiet('config') ?? DEFAULT_CONFIG.notifications) as never;
  const isSessionInOwnCall = (id: string) => (fake.quiet('own-call', id) ?? false) as boolean;
  const isWorkflowStepTask = (projectId: string, taskId: string) => (fake.ask('is-step', projectId, taskId) ?? false) as boolean;
  const badge = new AppBadge({ sessionManager, getNotificationConfig: config, isSessionInOwnCall, isWorkflowStepTask, show: (count) => { log(['badge', count]); } });
  const hold = new DesignAgentHold(sessionManager);
  const notifier = new DesktopNotifier({
    sessionManager, getNotificationConfig: config, isSessionInOwnCall, isWorkflowStepTask, designAgentHold: hold,
    getActiveProjectId: () => (fake.quiet('active-project') ?? undefined) as string | undefined,
    isWindowFocused: () => (fake.quiet('focused') ?? false) as boolean,
    flashFrame: () => { log(['flash']); },
    resolveTaskTitle: (_projectId, taskId) => (fake.quiet('task-title', taskId) ?? undefined) as string | undefined,
    resolveProjectName: (projectId) => (fake.quiet('project-name', projectId) ?? undefined) as string | undefined,
    resolveWorkflowTitle: (_projectId, taskId) => (fake.quiet('workflow-title', taskId) ?? undefined) as string | undefined,
    showNotification: (input) => { fake.ask('notice', input); },
  });
  return {
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    // Several at once come before anything else has its turn.
    emit: (...all: Array<[string, ...unknown[]]>) => { for (const [event, ...values] of all) events.emit(event, ...values); },
    listeners: () => events.eventNames().reduce((count, event) => count + events.listenerCount(event), 0),
    badge: () => badge.start(),
    'badge-refresh': () => { badge.refresh(); },
    'badge-over': () => badge.dispose(),
    // An event, and the end before the count has had its turn.
    'badge-over-after': (event: string) => { events.emit(event, 'a', 'idle'); badge.dispose(); },
    hold: (id: string, name: string, replaces?: boolean) => hold.hold(id, () => { fake.ask('sent', name); }, replaces),
    'hold-over': () => hold.dispose(),
    'hold-over-after': (event: string) => { events.emit(event, 'a', 'idle'); hold.dispose(); },
    start: () => notifier.start(),
    over: () => notifier.dispose(),
    workflow: (notice: WorkflowTaskNotice) => { notifier.notifyWorkflowTask(notice); },
  };
}

const notifications = DEFAULT_CONFIG.notifications;
const desktop = (changes: object) => ({ ...notifications, desktop: { ...notifications.desktop, ...changes } });
const designer = (id: string, changes: Partial<Session> = {}) => live(id, { taskId: `design-${id}`, designAgentFor: 't', transient: true, ...changes });
const idle: [string, ...unknown[]] = ['activity', 'a', 'idle', { kind: 'idle', since: 1 }];
const names = { 'task-title': 'Build the thing', 'project-name': 'My Project' };

const BADGES: Array<[World, Call[]]> = [
  // Who counts.
  [{ answers: {
    sessions: [
      live('a'), live('b', { taskId: 'u', projectId: 'q' }), live('c', { status: 'suspended' }), live('d', { workflowId: 'w' }), live('e', { transient: true }), designer('f', { designAgentFor: 'v' }),
      live('g'), live('h', { status: 'queued' }), live('i', { workflowId: '' }),
    ],
    activity: { a: 'idle', b: 'permission', c: 'idle', d: 'idle', e: 'idle', f: 'permission', g: 'thinking', h: 'idle', i: 'idle' },
  } }, [['listeners'], ['badge'], ['badge'], ['listeners'], ['badge-refresh'], ['now', 'activity', {}], ['emit', ['activity', 'a', 'thinking']], ['badge-over'], ['listeners'], ['badge-refresh'], ['badge']]],
  // A step of a workflow, and one the board stopped.
  [{ answers: { sessions: [live('a'), live('b', { taskId: 'u' }), live('c', { transient: true })], activity: { a: 'idle', b: 'permission', c: 'idle' }, 'is-step': true } }, [
    ['badge'], ['now', 'reason', { kind: 'idle', since: 1, stopped: true }], ['emit', ['activity-reason', 'a', 'thinking', {}]], ['emit', ['activity-reason', 'a', 'idle', {}]],
    ['now', 'reason', { kind: 'idle', since: 1, stopped: false }], ['emit', ['activity-reason', 'a', 'permission', {}]], ['now', 'reason', { kind: 'turn-active' }], ['badge-refresh'],
  ]],
  // The Design agent works, stops, and the turn of the agent's own call.
  [{ answers: { sessions: [live('a'), designer('d')], activity: { a: 'idle', d: 'thinking' } } }, [
    ['badge'], ['now', 'activity', { a: 'permission', d: 'thinking' }], ['emit', ['activity', 'a', 'permission']], ['now', 'activity', { a: 'idle', d: 'idle' }], ['emit', ['activity', 'd', 'idle']],
    ['now', 'own-call', true], ['emit', ['activity', 'a', 'idle']],
  ]],
  // What makes it count again, once for all that comes at once.
  ...['activity', 'exit', 'session-changed', 'session-removed', 'pty-host-lost', 'usage'].map((event): [World, Call[]] => [
    { answers: { sessions: [live('a')], activity: { a: 'idle' } } }, [['badge'], ['now', 'activity', {}], ['emit', [event, 'a', 'idle'], [event, 'a', 'idle']], ['now', 'activity', { a: 'idle' }], ['badge-over-after', event]],
  ]),
  // The settings.
  [{ answers: { sessions: [live('a')], activity: { a: 'idle' } } }, [
    ['badge'], ['now', 'config', { ...notifications, muted: true }], ['badge-refresh'], ['now', 'config', { ...notifications, appBadge: false }], ['badge-refresh'], ['now', 'config', notifications], ['badge-refresh'],
  ]],
  [{}, [['badge-over'], ['badge'], ['badge-refresh'], ['listeners']]],
];

const HOLDS: Array<[World, Call[]]> = [
  [{ answers: { sessions: [live('a'), designer('d')], activity: { a: 'idle', d: 'thinking' } } }, [
    ['hold', 'a', 'one'], ['listeners'], ['hold', 'a', 'two'], ['hold', 'gone', 'three'], ['emit', ['activity', 'a', 'idle']], ['now', 'activity', { a: 'idle', d: 'idle' }],
    ['emit', ['activity', 'd', 'idle'], ['exit', 'd', 0]], ['listeners'], ['emit', ['activity', 'd', 'idle']], ['hold', 'a', 'four'],
  ]],
  // Two tasks, and the agent of one stops.
  [{ answers: { sessions: [live('a'), live('b', { taskId: 'u' }), designer('d'), designer('e', { designAgentFor: 'u' })], activity: { a: 'idle', b: 'idle', d: 'thinking', e: 'thinking' } } }, [
    ['hold', 'a', 'one'], ['hold', 'b', 'two'], ['now', 'activity', { a: 'idle', b: 'idle', e: 'thinking' }], ['emit', ['exit', 'd', 0]], ['listeners'], ['now', 'activity', { a: 'idle', b: 'idle' }], ['emit', ['exit', 'e', 0]], ['listeners'],
  ]],
  // The later one takes its place, and one that fails keeps no other back.
  [{ answers: { sessions: [live('a'), live('b'), live('c', { transient: true }), designer('d')], activity: { a: 'idle', b: 'idle', d: 'thinking' }, sent: { $by: { two: { $throws: 'No notice' } } } } }, [
    ['hold', 'a', 'one'], ['hold', 'a', 'two', true], ['hold', 'b', 'three'], ['hold', 'c', 'four'], ['now', 'activity', { a: 'idle', b: 'idle' }], ['emit', ['exit', 'd', 0]], ['listeners'],
  ]],
  // The agent went back to work, was paused, or is gone.
  [{ answers: { sessions: [live('a'), live('b'), live('c'), designer('d')], activity: { a: 'idle', b: 'idle', c: 'idle', d: 'thinking' } } }, [
    ['hold', 'a', 'one'], ['hold', 'b', 'two'], ['hold', 'c', 'three'], ['now', 'sessions', [live('a'), live('b', { status: 'suspended' }), designer('d')]], ['now', 'activity', { a: 'thinking', b: 'idle', d: 'thinking' }],
    ['emit', ['activity', 'a', 'thinking']], ['listeners'],
  ]],
  [{ answers: { sessions: [live('a'), designer('d')], activity: { a: 'idle', d: 'thinking' } } }, [
    ['hold', 'a', 'one'], ['now', 'activity', { a: 'idle' }], ['hold-over-after', 'activity'], ['listeners'], ['emit', ['activity', 'd', 'idle']], ['hold', 'a', 'two'], ['hold-over'],
  ]],
  // A Design agent of a pause, of another task, or with no task.
  [{ answers: { sessions: [live('a'), designer('d', { status: 'suspended' }), designer('e', { designAgentFor: 'u' }), designer('f', { designAgentFor: '' })], activity: { a: 'idle', d: 'thinking', e: 'thinking', f: 'thinking' } } }, [['hold', 'a', 'one']]],
];

const NOTICES: Array<[World, Call[]]> = [
  // An idle agent, its cooldown, and another agent.
  [{ answers: { sessions: [live('a'), live('b')], ...names } }, [
    ['emit', idle], ['start'], ['start'], ['listeners'], ['emit', idle], ['emit', idle], ['emit', ['activity', 'b', 'idle', { kind: 'idle', since: 1 }]], ['tick', notifications.cooldownSeconds * 1000 - 1], ['emit', idle],
    ['tick', 1], ['emit', idle], ['emit', ['activity', 'gone', 'idle', { kind: 'idle', since: 1 }]], ['emit', ['activity', 'a', 'thinking', { kind: 'turn-active' }]],
    ['emit', ['exit', 'a', 1]], ['emit', ['exit', 'a', 1]], ['over'], ['over'], ['listeners'], ['emit', idle], ['workflow', { projectId: 'p', taskId: 't', kind: 'stalled', reason: 'x' }], ['start'], ['listeners'],
  ]],
  // The words for each wait.
  ...([{ kind: 'permission', since: 1, waitKind: 'question' }, { kind: 'permission', since: 1, waitKind: 'approval' }, { kind: 'permission', since: 1 }, { kind: 'permission', since: 1, waitKind: 'other' }] as object[]).map((reason): [World, Call[]] => [
    { answers: { sessions: [live('a')], 'own-call': true, 'is-step': true, ...names } }, [['start'], ['emit', ['activity', 'a', 'permission', reason]], ['emit', idle]],
  ]),
  // Nothing is known of the task, or of its project. The workflow is named.
  [{ answers: { sessions: [live('a')] } }, [['start'], ['emit', idle], ['now', 'workflow-title', 'Rust port'], ['tick', 60_000], ['emit', idle], ['now', 'workflow-title', ''], ['tick', 60_000], ['emit', idle], ['emit', ['exit', 'a', 1]]]],
  [{ answers: { sessions: [live('012345😀9')] } }, [['start'], ['emit', ['exit', '012345😀9', 1]]]],
  // A Command Terminal, a workflow's agent, a Design agent.
  [{ answers: { sessions: [live('a', { transient: true }), live('w', { workflowId: 'w' }), designer('d')], 'is-step': true, ...names } }, [
    ['start'], ['emit', idle], ['emit', ['activity', 'w', 'idle', { kind: 'idle', since: 1 }], ['activity', 'd', 'permission', { kind: 'permission', since: 1 }]], ['emit', ['exit', 'a', 1]],
  ]],
  [{ answers: { sessions: [live('a', { transient: true })] } }, [['start'], ['emit', idle]]],
  // The window has the focus, on this project or another.
  [{ answers: { sessions: [live('a')], focused: true, 'active-project': 'p', ...names } }, [
    ['start'], ['emit', idle], ['emit', ['exit', 'a', 1]], ['workflow', { projectId: 'p', taskId: 't', sessionId: 'a', kind: 'waiting', reason: 'Which one?' }], ['workflow', { projectId: 'p', taskId: 't', kind: 'stalled', reason: 'It repeats' }],
    ['now', 'active-project', 'q'], ['emit', idle], ['now', 'active-project', null], ['tick', 60_000], ['emit', idle], ['now', 'focused', false], ['now', 'active-project', 'p'], ['tick', 60_000], ['emit', idle],
  ]],
  // The turn of the agent's own call, and a step of a workflow, use up no cooldown.
  [{ answers: { sessions: [live('a')], 'own-call': true, ...names } }, [['start'], ['emit', idle], ['now', 'own-call', false], ['now', 'is-step', true], ['emit', idle], ['now', 'is-step', false], ['emit', idle], ['now', 'is-step', true], ['emit', idle]]],
  // The switches.
  [{ answers: { sessions: [live('a')], config: desktop({ onAgentIdle: false, onAgentCrash: false, onWorkflowStalled: false }), ...names } }, [
    ['start'], ['emit', idle], ['emit', ['exit', 'a', 1]], ['workflow', { projectId: 'p', taskId: 't', kind: 'stalled', reason: 'x' }], ['workflow', { projectId: 'p', taskId: 't', kind: 'waiting', reason: 'x' }],
  ]],
  // Ends that were asked for, that went well, and that lost every terminal.
  [{ answers: { sessions: [live('a'), live('b', { projectId: 'q' }), live('c')], config: { ...notifications, cooldownSeconds: 0 }, ...names } }, [
    ['start'], ['emit', ['exit', 'a', 1, true]], ['emit', ['exit', 'a', 0]], ['emit', ['exit', 'a', 1, false]], ['emit', ['exit', 'a', -2], ['exit', 'b', -2]], ['tick', 4999], ['emit', ['exit', 'c', -2]], ['emit', ['exit', 'c', 3]],
    ['tick', 1], ['emit', ['exit', 'c', -2]], ['emit', ['exit', 'gone', 1]],
  ]],
  [{ answers: { sessions: [live('a'), live('b', { projectId: 'q' })], focused: true, 'active-project': 'p', ...names } }, [['start'], ['emit', ['exit', 'a', -2], ['exit', 'b', -2]], ['tick', 5000], ['emit', ['exit', 'b', -2]]]],
  // The Design agent holds an idle notice back, and a wait takes its place.
  [{ answers: { sessions: [live('a'), designer('d')], activity: { a: 'idle', d: 'thinking' }, 'workflow-title': 'Rust workflow', ...names } }, [
    ['start'], ['emit', idle], ['workflow', { projectId: 'p', taskId: 't', sessionId: 'a', kind: 'waiting', reason: 'Which one?' }], ['emit', ['activity', 'a', 'permission', { kind: 'permission', since: 1 }]],
    ['tick', 60_000], ['now', 'activity', { a: 'idle', d: 'idle' }], ['emit', ['exit', 'd', 0]], ['listeners'],
  ]],
  [{ answers: { sessions: [live('a'), designer('d')], activity: { a: 'idle', d: 'thinking' }, ...names } }, [
    ['start'], ['emit', idle], ['now', 'focused', true], ['now', 'active-project', 'p'], ['now', 'activity', { a: 'idle' }], ['emit', ['exit', 'd', 0]], ['listeners'], ['over'], ['listeners'],
  ]],
  // Waits on the user with a session, without one, and with an empty one.
  [{ answers: { ...names, 'workflow-title': '  Release WORKFLOW ' } }, [
    ['workflow', { projectId: 'p', taskId: 't', sessionId: 'a', kind: 'waiting', reason: 'Which one?' }], ['workflow', { projectId: 'p', taskId: 't', sessionId: 'a', kind: 'waiting', reason: 'Which one?' }],
    ['workflow', { projectId: 'p', taskId: 't', kind: 'waiting', reason: 'Again' }], ['workflow', { projectId: 'p', taskId: 'u', sessionId: '', kind: 'waiting', reason: 'Empty' }], ['workflow', { projectId: 'p', taskId: 't', kind: 'stalled', reason: 'One' }],
    ['workflow', { projectId: 'p', taskId: 't', kind: 'stalled', reason: 'Two' }],
  ]],
  [{ answers: {} }, [['workflow', { projectId: 'p', taskId: 't', kind: 'waiting', reason: '' }]]],
  // The projects cannot be read, and the system shows nothing.
  [{ answers: { sessions: [live('a')], 'project-name': { $throws: 'The projects cannot be read' } } }, [['start'], ['emit', idle], ['emit', ['exit', 'a', 1]], ['workflow', { projectId: 'p', taskId: 't', kind: 'stalled', reason: 'x' }], ['now', 'project-name', 'P'], ['emit', idle]]],
  [{ answers: { sessions: [live('a')], notice: { $throws: 'No notices here' } } }, [['start'], ['emit', idle], ['now', 'notice', null], ['emit', idle], ['tick', 60_000], ['emit', idle]]],
];

/** Windows that come one after the other. */
function overlayApp(world: World, log: Log) {
  const fake = new Fake(world, log);
  let number = 1;
  let isDestroyed = false;
  let listeners: Record<string, Array<() => void>> = {};
  const makeWindow = (id: number) => ({
    isDestroyed: () => isDestroyed,
    setOverlayIcon: (image: { parts: unknown[] } | null, description: string) => { log(['overlay', id, image?.parts ?? null, description]); },
    on: (event: string, listener: () => void) => { log(['listens', id, event]); listeners[event] = [...(listeners[event] ?? []), listener]; },
    webContents: { executeJavaScript: (script: string) => fake.later('draw', /fillText\("(.*?)"/.exec(script)?.[1]) },
  });
  let window = makeWindow(1);
  (overlays as unknown as { overlayImages: Map<string, unknown> }).overlayImages.clear();
  provideElectron({
    app: { setBadgeCount: (count: number) => { log(['count', count]); return false; } },
    nativeImage: { createEmpty: () => { const parts: unknown[] = []; return { parts, addRepresentation: ({ dataURL }: { dataURL: string }) => { parts.push(dataURL); } }; } },
  });
  const display = createAppBadgeDisplay(() => window as never);
  return {
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    show: (count: number) => { display.show(count); },
    destroy: () => { isDestroyed = true; },
    rebuild: () => { number += 1; isDestroyed = false; listeners = {}; window = makeWindow(number); },
    back: (event: string) => { for (const listener of listeners[event] ?? []) listener(); },
  };
}

const drawn = (label: string, milliseconds?: number) => (milliseconds ? { $after: milliseconds, $value: [`${label}@1`, `${label}@2`] } : [`${label}@1`, `${label}@2`]);
const OVERLAYS: Array<[World, Call[]]> = [
  [{ answers: { draw: { $by: { 1: drawn('1'), 3: drawn('3'), '9+': drawn('9+') } } } }, [
    ['show', 0], ['back', 'show'], ['show', 3], ['back', 'show'], ['back', 'focus'], ['show', 1], ['show', 12], ['show', 3], ['show', 0], ['back', 'focus'], ['destroy'], ['back', 'show'], ['show', 3], ['rebuild'], ['show', 3], ['back', 'show'],
  ]],
  // A slow drawing after a newer count, and two of one label at once.
  [{ answers: { draw: { $by: { 2: drawn('2', 100), 3: drawn('3', 10) } } } }, [['show', 2], ['show', 0], ['tick', 100], ['show', 3], ['show', 2], ['tick', 10], ['show', 3], ['show', 3], ['tick', 0]]],
  [{ answers: { draw: { $by: { 2: { $after: 50, $value: { $throws: 'no' } }, 4: { $throws: 'The page is gone' }, 5: drawn('5') } } } }, [['show', 4], ['show', 5], ['show', 4], ['now', 'draw', drawn('4')], ['show', 4]]],
  [{ answers: { draw: { $by: { 2: { $after: 50, $value: { $throws: 'no' } }, 3: drawn('3') } } } }, [['show', 2], ['show', 3], ['tick', 50], ['back', 'show']]],
  [{ answers: { draw: drawn('7', 10) } }, [['show', 7], ['destroy'], ['tick', 10], ['rebuild'], ['show', 7]]],
];

const drawScript = (label: string) => overlays.overlayDrawScript(label);
const titleOf = (state: ActivityState, reason?: ActivityReason) => waitTitle(state, reason);

export default {
  'app-badges': scenarios(app, BADGES),
  'design-agent-holds': scenarios(app, HOLDS),
  'desktop-notices': scenarios(app, NOTICES),
  'taskbar-overlays': { ...scenarios(overlayApp, OVERLAYS), platform: 'win32' as const },
  'icon-counts': { ...scenarios(overlayApp, [[{}, [['show', 3], ['show', 0]]]] as Array<[World, Call[]]>), platform: 'darwin' as const },
  'overlay-labels': { call: overlays.overlayLabel, inputs: [[0], [1], [9], [10], [250]] },
  'overlay-scripts': { call: drawScript, inputs: [['1'], ['9'], ['9+']] },
  'wait-titles': {
    call: titleOf,
    inputs: [['idle', { kind: 'idle', since: 1 }], ['idle'], ['permission'], ['permission', { kind: 'idle', since: 1 }], ['permission', { kind: 'permission', since: 1, waitKind: 'question' }]] as Array<Parameters<typeof titleOf>>,
  },
  'workflow-labels': {
    call: workflowLabel,
    inputs: [['Rust port'], ['Rust workflow'], ['workflow'], ['  Rust WorkFlow\u00a0'], ['Preworkflow'], ['Pre-workflow'], ['über_workflow'], ['éworkflow'], ['Rust workflows'], [''], ['wor\u212aflow'], ['port\nworkflow'], ['workflow\u0085']],
  },
};

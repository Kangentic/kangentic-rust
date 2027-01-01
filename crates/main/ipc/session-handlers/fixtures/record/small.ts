// The messages that ask one part of the app and answer: a shell beside a task, the Usage page, the Workflows page and
// dictation.
import { EventEmitter } from 'node:events';
import { ipcHandlerReporter } from '../../../../../../src/main/analytics/ipc-handler-report';
import { registerShellPaneHandlers } from '../../../../../../src/main/ipc/handlers/shell-pane';
import { registerTranscriptionHandlers } from '../../../../../../src/main/ipc/handlers/transcription';
import { registerUsageStatsHandlers } from '../../../../../../src/main/ipc/handlers/usage-stats';
import { registerWorkflowHandlers } from '../../../../../../src/main/ipc/handlers/workflows';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { startShellPane } from '../../../../../../src/main/shell-pane/shell-pane-service';
import { usageStatsService } from '../../../../../../src/main/usage-stats/usage-stats-service';
import {
  openWorkflowAgent, pauseWorkflowAgent, registerWorkflowAgentLifecycle, requireWorkflowAgentIdle, resumeWorkflowAgent,
} from '../../../../../../src/main/workflows/workflow-agent';
import { deleteNeverStartedTasks, deleteWorkflow, pauseWorkflow, renameWorkflow, resumeWorkflow, startWorkflow } from '../../../../../../src/main/workflows/workflow-service';
import {
  addCardBlocker, addViewTask, createWorkflowForView, listAllWorkflowSummaries, listJoinCandidates, listWorkflowSummaries, listWorkflowSupersessions, readWorkflowDetail,
  removeViewTask, setViewLink, setViewPlanApproval, setViewPositions, setViewRoute, setViewWait, updatePlannedTask,
} from '../../../../../../src/main/workflows/workflow-view-service';
import type { Session, SessionUsage } from '../../../../../../src/shared/types';
import { contextOf, Fake, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { Messages, provideElectron, type Page } from '../../../task-handlers/fixtures/record/messages';

export const live = (id: string, changes: Partial<Session> = {}): Session => ({
  id, taskId: 't', projectId: 'p', pid: null, status: 'running', shell: 'bash', cwd: '/p', startedAt: 't', exitCode: null, resuming: false, agentSessionId: null, ...changes,
});

/** What each workflow function is called in the recording, and whether it answers later. Its first value is the context, but for one. */
const WORKFLOWS = {
  requireWorkflowAgentIdle: 'idle', listWorkflowSummaries: 'list', listAllWorkflowSummaries: 'list-all', readWorkflowDetail: 'detail', createWorkflowForView: 'create', renameWorkflow: 'rename',
  setViewPlanApproval: 'plan-approval', deleteWorkflow: 'delete', addViewTask: 'add', updatePlannedTask: 'update', removeViewTask: 'remove', listJoinCandidates: 'candidates', addCardBlocker: 'card-blocker',
  setViewLink: 'link', setViewRoute: 'route', setViewWait: 'wait', setViewPositions: 'positions',
};
const LATER = {
  deleteNeverStartedTasks: 'delete-never-started', startWorkflow: 'start', pauseWorkflow: 'pause', resumeWorkflow: 'resume', openWorkflowAgent: 'open-agent', resumeWorkflowAgent: 'resume-agent', pauseWorkflowAgent: 'pause-agent',
};
const named = (names: Record<string, string>, stub: (name: string, ...values: unknown[]) => unknown) => Object.fromEntries(
  Object.entries(names).map(([original, name]) => [original, (_context: unknown, ...values: unknown[]) => stub(name, ...values)]),
);

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  const service = Object.assign(new EventEmitter(), {
    start: (options: object) => fake.later('start', options),
    finalize: (id: string, expectedFrames?: number) => fake.later('finalize', id, expectedFrames ?? null),
    cancel: (id: string) => { fake.ask('cancel', id); },
    isActive: (id: string) => fake.quiet('active', id) ?? true,
    getInfo: (config: object) => fake.later('info', config),
    downloadModel: (config: object) => fake.later('download', config),
    prewarm: (config: object | null) => fake.later('prewarm', config),
    ingest: (id: string, pcm: Int16Array) => { fake.ask('ingest', id, [...pcm]); },
  });
  const context = contextOf(fake, {
    getUsageCache: () => fake.ask('usage'),
    getUsageCacheForProject: (projectId: string) => fake.ask('usage', projectId),
    getToolCallCount: (id: string) => fake.quiet('tool-calls', id) ?? 0,
    getSessionAgentName: (id: string) => fake.quiet('agent-name', id) ?? undefined,
    write: (id: string, data: string, origin: string) => { fake.ask('write', id, data, origin); },
    getPromptEndKeys: (id: string) => fake.quiet('end-keys', id) ?? '',
  }, {
    transcriptionService: service,
    terminalSubmit: { submitContent: (id: string, text: string, options: object) => fake.later('submit', id, text, options) },
  });
  Object.assign(ipcHandlerReporter, { report: reportsTo(log, 'ipc_handler') });
  Object.assign(usageStatsService, { getDashboardStats: (...values: unknown[]) => fake.later('dashboard', ...values) });
  const stubs = {
    ...named(WORKFLOWS, (name, ...values) => fake.ask(name, ...values)),
    ...named(LATER, (name, ...values) => fake.later(name, ...values)),
    listWorkflowSupersessions: (projectId: string) => fake.ask('supersessions', projectId),
    registerWorkflowAgentLifecycle: () => {},
    startShellPane: (_context: unknown, projectId: string, owner: object) => fake.later('start-shell', projectId, owner),
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
  };
  const restore = replace(stubs, () => ({
    requireWorkflowAgentIdle, listWorkflowSummaries, listAllWorkflowSummaries, readWorkflowDetail, createWorkflowForView, renameWorkflow, setViewPlanApproval, deleteWorkflow, addViewTask, updatePlannedTask,
    removeViewTask, listJoinCandidates, addCardBlocker, setViewLink, setViewRoute, setViewWait, setViewPositions, deleteNeverStartedTasks, startWorkflow, pauseWorkflow, resumeWorkflow, openWorkflowAgent,
    resumeWorkflowAgent, pauseWorkflowAgent, listWorkflowSupersessions, registerWorkflowAgentLifecycle, startShellPane, broadcast,
  }));
  const messages = new Messages(() => {
    registerShellPaneHandlers(context);
    registerTranscriptionHandlers(context);
    registerUsageStatsHandlers(context);
    registerWorkflowHandlers(context);
  });
  const microphone = {
    getMediaAccessStatus: () => fake.ask('microphone'),
    askForMediaAccess: (kind: string) => fake.later('ask-for', kind),
  };
  provideElectron({ systemPreferences: microphone });
  for (const id of [1, 2]) Object.assign(messages.page(id), { send: (channel: string, ...values: unknown[]) => { log(['to-page', id, channel, ...values]); } });
  const { platform } = process;
  Object.defineProperty(process, 'platform', { value: fake.quiet('platform') ?? 'win32' });
  const { warn, error } = console;
  console.warn = (line: string) => { log(['warn', line]); };
  console.error = () => {};
  return {
    end: () => {
      Object.defineProperty(process, 'platform', { value: platform });
      Object.assign(console, { warn, error });
      restore();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    // A page's message. The first page is the main window.
    send: (channel: string, ...values: unknown[]) => messages.send({ id: 1 }, channel, ...values),
    from: (page: Page, channel: string, ...values: unknown[]) => messages.send(page, channel, ...values),
    leave: (page: number, event: string) => messages.leave(page, event),
    // The sound, by its bytes.
    sound: (id: string, bytes: number[]) => messages.send({ id: 1 }, 'transcribe:audioChunk', { dictationSessionId: id, seq: 1, pcm: new Uint8Array(bytes).buffer }),
    heard: (event: string, ...values: unknown[]) => { service.emit(event, ...values); },
  };
}

const SHELLS: Array<[World, Call[]]> = [
  [{ answers: { 'start-shell': live('s') } }, [
    ...[{ kind: 'task', taskId: 't' }, { kind: 'task', taskId: '' }, { kind: 'task', taskId: 1 }, { kind: 'task', slot: 'a' }, { kind: 'command-terminal', slot: 'a' }, { kind: 'command-terminal', slot: '' },
      { kind: 'command-terminal', taskId: 't' }, { kind: 'other', taskId: 't', slot: 'a' }, {}, null, 'task', []].map((owner): Call => ['send', 'session:shellStart', 'p', owner]),
    ['send', 'session:shellStart', '', { kind: 'task', taskId: 't' }], ['send', 'session:shellStart', 7, null],
  ]],
  [{ answers: { 'start-shell': { $throws: 'No such task' } } }, [['send', 'session:shellStart', 'p', { kind: 'task', taskId: 't' }]]],
];

const used = (changes: object = {}): SessionUsage => ({
  contextWindow: { usedPercentage: 1, usedTokens: 2, cacheTokens: 3, totalInputTokens: 11, totalOutputTokens: 12, contextWindowSize: 100 },
  cost: { totalCostUsd: 1.5, totalDurationMs: 9 }, model: { id: 'm', displayName: 'Model', ...changes },
} as SessionUsage);
const RUNNING = [
  live('plain'), live('queued', { status: 'queued', projectId: 'q' }), live('paused', { status: 'suspended' }), live('over', { status: 'exited' }), live('quiet'),
  live('terminal', { taskId: '', transient: true }), live('pane', { taskId: '', transient: true, shellFor: { kind: 'task', taskId: 't' } as never }), live('designer', { taskId: '', transient: true, designAgentFor: 't' }),
  live('planner', { taskId: '', transient: true, workflowId: 'w' }),
];
const DRILL = { dayStartMs: 5 };
const WINDOW = { sinceMs: 1, untilMs: 2 };
const USAGE: Array<[World, Call[]]> = [
  [{ answers: {
    sessions: RUNNING, usage: { plain: used({ effort: 'high' }), queued: used() }, 'tool-calls': { $by: { plain: 4, planner: 2 } }, 'agent-name': { $by: { plain: 'claude' } }, dashboard: { $throws: 'No figures' },
  } }, [
    ['send', 'usage:getDashboardStats', { kind: 'all' }, 'week'], ['send', 'usage:getDashboardStats', { kind: 'project', projectId: 'p' }, 'today', null, null],
    ['send', 'usage:getDashboardStats', { kind: 'project', projectId: 'q' }, 'all'],
    ['send', 'usage:getDashboardStats', { kind: 'all' }, 'week', null, WINDOW], ['send', 'usage:getDashboardStats', { kind: 'all' }, 'week', DRILL],
  ]],
];

const AT = ['p', 'w'];
const flow = {
  id: 'w', title: 'W', brief: null, source_task_id: null, state: 'draft', draft: null, color_slot: 1, revision: 1, created_at: 't', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null,
  agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
};
const released = (id: string, neverStarted: boolean) => ({ projectId: 'p', taskId: id, displayId: 3, board: null, neverStarted });
const failure = { projectId: 'q', taskId: 'b', displayId: 4 };
const CHANGES: Call[] = [
  ['send', 'workflow:start', ...AT, ['a']], ['send', 'workflow:addTask', ...AT, { title: 'One' }], ['send', 'workflow:updateTask', ...AT, 'k', { title: 'Two', labels: ['x'] }], ['send', 'workflow:removeTask', ...AT, 'k'],
  ['send', 'workflow:setLink', ...AT, 'k', 'l', true], ['send', 'workflow:setLink', ...AT, 'k', 'l', false], ['send', 'workflow:addCardBlocker', ...AT, 'k', 'q', 'c'],
  ['send', 'workflow:setRoute', ...AT, 'k', ['one', 'two']], ['send', 'workflow:setRoute', ...AT, 'k', null], ['send', 'workflow:setWait', ...AT, 'k', ['one']], ['send', 'workflow:setWait', ...AT, 'k', null],
];
const OTHERS: Call[] = [
  ['send', 'workflow:list', 'p'], ['send', 'workflow:listAll'], ['send', 'workflow:listSupersessions', 'p'], ['send', 'workflow:get', ...AT], ['send', 'workflow:create', 'p', 't'], ['send', 'workflow:create', 'p', null],
  ['send', 'workflow:rename', ...AT, 'New'], ['send', 'workflow:listJoinCandidates', ...AT, 'q'],
  ...['automatic', 'manual', null, 'other', 1, true].map((value): Call => ['send', 'workflow:setTaskPlanApproval', ...AT, 'k', value]),
  ...[null, [], [{ key: 'k', x: 1, y: 2.5 }], 'no', {}].map((value): Call => ['send', 'workflow:setPositions', ...AT, value]),
  ['send', 'workflow:pause', ...AT], ['send', 'workflow:resume', ...AT],
  ['send', 'workflow:agentOpen', ...AT, 80, 24], ['send', 'workflow:agentOpen', ...AT], ['send', 'workflow:agentOpen', ...AT, 0, -1], ['send', 'workflow:agentResume', ...AT, 80.5, '24'], ['send', 'workflow:agentResume', ...AT, 100, 30],
  ['send', 'workflow:agentPause', ...AT],
];
const DELETES: Call[] = [undefined, {}, { deleteNeverStarted: false }, { deleteNeverStarted: true }].map((options): Call => ['send', 'workflow:delete', ...AT, ...(options ? [options] : [])]);
const status = { session: null, unavailable: null, setupNeeded: false, startsOnRequest: false };
const FLOWS: Array<[World, Call[]]> = [
  [{ answers: {
    list: [], 'list-all': [], supersessions: [{ sourceTaskId: 't', workflowId: 'w', title: 'W', colorSlot: 1 }], detail: { $throws: 'No such workflow' }, create: flow, rename: flow, candidates: [], add: 'key', start: { countedFinished: [{ projectId: 'p', taskId: 'a', displayId: 3 }], more: 1 },
    pause: { paused: 1, notLive: 2, failed: [failure], more: 1 }, resume: { resumed: 1, started: 2, alreadyRunning: 3, failed: [], more: 1 }, 'open-agent': status, 'resume-agent': status,
    delete: { released: [released('a', true), released('b', false)] }, 'delete-never-started': { deleted: [released('a', true)], kept: [], failed: [{ ...released('b', true), reason: 'It runs' }] },
  } }, [...CHANGES, ...OTHERS, ...DELETES]],
  // Its agent works on the plan.
  [{ answers: { idle: { $throws: 'The agent works' }, 'list-all': [], delete: { released: [] } } }, [...CHANGES, ['send', 'workflow:listAll'], ['send', 'workflow:setPositions', ...AT, null], ['send', 'workflow:agentPause', ...AT], DELETES[0]]],
  [{ answers: Object.fromEntries(['list', 'start', 'pause', 'resume', 'open-agent', 'resume-agent', 'pause-agent', 'delete', 'add', 'positions'].map((name) => [name, { $throws: `No ${name}` }])) }, [
    ['send', 'workflow:list', 'p'], CHANGES[0], CHANGES[1], ['send', 'workflow:pause', ...AT], ['send', 'workflow:resume', ...AT], ['send', 'workflow:agentOpen', ...AT], ['send', 'workflow:agentResume', ...AT],
    ['send', 'workflow:agentPause', ...AT], DELETES[3], ['send', 'workflow:setPositions', ...AT, []],
  ]],
];

const CONFIG = { engineMode: 'custom', modelId: 'm', liveModelId: null, language: 'en' };
const started = (id: string) => ({ dictationSessionId: id, engineId: 'hybrid', modelId: 'm', needsDownload: false, sentenceCaseFinal: true });
const MODEL = { id: 'm', displayName: 'Model', sizeMb: 40, engineKind: 'offline-whisper', languages: ['en'], accuracyRank: 2, accuracyLabel: 'Good accuracy', license: 'MIT' };
const INFO = {
  hardware: { cpuModel: 'A processor', cpuCores: 8, totalRamGb: 16, hasAvx2: true, gpu: 'none', platform: 'win32', arch: 'x64' }, tier: 'accurate-base', selectedEngineId: 'hybrid', engines: [], installedModels: ['m'],
  selectedModelId: 'm', selectedModelSizeMb: 40, availableModels: [MODEL], liveModels: [], finalModels: [MODEL], selectedLiveModelId: null, selectedFinalModelId: 'm', workerUnavailable: false,
};
const PROGRESS = { modelId: 'm', status: 'downloading', downloadedBytes: 1, totalBytes: 2 };
const trace = (value: unknown): Call => ['send', 'transcribe:holdTrace', value];
const DICTATION: Array<[World, Call[]]> = [
  [{ answers: { start: { $each: [started('a'), started('b'), { $throws: 'No engine' }] }, finalize: { $each: ['The text', { $throws: 'Too slow' }] } } }, [
    ['send', 'transcribe:start', CONFIG], ['heard', 'partial', 'a', 'The'], ['heard', 'partial', 'nobody', 'The'], ['from', { id: 2 }, 'transcribe:start', CONFIG], ['heard', 'final', 'a', 'The text'],
    ['send', 'transcribe:stop', 'a', 5], ['heard', 'final', 'a', 'The text'], ['from', { id: 2 }, 'transcribe:start', CONFIG], ['heard', 'partial', 'b', 'Two'], ['send', 'transcribe:cancel', 'b'], ['heard', 'partial', 'b', 'Two'],
    ['send', 'transcribe:start', CONFIG], ['send', 'transcribe:stop', 'c'],
  ]],
  // A session that could not be stopped is nobody's either, and one of a page that left is cancelled.
  [{ answers: { start: { $each: [started('a'), started('b')] }, finalize: { $throws: 'Too slow' } } }, [
    ['send', 'transcribe:start', CONFIG], ['send', 'transcribe:stop', 'a'], ['heard', 'partial', 'a', 'The'], ['from', { id: 2 }, 'transcribe:start', CONFIG], ['leave', 2, 'render-process-gone'], ['heard', 'partial', 'b', 'Two'],
  ]],
  [{ answers: { info: INFO } }, [['send', 'transcribe:getInfo', CONFIG]]],
  [{ answers: { download: { $each: [null, { $throws: 'No network' }] } } }, [
    ['send', 'transcribe:downloadModel', CONFIG], ['send', 'transcribe:downloadModel', CONFIG], ['send', 'transcribe:prewarm', CONFIG], ['send', 'transcribe:prewarm', null], ['heard', 'model-progress', PROGRESS],
    ['sound', 'a', [1, 0, 255, 255, 0, 128]], ['sound', 'a', []], ['sound', 'a', [1, 0, 2]],
  ]],
  ...[undefined, 'linux', 'darwin'].flatMap((platform): Array<[World, Call[]]> => (platform === 'darwin' ? [
    ...['granted', 'denied', 'restricted'].map((microphone) => ({ platform, microphone })),
    ...[true, false, { $throws: 'No dialog' }].map((asked) => ({ platform, microphone: 'not-determined', 'ask-for': asked })), { platform, microphone: 'unknown', 'ask-for': true },
  ] : [{ platform, microphone: 'denied' }]).map((answers) => [{ answers }, [['send', 'transcribe:requestMic']]])),
  // What is said about the key that is held.
  [{}, [
    ...['press', 'end', 'refused', 'other', 1, undefined].map((phase) => trace({ phase, reason: 'key-up', heldMs: 1.5, buttons: 0, targetKind: 'terminal' })),
    ...['a', 'A', '', '-a', 'a-', 'a b', 'a1', 'a\n', `a${'b'.repeat(40)}`, `a${'b'.repeat(41)}`, null, 4].map((reason) => trace({ phase: 'end', reason, targetKind: 'input' })),
    ...[0, 2.5, 2.4999, -0.5, -2.5, 1e21, 123456789.5, '5', null].map((heldMs) => trace({ phase: 'end', heldMs, buttons: heldMs, targetKind: 'window' })), trace(null), trace('press'), trace([]), trace({}),
  ]],
  ...['', '\x1b[F'].map((keys): [World, Call[]] => [{ answers: { 'end-keys': keys, submit: { $each: [null, { $throws: 'It sleeps' }, null] } } }, [
    ['send', 'transcribe:liveWrite', 's', 'text\n'], ['send', 'transcribe:liveWrite', 's', ''], ['send', 'transcribe:liveWrite', '', 'text'],
    ...['text', ' a\r\n\n\rb \n', ' \n ', '', '\u{feff}a\u{a0}', 'a\n \nb\u{85}'].map((text): Call => ['send', 'transcribe:commit', 's', text]), ['send', 'transcribe:commit', '', 'text'],
    ['send', 'transcribe:submit', 's', 'a\nb ', 3], ['send', 'transcribe:submit', 's', 'text', 0], ...[-1, 1.5, null, '2', 1].map((count): Call => ['send', 'transcribe:submit', 's', 'text', count]),
    ['send', 'transcribe:submit', 's', '\n', 3], ['send', 'transcribe:submit', '', 'text', 3], ['send', 'transcribe:submit', 's', 'text', 2 ** 31],
  ]]),
];


export default {
  'shell-panes': scenarios(app, SHELLS),
  'usage-stats': scenarios(app, USAGE),
  workflows: scenarios(app, FLOWS),
  dictation: scenarios(app, DICTATION),
};

/** What can be done with the session state, and the scenarios that do it. */
import type { Actions, Scenario, Step } from './scenario';
import { dice, type Dice } from './random';
import { grow, sessionRow, taskRow } from './rows';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { EMPTY_NOTES_DRAFT } from '../../../../../../src/renderer/components/artifacts/view/artifact-notes-model';
import * as panel from '../../../../../../src/renderer/stores/session-store/task-changes-panel-slice';
import * as transient from '../../../../../../src/renderer/stores/session-store/transient-session-slice';
import * as shell from '../../../../../../src/renderer/stores/session-store/shell-pane-slice';
import * as index from '../../../../../../src/renderer/stores/session-store/session-index';
import * as design from '../../../../../../src/renderer/stores/session-store/design-agent-session';
import * as recovery from '../../../../../../src/renderer/stores/session-store/transient-recovery';

type Store = Record<string, (...args: unknown[]) => unknown>;
const store = (): Store => useSessionStore.getState() as unknown as Store;

const PLAIN = [
  'toggleChangesOpen', 'setChangesOpen', 'toggleArtifactsOpen', 'openArtifacts', 'closeArtifacts', 'setArtifactsSelected',
  'setArtifactsLink', 'setArtifactsShowVersion', 'setArtifactsPicked', 'setArtifactsTyped', 'setArtifactsPlace',
  'setChangesSelectedFile', 'setChangesScope', 'setChangesFileTreeWidth', 'toggleChangesFileViewed', 'markChangesFileViewed',
  'setChangesViewMode', 'setDividerRatio', 'toggleBrowserOpen', 'setBrowserOpen', 'releaseBrowserHold', 'setBrowserGuest',
  'clearBrowserGuest', 'setBrowserCrashedTasks', 'loadBrowserCrashedTasks', 'setBrowserOffscreenTasks',
  'loadBrowserOffscreenTasks', 'refreshBrowserUrl', 'requestBrowserNavigate', 'clearBrowserNavigate', 'setChangesSelectedCommit',
  'setChangesHistoryHeight', 'requestCompletedView', 'clearCompletedViewRequest', 'toggleMaximized',
  'hydrateDetailViewStateForTasks', 'reloadDetailViewState',
  'setShellOpen', 'setShellViewMode', 'showShell', 'registerShellPaneMount', 'releaseShellPaneMount',
  'requestHideCommandBar', 'requestCommandTerminalResume', 'takeCommandTerminalResume', 'dropCommandTerminalResumesExcept',
  'requestCommandTerminalPromptLaunch', 'takeCommandTerminalPromptLaunch', 'requestCommandTerminalPrompt',
  'takeCommandTerminalPrompt', 'dropCommandTerminalPromptsExcept', 'requestCommandTerminalWindowAction',
  'takeCommandTerminalWindowAction', 'adoptTransientSession', 'requestCommandTerminalReveal', 'clearCommandTerminalReveal',
  'killTransientSessionBySlot', 'clearTransientSessionById', 'killTransientSessionForProject', 'refreshTransientBranchesFromHead',
  'injectTransientSettings',
];

export const sessionActions: Actions = {
  ...Object.fromEntries(PLAIN.map((name) => [name, (...args: unknown[]) => store()[name](...args)])),
  setArtifactNotes: ((taskId: string, artifactId: string, draft: unknown) => store().setArtifactNotes(taskId, artifactId, draft ?? EMPTY_NOTES_DRAFT)) as never,
  spawnTransientSession: ((slot: string, options?: { hasMovedOn?: boolean }) => {
    if (!options) return store().spawnTransientSession(slot);
    const { hasMovedOn, ...rest } = options;
    return store().spawnTransientSession(slot, hasMovedOn === undefined ? rest : { ...rest, hasMovedOn: () => hasMovedOn });
  }) as never,
  flushDetailViewSave: panel.flushDetailViewSave as never,
  flushAllDetailViewSaves: panel.flushAllDetailViewSaves as never,
  setDetailViewSaveProject: panel.setDetailViewSaveProject as never,
};

const TASKS = ['t1', 't2', 'completed-t1', 'popout-1', 'new-task-dialog', 'command-terminal::project-1::slot-1'];
const ARTIFACTS = ['a1', 'a2'];
/** When a scenario starts. A request to a Browser pane is numbered by the clock. */
const START = Date.parse('2026-05-01T08:00:00.000Z');
const FILES = ['src/a.ts', 'b.md'];
const PROJECTS = ['project-1', 'project-2'];
const SLOTS = ['slot-1', 'slot-2', 'slot-3'];
const SESSIONS = ['s1', 's2', 'c1', 'c2', 'c3'];

const note = { id: 'n1', text: 'Move it', version: 2, mark: null };
const drafts = [null, { notes: [], pending: null }, { notes: [note], pending: null }, { notes: [], pending: { board: 1, boardTitle: 'One' } }];
const typedTexts = [
  { message: '', markText: '', editing: null },
  { message: 'a', markText: '', editing: null },
  { message: 'a', markText: 'b', editing: { noteId: 'n1', text: 'x' } },
  { message: 'a', markText: 'b', editing: { noteId: 'n1', text: 'y' } },
];
const places = [
  { artifactId: 'a1', x: 0, y: 10, zoom: 1 },
  { artifactId: 'a1', x: 0, y: 10, zoom: 1, fit: 'width' },
  { artifactId: 'a2', x: 0.5, y: 10, zoom: 1.25, fit: 'view' },
];
const saved = [
  null, '', '{', '[]', '7', '{}',
  JSON.stringify({ changesOpen: true, changesViewMode: 'expanded', dividerRatio: 0.4, changesSelectedFile: 'b.md', changesSelectedGroup: 'staged', changesViewedFiles: ['b.md', 'b.md', 'c'], changesScope: 'working-tree', changesFileTreeWidth: 240 }),
  JSON.stringify({ browserOpen: true, artifactsOpen: true, artifactsSelected: 'a1', artifactsPlace: places[2], changesSelectedCommit: 'abc', changesHistoryHeight: 120, changesSelectedGroup: 'changes', changesViewedFiles: [] }),
  JSON.stringify({ artifactsPlace: { ...places[0], fitted: true }, artifactsSelected: '', changesSelectedCommit: null, artifactsNotes: { a1: { notes: [note], pending: null }, a2: { notes: [], pending: null } } }),
  JSON.stringify({ artifactsPlace: places[0], artifactsTyped: { a1: { message: 'half', markText: 3, editing: { noteId: 'n1' } }, a2: { message: '' }, a3: null } }),
  JSON.stringify({ artifactsPlace: { ...places[0], fit: 'height' }, artifactsNotes: { a2: { notes: [], pending: null } }, artifactsTyped: {} }),
  JSON.stringify({ artifactsPlace: { artifactId: 'a1', x: 0, y: null, zoom: 1 }, artifactsNotes: null, artifactsTyped: 'no' }),
];

const task = (random: Dice) => taskRow({ id: random.one(TASKS.slice(0, 2)), detail_view_state: random.one(saved) });
const group = (random: Dice): unknown[] => random.one([[], ['staged'], ['changes']]);
const commandTerminal = (fields: { id: string; [key: string]: unknown }) =>
  sessionRow({ taskId: `${fields.id}-task`, transient: true, commandTerminalSlot: 'slot-1', ...fields });

const panelSteps: Record<string, (random: Dice, taskId: string) => unknown[]> = {
  toggleChangesOpen: (_random, taskId) => [taskId],
  setChangesOpen: (random, taskId) => [taskId, random.chance(0.5), ...(random.chance(0.3) ? ['project-2'] : [])],
  toggleArtifactsOpen: (_random, taskId) => [taskId],
  openArtifacts: (random, taskId) => [taskId, random.one(ARTIFACTS), random.one(PROJECTS)],
  closeArtifacts: (random, taskId) => [taskId, random.one(PROJECTS)],
  setArtifactsSelected: (random, taskId) => [taskId, random.one([...ARTIFACTS, null, ''])],
  setArtifactsLink: (random, taskId) => [taskId, random.one(['https://example.com/a', 'https://example.com/b', null])],
  setArtifactsShowVersion: (random, taskId) => [taskId, random.one([null, { artifactId: 'a1', version: 2 }, { artifactId: 'a1', version: 'original' }])],
  setArtifactsPicked: (random, taskId) => [taskId, random.one([null, { artifactId: 'a1', version: null }, { artifactId: 'a2', version: 3 }])],
  setArtifactsTyped: (random, taskId) => [taskId, random.one(ARTIFACTS), random.one(typedTexts), random.one(PROJECTS)],
  setArtifactsPlace: (random, taskId) => [taskId, random.one(places)],
  setArtifactNotes: (random, taskId) => [taskId, random.one(ARTIFACTS), random.one(drafts)],
  setChangesSelectedFile: (random, taskId) => [taskId, random.one([...FILES, null]), ...group(random)],
  setChangesScope: (random, taskId) => [taskId, random.one(['working', 'branch'])],
  setChangesFileTreeWidth: (random, taskId) => [taskId, random.one([200, 320.5, null])],
  toggleChangesFileViewed: (random, taskId) => [taskId, random.one(FILES)],
  markChangesFileViewed: (random, taskId) => [taskId, random.one(FILES)],
  setChangesViewMode: (random, taskId) => [taskId, random.one(['split', 'expanded'])],
  setDividerRatio: (random, taskId) => [taskId, random.one([0.25, 0.5])],
  toggleBrowserOpen: (_random, taskId) => [taskId],
  setBrowserOpen: (random, taskId) => [taskId, random.chance(0.5), ...random.one([[], [{ hold: true }], [{ hold: false }], [{ projectId: 'project-2' }]])],
  releaseBrowserHold: (_random, taskId) => [taskId],
  setBrowserGuest: (random, taskId) => [taskId, random.number(3)],
  clearBrowserGuest: (random, taskId) => [taskId, random.number(3)],
  setBrowserCrashedTasks: (random) => [random.one([{}, { t1: 'crashed' }, { t1: 'crashed', t2: 'out-of-memory' }, { t2: 'out-of-memory', t1: 'crashed' }])],
  loadBrowserCrashedTasks: () => [],
  setBrowserOffscreenTasks: (random) => [random.one([[], [{ taskId: 't1', driving: true }], [{ taskId: 't1', driving: false }, { taskId: 't2', driving: true }], [{ taskId: 't2', driving: true }, { taskId: 't1', driving: false }]])],
  loadBrowserOffscreenTasks: () => [],
  refreshBrowserUrl: (_random, taskId) => [taskId],
  requestBrowserNavigate: (random, taskId) => [taskId, random.one(['http://localhost:1', 'http://localhost:2'])],
  clearBrowserNavigate: (random, taskId) => [taskId, START + random.number(3)],
  setChangesSelectedCommit: (random, taskId) => [taskId, random.one(['abc', '', null])],
  setChangesHistoryHeight: (random, taskId) => [taskId, random.one([120, null])],
  requestCompletedView: (random, taskId) => [random.one([{ taskId, tab: 'usage' }, { taskId, tab: 'conversation', conversationTab: { swimlaneId: 'review' } }])],
  clearCompletedViewRequest: (_random, taskId) => [taskId],
  toggleMaximized: (_random, taskId) => [taskId],
  hydrateDetailViewStateForTasks: (random) => [[task(random), ...(random.chance(0.5) ? [taskRow({ id: 't3', detail_view_state: random.one(saved) })] : [])]],
  reloadDetailViewState: (random, taskId) => [taskId, random.chance(0.7) ? { ...task(random), id: taskId } : null],
  setShellOpen: (random, taskId) => [taskId, random.chance(0.5)],
  setShellViewMode: (random, taskId) => [taskId, random.one(['split', 'expanded'])],
  registerShellPaneMount: (random) => [random.one(SESSIONS)],
  releaseShellPaneMount: (random) => [random.one(SESSIONS)],
  flushDetailViewSave: (_random, taskId) => [taskId],
  flushAllDetailViewSaves: () => [],
  setDetailViewSaveProject: (random) => [random.one(PROJECTS)],
};

const slotOf = (random: Dice): [string, string] => [random.one(PROJECTS), random.one(SLOTS)];
const terminal = (random: Dice) => commandTerminal({
  id: random.one(['c1', 'c2', 'c3', 'c4']), projectId: random.one(PROJECTS), status: random.one(['running', 'running', 'suspended', 'exited']),
  commandTerminalSlot: random.one([...SLOTS, null]), commandTerminalBranch: random.one(['main', null]),
});
const terminalSteps: Record<string, (random: Dice) => unknown[]> = {
  requestHideCommandBar: () => [],
  requestCommandTerminalResume: (random) => [...slotOf(random), random.one(['agent-1', 'agent-2'])],
  takeCommandTerminalResume: slotOf,
  dropCommandTerminalResumesExcept: (random) => [random.one(PROJECTS), { $set: SLOTS.filter(() => random.chance(0.6)) }],
  requestCommandTerminalPromptLaunch: (random) => [random.one(PROJECTS), random.one(['p1', 'p2'])],
  takeCommandTerminalPromptLaunch: (random) => random.one([[], ['project-1'], ['project-2']]),
  requestCommandTerminalPrompt: (random) => [...slotOf(random), random.one(['p1', 'p2', ''])],
  takeCommandTerminalPrompt: slotOf,
  dropCommandTerminalPromptsExcept: (random) => [random.one(PROJECTS), { $set: SLOTS.filter(() => random.chance(0.6)) }],
  requestCommandTerminalWindowAction: (random) => [...slotOf(random), random.one(['commands', 'switch-branch', 'toggle-changes', 'toggle-browser', 'toggle-shell', 'rename'])],
  takeCommandTerminalWindowAction: slotOf,
  adoptTransientSession: (random) => [...slotOf(random), terminal(random)],
  requestCommandTerminalReveal: (random) => [terminal(random)],
  clearCommandTerminalReveal: (random) => [random.one(['c1', 'c2'])],
  killTransientSessionBySlot: (random) => [...slotOf(random), ...random.one([[], [{}], [{ respawn: true }]])],
  clearTransientSessionById: (random) => [random.one(SESSIONS)],
  killTransientSessionForProject: (random) => [random.one(PROJECTS)],
  spawnTransientSession: (random) => [random.one(SLOTS)],
};

function randomScenario(seed: number, kind: 'panels' | 'terminals'): Scenario {
  const random = dice(seed);
  const steps: Step[] = [];
  const makers: Record<string, (random: Dice, taskId: string) => unknown[]> = kind === 'panels' ? panelSteps : terminalSteps;
  while (steps.length < 40) {
    if (random.chance(0.15)) steps.push({ wait: random.one([200, 499, 500, 1]) });
    else if (random.chance(0.1)) steps.push({ answer: 'tasks.setDetailViewState', maybe: true });
    else if (random.chance(0.03)) steps.push({ project: random.one([null, { id: 'project-2', path: '/other' }]) });
    else {
      const name = random.one(Object.keys(makers));
      steps.push({ do: name, with: makers[name](random, random.chance(0.75) ? random.one(TASKS.slice(0, 2)) : random.one(TASKS)) });
    }
  }
  return {
    about: `${kind} at random, ${seed}`,
    ...(kind === 'panels' && seed % 5 === 0 ? { poppedOut: ['project-1', 't2'] as [string, string] } : {}),
    sessions: everySession,
    replies: {
      'browser.getCrashedSurfaces': { t2: 'crashed' },
      'browser.getOffscreenSurfaces': [{ taskId: 't2', driving: true }],
      'sessions.killTransient': null,
      'sessions.spawnTransient': { session: commandTerminal({ id: `c${5 + seed}` }), slot: 'slot-1', branch: 'main' },
    },
    steps,
  };
}

const activity = { s1: 'idle', s2: 'thinking', c1: 'idle', c2: 'permission' };
const everySession = {
  sessions: [
    sessionRow({ id: 's1', taskId: 't1' }), sessionRow({ id: 's2', taskId: 't2' }),
    commandTerminal({ id: 'c1', commandTerminalBranch: 'main' }),
    commandTerminal({ id: 'c2', commandTerminalSlot: 'slot-2' }),
    commandTerminal({ id: 'c3', projectId: 'project-2' }),
  ],
  activeSessionId: 'c1',
  sessionActivity: activity,
  sessionFirstOutput: { s1: true, c1: true },
  transientSessions: {
    'project-1::slot-1': { projectId: 'project-1', slot: 'slot-1', sessionId: 'c1', branch: 'main' },
    'project-1::slot-2': { projectId: 'project-1', slot: 'slot-2', sessionId: 'c2', branch: null },
    'project-2::slot-1': { projectId: 'project-2', slot: 'slot-1', sessionId: 'c3', branch: 'main' },
  },
};

const taskOwner = { kind: 'task', taskId: 't1' };
const slotOwner = { kind: 'command-terminal', slot: 'slot-1' };
const newShell = sessionRow({ id: 'shell-1', taskId: 'shell-1', transient: true, shellFor: taskOwner });
const spawned = { session: commandTerminal({ id: 'c9' }), slot: 'slot-3', branch: 'main', checkoutError: 'It has changes' };
const settings = { sessionId: 'c1', agent: 'claude', model: 'large' };
const save = 'tasks.setDetailViewState';

const written: Scenario[] = [
  {
    about: 'a shell that starts while its pane is closed',
    steps: [
      { do: 'showShell', with: ['project-1', taskOwner] },
      { do: 'setShellViewMode', with: ['t1', 'expanded'] },
      { do: 'setShellOpen', with: ['t1', false] },
      { answer: 'sessions.startShell', value: newShell },
      { do: 'showShell', with: ['project-1', taskOwner] },
      { do: 'showShell', with: ['project-1', slotOwner] },
      { answer: 'sessions.startShell', value: sessionRow({ id: 'shell-2', taskId: 'shell-2', transient: true, shellFor: slotOwner }) },
    ],
  },
  {
    about: 'a shell that does not start',
    steps: [
      { do: 'showShell', with: ['project-1', taskOwner] },
      { fail: 'sessions.startShell', message: 'spawn pwsh ENOENT' },
      { do: 'showShell', with: ['project-1', taskOwner] },
      { fail: 'sessions.startShell', message: '' },
    ],
  },
  {
    about: 'a Command Terminal that starts',
    sessions: { ...everySession, spawnProgress: { 'c9-task': 'Starting', t1: 'Starting' } },
    steps: [
      { do: 'spawnTransientSession', with: ['slot-3', { branch: 'main', grid: { cols: 80, rows: 24 }, resumeAgentSessionId: 'agent-1', boardPromptId: '' }] },
      { answer: 'sessions.spawnTransient', value: spawned },
      { do: 'spawnTransientSession', with: ['slot-3', { boardPromptId: 'p1', hasMovedOn: true }] },
      { answer: 'sessions.spawnTransient', value: spawned },
      { do: 'spawnTransientSession', with: ['slot-3', { hasMovedOn: false }] },
      { project: { id: 'project-2', path: '/other' } },
      { answer: 'sessions.spawnTransient', value: { ...spawned, session: commandTerminal({ id: 'c9', status: 'suspended' }) } },
      { do: 'spawnTransientSession', with: ['slot-3'] },
      { fail: 'sessions.spawnTransient', message: 'No agent' },
      { project: null },
      { do: 'spawnTransientSession', with: ['slot-3'] },
    ],
  },
  {
    about: 'Command Terminals that end',
    sessions: everySession,
    steps: [
      { do: 'killTransientSessionBySlot', with: ['project-1', 'slot-1', { respawn: true }] },
      { fail: 'sessions.killTransient', message: 'It is gone' },
      { do: 'killTransientSessionForProject', with: ['project-1'] },
      { do: 'adoptTransientSession', with: ['project-1', 'slot-3', commandTerminal({ id: 'c4' })] },
      { fail: 'sessions.killTransient', message: 'It is gone' },
      { do: 'killTransientSessionForProject', with: ['project-1'] },
      { do: 'killTransientSessionBySlot', with: ['project-1', 'slot-1'] },
    ],
  },
  {
    about: 'two Command Terminals that end with their project',
    sessions: everySession,
    steps: [
      { do: 'killTransientSessionForProject', with: ['project-1'] },
      { fail: 'sessions.killTransient', message: 'It is gone' },
      { answer: 'sessions.killTransient' },
    ],
  },
  {
    // The original keeps the one that comes late.
    about: 'a Command Terminal that starts while its project is deleted',
    sessions: everySession,
    steps: [
      { do: 'spawnTransientSession', with: ['slot-3'] },
      { do: 'killTransientSessionForProject', with: ['project-1'] },
      { answer: 'sessions.killTransient' },
      { answer: 'sessions.killTransient' },
      { project: null },
      { answer: 'sessions.spawnTransient', value: spawned },
    ],
  },
  {
    about: 'the branch changes while it is read',
    sessions: everySession,
    steps: [
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { do: 'refreshTransientBranchesFromHead', with: ['project-2', '/other'] },
      { answer: 'git.worktreeHead', value: { branch: 'feature', sha: '0123456789' } },
      { answer: 'git.worktreeHead', value: { branch: null, sha: '0123456789' } },
      { answer: 'git.worktreeHead', value: { branch: null, sha: null } },
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { answer: 'git.worktreeHead', value: { branch: 'feature', sha: '0123456789' } },
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { fail: 'git.worktreeHead', message: 'No git' },
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { answer: 'git.worktreeHead', value: { branch: '', sha: '0123456789' } },
      { do: 'refreshTransientBranchesFromHead', with: ['project-3', '/none'] },
    ],
  },
  {
    about: 'a model that cannot be set',
    steps: [
      { do: 'injectTransientSettings', with: [settings] },
      { answer: 'sessions.injectSettings', value: { ok: true, injected: true } },
      { do: 'injectTransientSettings', with: [settings] },
      { answer: 'sessions.injectSettings', value: { ok: false, reason: 'the agent is busy' } },
      { do: 'injectTransientSettings', with: [settings] },
      { fail: 'sessions.injectSettings', message: 'no such session' },
    ],
  },
  {
    about: 'an artifact closed with a save waiting, under way and done',
    steps: [
      { do: 'hydrateDetailViewStateForTasks', with: [[taskRow({ id: 't1' })]] },
      { do: 'openArtifacts', with: ['t1', 'a1', 'project-2'] },
      { do: 'closeArtifacts', with: ['t1', 'project-2'] },
      { wait: 500 },
      { do: 'openArtifacts', with: ['t1', 'a1', 'project-2'] },
      { wait: 500 },
      { answer: save },
      { do: 'closeArtifacts', with: ['t1', 'project-2'] },
      { answer: save },
      { wait: 500 },
      { answer: save },
      { do: 'openArtifacts', with: ['t1', 'a1', 'project-2'] },
      { do: 'flushDetailViewSave', with: ['t1'] },
      { fail: save, message: 'The database is locked' },
      { do: 'closeArtifacts', with: ['t1', 'project-2'] },
      { wait: 1000 },
      { do: 'closeArtifacts', with: ['t1', 'project-2'] },
    ],
  },
  {
    about: 'an artifact that opens over every other pane',
    sessions: {
      changesOpenTasks: { $set: ['t2', 't1'] }, changesViewMode: { t1: 'expanded', t2: 'split' }, browserOpenTasks: { $set: ['t1'] },
      shellOpenEntities: { $set: ['t1'] }, shellViewMode: { t1: 'expanded' }, artifactsLink: { t1: 'https://example.com' },
    },
    steps: [
      { do: 'openArtifacts', with: ['t1', 'a1', 'project-1'] },
      { wait: 500 },
      { do: 'setBrowserOpen', with: ['t1', true] },
      { do: 'reloadDetailViewState', with: ['t1', null] },
      { wait: 500 },
    ],
  },
  {
    about: 'the same said twice, and taken back',
    steps: [
      ...[0, 1, 2, 2, 3, 0].map((at) => ({ do: 'setArtifactsTyped', with: ['t1', 'a1', typedTexts[at], 'project-1'] })),
      { do: 'setArtifactsTyped', with: ['t1', 'a2', typedTexts[1], 'project-1'] },
      ...[0, 0, 1, 2].map((at) => ({ do: 'setArtifactsPlace', with: ['t1', places[at]] })),
      { do: 'setArtifactsShowVersion', with: ['t1', { artifactId: 'a1', version: 2 }] },
      { do: 'setArtifactsShowVersion', with: ['t1', null] },
      { do: 'setChangesSelectedFile', with: ['t1', 'b.md', 'staged'] },
      { do: 'setChangesSelectedFile', with: ['t1', 'b.md', 'staged'] },
      { do: 'setChangesSelectedFile', with: ['t1', 'b.md', 'changes'] },
      { do: 'setChangesSelectedFile', with: ['t1', 'b.md'] },
      { do: 'setChangesSelectedFile', with: ['t1', null] },
      { do: 'requestBrowserNavigate', with: ['t1', 'http://localhost:1'] },
      { do: 'requestBrowserNavigate', with: ['t2', 'http://localhost:2'] },
      { do: 'clearBrowserNavigate', with: ['t1', START] },
      { do: 'clearBrowserNavigate', with: ['t2', START] },
      { do: 'clearBrowserNavigate', with: ['t2', START + 1] },
      { do: 'registerShellPaneMount', with: ['s1'] },
      { do: 'registerShellPaneMount', with: ['s1'] },
      { do: 'releaseShellPaneMount', with: ['s1'] },
      { do: 'releaseShellPaneMount', with: ['s1'] },
      { do: 'releaseShellPaneMount', with: ['s1'] },
      { wait: 500 },
    ],
  },
  {
    about: 'typed text read back from the disk',
    steps: [
      { do: 'hydrateDetailViewStateForTasks', with: [[
        taskRow({ id: 't1', detail_view_state: JSON.stringify({ artifactsTyped: { a1: { message: 'half', markText: 3, editing: { noteId: 'n1' } }, a2: { markText: 'mark', editing: { noteId: 'n1', text: 'x' } }, a3: { message: '' }, a4: null, a5: { editing: null } } }) }),
        taskRow({ id: 't2', detail_view_state: JSON.stringify({ artifactsTyped: { a1: { message: 5, editing: { noteId: 1, text: 'x' } } } }) }),
      ]] },
    ],
  },
  {
    about: 'a branch that main does not take',
    sessions: everySession,
    steps: [
      { do: 'refreshTransientBranchesFromHead', with: ['project-1', '/repo'] },
      { answer: 'git.worktreeHead', value: { branch: 'feature', sha: '0123456789' } },
      { fail: 'sessions.setTransientBranch', message: 'It is gone' },
    ],
  },
  {
    about: 'what no answer leaves alone',
    sessions: { browserCrashedTasks: { $map: { t1: 'crashed' } }, browserOffscreenTasks: { $set: ['t1'] } },
    steps: [
      { do: 'loadBrowserCrashedTasks' },
      { fail: 'browser.getCrashedSurfaces', message: 'no' },
      { do: 'loadBrowserOffscreenTasks' },
      { fail: 'browser.getOffscreenSurfaces', message: 'no' },
      { do: 'loadBrowserCrashedTasks' },
      { answer: 'browser.getCrashedSurfaces', value: {} },
      { do: 'loadBrowserOffscreenTasks' },
      { answer: 'browser.getOffscreenSurfaces', value: [] },
    ],
  },
  {
    about: 'an artifact with no id',
    steps: [{ do: 'hydrateDetailViewStateForTasks', with: [[taskRow({ id: 't1' })]] }, { do: 'openArtifacts', with: ['t1', '', 'project-1'] }, { wait: 500 }, { answer: save }],
  },
  {
    about: 'panes of dialogs, which are never saved',
    steps: [
      ...['new-backlog-task-dialog', 'board-manager-dialog', 'dialog-t1'].map((id) => ({ do: 'setDividerRatio', with: [id, 0.25] })),
      { wait: 500 },
    ],
  },
];

export const sessionScenarios: Scenario[] = [
  ...written,
  ...Array.from({ length: 40 }, (_unused, seed) => randomScenario(seed + 1, 'panels')),
  ...Array.from({ length: 15 }, (_unused, seed) => randomScenario(seed + 101, 'terminals')),
];

// Functions that only read: random sessions in, one answer out.

type Rows = Parameters<typeof index.findSessionForTask>[0];
const grown = (sessions: unknown): Rows => (sessions as Record<string, unknown>[]).map(grow) as unknown as Rows;

function randomSessions(random: Dice): unknown[] {
  return Array.from({ length: random.number(7) }, (_unused, position) => {
    const taskId = random.one(['t1', 't2']);
    const owner = random.one([{}, {}, { designAgentFor: taskId, transient: true }, { transient: true, commandTerminalSlot: random.one([...SLOTS, null]), commandTerminalBranch: random.one(['main', null]) }, { transient: true, shellFor: random.one([taskOwner, slotOwner]) }]);
    return sessionRow({
      id: `s${position}`, taskId: Object.keys(owner).length > 0 ? `own-${position}` : taskId, projectId: random.one(PROJECTS),
      status: random.one(['running', 'running', 'queued', 'suspended', 'exited']),
      startedAt: random.one(['2026-01-01T00:00:00.000Z', '2026-01-02T00:00:00.000Z']), ...owner,
    });
  });
}
const activities = ['thinking', 'idle', 'permission', 'idle'];
/** A task's agent ended its turn, while the task's Design agent has or has not. */
const designing = ['thinking', 'idle', 'permission'].flatMap((agent) => ['idle', 'thinking', 'permission'].map((own) => [
  [sessionRow({ id: 's1', taskId: 't1' }), sessionRow({ id: 's2', taskId: 'own-2', transient: true, designAgentFor: 't1' })],
  { s1: own, s2: agent }, {}, 'project-1', 't1', 's1',
]));
const readings = [...designing, ...Array.from({ length: 160 }, (_unused, seed) => {
  const random = dice(seed + 1000);
  const sessions = randomSessions(random);
  const sessionActivity = Object.fromEntries(sessions.filter(() => random.chance(0.8)).map((session) => [(session as { id: string }).id, random.one(activities)]));
  const entries = Object.fromEntries(sessions.filter(() => random.chance(0.4)).map((session, position) => {
    const projectId = random.one(PROJECTS);
    const slot = SLOTS[position % 3];
    return [`${projectId}::${slot}`, { projectId, slot, sessionId: (session as { id: string }).id, branch: null }];
  }));
  return [sessions, sessionActivity, entries, random.one([...PROJECTS, null]), random.one(['t1', 't2', '']), random.one(['s0', 's1', 's2', 's9'])];
})];

const idOf = (session: { id: string } | null | undefined): string | null => session?.id ?? null;
export const sessionReadings = {
  inputs: readings,
  call: (sessionRows: unknown, sessionActivity: never, entries: never, projectId: string | null, taskId: string, sessionId: string) => {
    const sessions = grown(sessionRows);
    const sessionActivityReason = Object.fromEntries(sessions.map((session, since) => [(session as { id: string }).id, { kind: 'idle' as const, since }]));
    const held = { ...useSessionStore.getInitialState(), sessions: sessions as never, sessionActivity, sessionActivityReason };
    const subject = (activityNow: never) => {
      const found = design.idleToastSubject(held, sessionId, activityNow, { kind: 'idle', since: 1000 });
      return found && [found.session.id, found.state, found.reason ?? null];
    };
    return {
      forTask: idOf(index.findSessionForTask(sessions, taskId)),
      byTask: Object.fromEntries([...index.buildSessionByTaskId(sessions as never)].map(([key, session]) => [key, session.id])),
      hasState: index.hasSessionState(held, sessionId),
      designAgent: idOf(design.selectDesignAgentSession(sessions, projectId ?? '', taskId)),
      workingDesignAgent: design.workingDesignAgentId(held, taskId),
      shownActivity: design.shownActivitySessionId(held, taskId, sessionId),
      shownWithNoSession: design.shownActivitySessionId(held, taskId, undefined) ?? null,
      idleToast: subject('idle' as never),
      permissionToast: subject('permission' as never),
      thinkingToast: subject('thinking' as never),
      liveSlots: transient.selectLiveCommandTerminalSlots(sessions, projectId),
      projectSessions: transient.selectCurrentProjectTransientSessionIds(entries, projectId),
      summary: transient.selectCommandTerminalSummary(sessions, sessionActivity, projectId),
      adoptable: idOf(recovery.findAdoptableTransientSession(sessions, entries, projectId ?? '', 'slot-1')),
      recovered: recovery.planTransientRecovery({ sessions, transientSessions: entries }),
      taskShell: idOf(shell.selectShellPaneSession(sessions, projectId, taskOwner as never)),
      slotShell: idOf(shell.selectShellPaneSession(sessions, projectId, slotOwner as never)),
      shellOpen: shell.selectShellPaneOpen({ sessions: sessions as never, shellOpenEntities: new Set(['t1']) }, projectId, taskOwner as never),
      mounted: shell.shellPaneSessionIdsFromKey(shell.selectMountedShellPaneKey({ b: 1, [sessionId]: 2, a: 1 })),
      noneMounted: shell.shellPaneSessionIdsFromKey(shell.selectMountedShellPaneKey({})),
    };
  },
};

export const sessionLists = {
  inputs: readings.slice(0, 60).map(([sessions], position) => [sessions, sessionRow({ id: `s${position % 8}`, taskId: position % 3 === 0 ? 't1' : 't2' }), ['t1', 'own-1']]),
  call: (sessionRows: unknown, next: never, taskIds: string[]) => {
    const sessions = grown(sessionRows) as never;
    const session = grow(next) as never;
    /** The ids, and at the end which places hold the new session itself. */
    const ids = (list: { sessions: { id: string }[]; _sessionByTaskId: Map<string, { id: string }> }) => [
      list.sessions.map((row) => row.id), [...list._sessionByTaskId].map(([taskId, row]) => [taskId, row.id]),
      [...list.sessions, ...list._sessionByTaskId.values()].map((row) => row === session),
    ];
    return {
      upserted: ids(index.withSessionUpserted(sessions, session)),
      withoutTasks: ids(index.withoutSessionsForTasks(sessions, new Set(taskIds))),
      withoutTask: ids(index.withoutSessionsForTasks(sessions, 't1')),
    };
  },
};

// What the parts around the board draw first, each with what the stores hold.
import { createElement as h, type ComponentProps, type ComponentType, type ReactElement } from 'react';
import { drawn, NOW } from './page';
import { pieces } from './pieces';
import { NO_PROGRESS, useAnswers } from '../stand-ins/answers';
import { agent, before, git, LANES, missing, news, NO_GIT, project, session, signedOut, task, update, workflow } from '../layout-data';
import { fill, startOver, type LayoutState, type ToastGiven } from '../layout-state';
import { AnnouncementsPage } from '../../../../../../src/renderer/components/announcements/AnnouncementsPage';
import { AppLayout } from '../../../../../../src/renderer/components/layout/AppLayout';
import { AppRail } from '../../../../../../src/renderer/components/layout/AppRail';
import { StatusBar } from '../../../../../../src/renderer/components/layout/StatusBar';
import { PanelErrorBoundary } from '../../../../../../src/renderer/components/PanelErrorBoundary';
import { SurfaceBoundary } from '../../../../../../src/renderer/components/layout/SurfaceBoundary';
import { TitleBar } from '../../../../../../src/renderer/components/layout/TitleBar';
import { ToastContainer } from '../../../../../../src/renderer/components/layout/ToastContainer';
import { deriveWelcomeReadiness, type WelcomeReadinessInput } from '../../../../../../src/renderer/components/layout/welcome-readiness';
import { WelcomeScreen } from '../../../../../../src/renderer/components/layout/WelcomeScreen';
import { createOverlayEntry } from '../../../../../../src/renderer/utils/overlay-gate';

const parts: Record<string, ComponentType<never>> = { AnnouncementsPage, AppLayout, AppRail, StatusBar, TitleBar, ToastContainer, WelcomeScreen };

type Answers = Partial<ReturnType<typeof useAnswers.getState>>;
type Case = [part: string, state: LayoutState, props?: object, answers?: Answers];

// Only the rail takes handlers, and no first drawing shows them.
const HANDLERS: Record<string, object> = { AppRail: { onToggleProjects: () => {}, onOpenSearch: () => {}, onToggleCommandTerminal: () => {} } };

export const draw = (part: string, state: LayoutState, { underOverlay = false, ...props }: { underOverlay?: boolean } = {}, answers: Answers = {}): string[] => {
  startOver();
  useAnswers.setState(useAnswers.getInitialState(), true);
  useAnswers.setState(answers);
  fill(state);
  const overlay = createOverlayEntry();
  if (underOverlay) overlay.open();
  // The markdown library gives a link its own node as an attribute, which says nothing.
  const html = drawn(h(parts[part], { ...HANDLERS[part], ...props } as never));
  overlay.close();
  return pieces(html).map((piece) => piece.replace(' | node=[object Object]', ''));
};

const P = project();
const TREE = project({ path: 'C:\\Users\\dev\\sample\\.kangentic\\worktrees\\7' });
const running = session();
const status: LayoutState[] = [
  {},
  { project: P },
  { project: P, appVersion: '0.74.0', sessions: [running], tasks: [task()], swimlanes: LANES },
  {
    project: P,
    sessions: [
      running, session({ id: 'b', taskId: 'b' }), session({ id: 'c', taskId: 'c', status: 'queued' }), session({ id: 'd', taskId: 'd', status: 'queued' }),
      session({ id: 'e', projectId: 'other' }), session({ id: 'f', workflowId: 'w' }), session({ id: 'g', workflowId: '' }),
      session({ id: 'h', shellFor: { kind: 'task', taskId: 'task-1' } }), session({ id: 'i', designAgentFor: 'task-1' }), session({ id: 'j', transient: true }),
      session({ id: 'k', status: 'exited' }),
    ],
    tasks: [task(), task({ id: 'b', swimlane_id: 'lane-done' }), task({ id: 'c', swimlane_id: 'gone' })],
    swimlanes: LANES,
  },
  { project: P, sessions: [session({ status: 'queued' })] },
  { project: P, agentList: [missing('claude', 'Claude Code'), missing('codex', 'Codex CLI')], appVersion: '' },
  { project: project({ default_agent: 'codex' }), agentList: [missing('claude', 'Claude Code'), agent('codex', 'Codex CLI')] },
  { project: project({ default_agent: 'codex' }), agentList: [missing('codex', 'Codex <CLI>')], appVersion: '0.74.0' },
  { agentList: [missing('claude', 'Claude Code')], appVersion: '0.74.0' },
];

const rail = (props: object = {}) => ({
  projectsOpen: false, projectsAvailable: true, searchOpen: false, commandTerminalOpen: false, ...props,
});
const terminal = (id: string, projectId = 'project-1') => session({ id, taskId: id, projectId, transient: true, commandTerminalSlot: 'slot-1' });
const rails: Array<[LayoutState, object?]> = [
  [{}],
  [{}, { projectsAvailable: false }],
  [{ project: P }, { projectsOpen: true, searchOpen: true }],
  [{ project: P }, { commandTerminalOpen: true }],
  [{ project: P, settingsOpen: true }, { commandTerminalOpen: true, projectsAvailable: false }],
  ...(['statsOpen', 'monitorOpen', 'graphOpen', 'workflowsOpen', 'newsOpen', 'updatesOpen'] as const).flatMap((page): Array<[LayoutState, object?]> => [
    [{ [page]: true }], [{ [page]: true, settingsOpen: true }], [{ [page]: true, poppedOut: ['stats', 'monitor', 'knowledge-graph', 'workflows'] }],
  ]),
  [{ poppedOut: ['stats'] }],
  [{ project: P, sessions: [terminal('t')], sessionActivity: { t: 'thinking' } }],
  [{ project: P, sessions: [terminal('t'), terminal('u')], sessionActivity: { t: 'thinking', u: 'idle' } }],
  [{ project: P, sessions: [terminal('t'), terminal('u', 'other')] }],
  [{ project: P, sessions: [terminal('t')], commandBarOpening: true }],
  [{ workflows: [workflow('a', 'draft'), workflow('b', 'finished', true)] }],
  [{ workflows: [workflow('a', 'running')] }],
  [{ workflows: [workflow('a', 'running', false, 1)] }],
  [{ workflows: [workflow('a', 'running'), workflow('b', 'paused', true)] }],
  [{ workflows: [workflow('a', 'paused')] }],
  ...(['idle', 'checking', 'downloading', 'ready', 'waiting', 'blocked', 'up-to-date'] as const).map((phase): [LayoutState] => [{ updateStatus: update(phase as never, { version: '0.75.0' }) }]),
  [{ updateStatus: update('ready'), updatesOpen: true }],
  [{ news: [news('a', 'One', null)] }],
  [{ news: Array.from({ length: 12 }, (_, place) => news(`n${place}`, 'Many', place === 3 ? '2026-10-02T09:00:00.000Z' : null)) }],
];

const toasts: ToastGiven[][] = [
  [],
  [{ title: 'Plain', message: 'A line.' }],
  [{ title: 'Kept', message: 'It stays.', variant: 'warning', persistent: true, action: { label: 'Review', icon: 'review' } }],
  ...(['info', 'success', 'warning', 'error'] as const).map((variant): ToastGiven[] => [{ title: variant, message: 'With <b> & "quotes"', variant, reported: true, opens: true }]),
  ...(['settings', 'retry', 'update', undefined] as const).map((icon): ToastGiven[] => [{ title: 'Act', message: 'Do it', persistent: true, action: { label: 'Go', icon } }]),
  [
    { title: 'Artifact saved', titleTag: 'v4', message: 'In the task.', since: before(NOW, 0.1), durationMs: 0 },
    { title: 'Now', message: '', since: NOW },
    { title: 'Not a date', message: 'x', since: 'never', variant: 'error', persistent: true, opens: true },
  ],
];

const long = 'A line that says a lot. '.repeat(12);
const link = (label: string, qr?: boolean) => ({ label, url: `https://example.com/${label.toLowerCase()}`, ...(qr ? { qr } : {}) });
const pages: LayoutState[] = [
  {},
  { config: { statusBarVisible: false } },
  { news: [news('a', 'The only one', null)] },
  {
    news: [
      news('a', 'The latest', '2026-10-03T09:00:00.000Z', {
        publishedAt: before(NOW, 2), links: [link('Phone', true), link('Notes'), link('Play', true)],
        sections: [{ heading: 'One', body: 'Text *here*', links: [link('More')] }, { heading: 'Only a heading' }, { body: 'Only text' }, { links: [link('Scan', true)] }, { heading: '', links: [] }],
      }),
      news('b', 'Unread', null, { body: `${long}\nsecond line\n\nanother paragraph` }, before(NOW, 9)),
      news('c', 'Read', '2026-10-02T09:00:00.000Z', { body: '# Title\n**bold** _under_ `code` [text](https://example.com) and [open]' }, before(NOW, 0.01)),
      news('d', 'Read and open', '2026-10-02T09:00:00.000Z', { sections: [{ heading: 'In it' }], links: [link('Open')] }),
      news('e', 'Empty', null, { body: '', sections: [] }),
      news('f', 'Gaps', null, { body: 'one\n   \ntwo\r\n\r\nthree' }),
    ],
    expandedNews: 'd',
  },
  { news: [news('a', 'First', null), news('b', 'Unread and open', null)], expandedNews: 'b' },
];

const CLAUDE = agent('claude', 'Claude Code', { version: '2.1.0', authenticated: true });
const REST = ['goose', 'gemini', 'aider', 'codex', 'kimi'].map((name) => missing(name, name));
const ready: LayoutState = { appVersion: '0.74.0', agentListLoaded: true, gitInfo: git(), agentList: [CLAUDE, ...REST] };
const welcomes: LayoutState[] = [
  {},
  { appVersion: '0.74.0', gitInfo: git() },
  { agentListLoaded: true, agentList: [CLAUDE] },
  ready,
  { ...ready, agentList: [agent('claude', 'Claude Code', { version: null })] },
  { ...ready, gitInfo: git({ version: null }), agentList: [CLAUDE, agent('codex', 'Codex CLI'), signedOut('kimi', 'Kimi Code')] },
  { ...ready, gitInfo: NO_GIT },
  { ...ready, gitInfo: NO_GIT, agentList: REST },
  { ...ready, agentList: REST },
  { ...ready, agentList: REST.slice(0, 3) },
  { ...ready, agentList: [missing('unknown', 'Unknown')] },
  { ...ready, agentList: [] },
  { ...ready, agentList: [...REST, signedOut('kimi', 'Kimi Code'), signedOut('codex', 'Codex CLI')] },
  { ...ready, agentList: [signedOut('kimi', 'Kimi Code'), CLAUDE], gitInfo: NO_GIT },
  { ...ready, agentList: [agent('claude', 'Claude Code', { version: '' }), agent('codex', 'Codex CLI', { version: null }), signedOut('opencode', 'OpenCode'), signedOut('claude2', 'No login')], gitInfo: { ...NO_GIT, found: false } },
  { ...ready, agentList: [], gitInfo: git({ version: '2.10.0', meetsMinimum: false }) },
  { ...ready, agentList: [], gitInfo: git({ version: null, meetsMinimum: false }) },
];

const open: LayoutState = { project: P, projects: [P], projectsHydrated: true, launchChecked: true, sessionsHydrated: true, swimlanes: LANES, tasks: [task()] };
const working: LayoutState = { ...open, sessions: [running], sessionActivity: { 'session-1': 'thinking' } };
const layouts: Array<[LayoutState, Answers?]> = [
  [{}],
  [{ projectsHydrated: true }],
  [{ launchChecked: true, project: P, projects: [P] }],
  [{ projectsHydrated: true, launchChecked: true }],
  [{ projectsHydrated: true, launchChecked: true, projects: [P] }],
  [open],
  [{ ...open, launchChecked: false }],
  [working],
  [{ ...open, pendingDetailWindowsProjectId: 'project-1' }],
  [{ ...working, pendingDetailWindowsProjectId: 'project-1' }],
  [{ ...working, config: { terminal: { panelCollapsed: true } } }],
  [{ ...working, config: { terminal: { panelHeight: 311.5 } } }],
  [{ ...working, config: { terminalPanelVisible: false, statusBarVisible: false } }],
  [{ ...working, activeView: 'backlog' }],
  [open, { sidebar: { open: false, width: 200.5, isResizing: false, ready: true } }],
  [working, { sidebar: { open: false, width: 180, isResizing: true, ready: true } }],
  [working, { sidebar: { open: true, width: 180, isResizing: true, ready: false } }],
  ...(['statsOpen', 'monitorOpen', 'graphOpen', 'workflowsOpen', 'newsOpen', 'updatesOpen'] as const).flatMap((page): Array<[LayoutState]> => [
    [{ ...open, [page]: true }], [{ ...open, [page]: true, poppedOut: ['stats', 'monitor', 'knowledge-graph', 'workflows'] }],
  ]),
  [{ ...open, settingsOpen: true, checklistOpen: true }, { searchOpen: true, progress: { ...NO_PROGRESS, taskCreated: true } }],
];

const cases: Case[] = [
  ...status.map((state): Case => ['StatusBar', state]),
  ...([[{}], [{ project: P }], [{ project: P }, { showProjectContext: false }], [{ project: TREE }], [{ project: project({ name: 'A <b> & c', path: '' }) }]] as Array<[LayoutState, object?]>)
    .map(([state, props]): Case => ['TitleBar', state, props]),
  ...rails.map(([state, props]): Case => ['AppRail', state, rail(props)]),
  ...pages.map((state): Case => ['AnnouncementsPage', state]),
  ...welcomes.map((state): Case => ['WelcomeScreen', state]),
  ...layouts.map(([state, answers]): Case => ['AppLayout', state, undefined, answers]),
  // An archived task keeps its column, and is no task of the board any more.
  ['StatusBar', { project: P, tasks: [task()], archivedTasks: [task({ id: 'old' }), task({ id: 'older' })], swimlanes: LANES }],
];

/** The toasts changed after 0.74.0, so `newer/record.ts` records them. */
export const toastCases: Case[] = [
  ...toasts.map((given): Case => ['ToastContainer', { toasts: given }]),
  ['ToastContainer', { toasts: [{ title: 'Low', message: 'In a window' }] }, { bottomOffsetPx: 12 }],
  ...toasts.slice(1).map((given): Case => ['ToastContainer', { toasts: given }, { underOverlay: true }]),
];

const readiness: WelcomeReadinessInput[] = [null, { found: false }, { found: true }].flatMap((gitInfo) => [false, true].flatMap((agentListLoaded) => [
  [], [missing('codex', 'Codex CLI')], [CLAUDE], [signedOut('kimi', 'Kimi Code')], [signedOut('kimi', 'Kimi Code'), CLAUDE, missing('codex', 'Codex CLI'), agent('aider', 'Aider'), signedOut('grok', 'Grok Build')],
].map((agentList) => ({ gitInfo, agentListLoaded, agentList }))));

const SURFACE_NAMES = ['sidebar', 'app-rail', 'title-bar', 'board', 'terminal-panel', 'backlog', 'status-bar', 'settings', 'command-terminal', 'search'] as const;

export default {
  'layout-markup': { call: draw, inputs: cases, now: NOW },
  'title-bar-mac': {
    call: (state: LayoutState) => draw('TitleBar', state),
    inputs: [[{ project: P }], [{}]] as Array<[LayoutState]>,
    platform: 'darwin',
  },
  'surface-boundary': {
    // A drawing on the server has no boundaries, so this one starts as after an error.
    call: (surface: (typeof SURFACE_NAMES)[number]) => {
      const Failed = () => {
        const { props } = (SurfaceBoundary as (props: object) => ReactElement<ComponentProps<typeof PanelErrorBoundary>>)({ surface, onDismiss: () => {}, children: null });
        const boundary = new PanelErrorBoundary(props);
        boundary.state = { hasError: true, error: new Error('It broke') };
        return boundary.render();
      };
      return pieces(drawn(h(Failed)));
    },
    inputs: SURFACE_NAMES.map((name): [typeof name] => [name]),
  },
  'welcome-readiness': { call: deriveWelcomeReadiness, inputs: readiness.map((given): [WelcomeReadinessInput] => [given]) },
};

// What the layout does by itself, step by step: one page shows at a time, the shortcuts, the walkthrough.
import type { ReactElement } from 'react';
import { endings, mount, NOW, page, play, replaceGlobals, type Mounted, type Step } from './page';
import { given, NO_PROGRESS, useAnswers } from '../stand-ins/answers';
import { LANES, project, session, task } from '../layout-data';
import { fill, startOver, type LayoutState } from '../layout-state';
import { AppLayout } from '../../../../../../src/renderer/components/layout/AppLayout';
import { useAnnouncementsStore } from '../../../../../../src/renderer/stores/announcements-store';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../../src/renderer/stores/monitor-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useUpdaterStore } from '../../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import { useWindowStore } from '../../../../../../src/renderer/window-manager/store/window-store';

/** The parts whose coming and going is written down. */
const PARTS = [
  'KanbanBoard', 'BacklogView', 'TerminalPanel', 'WelcomeScreen', 'StatsPage', 'MonitorPage', 'KnowledgeGraphPage', 'WorkflowsPage',
  'AnnouncementsPage', 'UpdatesPage', 'SettingsPanel', 'CommandTerminalLayer', 'SearchPalette', 'WelcomeChecklistDialog',
];

type Drawn = ReactElement<Record<string, unknown>>;
export const elements = (node: unknown): Drawn[] => {
  if (Array.isArray(node)) return node.flatMap(elements);
  if (typeof node !== 'object' || node === null || !('props' in node)) return [];
  const element = node as Drawn;
  return [element, ...elements(element.props.children)];
};
// The bundler puts a number behind a name that is there twice.
const nameOf = ({ type }: Drawn): string => (typeof type === 'function' ? type.name.replace(/\d+$/, '') : '');

const look = (layout: Mounted<object, unknown>) => {
  const drawn = elements(layout.result());
  const { settingsOpen, projectSettingsPath, onboardingChecklistOpen, walkthroughStep, onboardingStepsCompleted } = useConfigStore.getState();
  const sidebar = drawn.find(({ props }) => props['data-testid'] === 'sidebar-area');
  const panel = drawn.find((element) => nameOf(element) === 'TerminalPanel');
  return {
    open: [
      ['stats', useUsageDashboardStore.getState().statsOpen], ['monitor', useMonitorStore.getState().monitorOpen], ['graph', useKnowledgeGraphStore.getState().graphOpen],
      ['workflows', useWorkflowsPageStore.getState().pageOpen], ['news', useAnnouncementsStore.getState().pageOpen], ['updates', useUpdaterStore.getState().pageOpen],
      ['settings', settingsOpen], ['checklist', onboardingChecklistOpen], ['command bar', useSessionStore.getState().commandBarVisible],
    ].filter(([, isOpen]) => isOpen).map(([name]) => name),
    shown: drawn.map(nameOf).filter((name) => PARTS.includes(name)),
    settingsOf: projectSettingsPath,
    step: walkthroughStep,
    done: onboardingStepsCompleted,
    newTasks: useBoardStore.getState().newTaskRequestNonce,
    sidebar: sidebar?.props['data-open'],
    panel: panel && { collapsed: panel.props.collapsed, showContent: panel.props.showContent },
  };
};

const ANSWERED = 'waitForCommandTerminalRestore';
/** The main process, which knows at once that the terminals of the last run are back. */
const answersAtOnce = () => {
  const { electronAPI } = globalThis as unknown as { electronAPI: Record<string, Record<string, unknown>> };
  const sessions = new Proxy(electronAPI.sessions, { get: (group, name) => (name === ANSWERED ? () => Promise.resolve(true) : group[String(name)]) });
  replaceGlobals({ electronAPI: new Proxy(electronAPI, { get: (api, name) => (name === 'sessions' ? sessions : api[String(name)]) }) });
};

// What the port asks of what is around it, by the names of the main process. The rest is asked by other crates.
const HEARD = ['popOut.focus', 'config.set'];
type Line = [string, ...unknown[]];
const heard = ([kind, name, ...given]: Line): Line[] => {
  if (kind !== 'call') return [[kind, ...(name === undefined ? [] : [name]), ...given]];
  if (!HEARD.includes(name as string)) return [];
  return [[name as string, given[0]]];
};

const openWindow = (taskId: string) => { useWindowStore.getState().openWindow({ anchor: taskId, title: taskId }); };

/** Whether the form of a new task is on the page. */
const formIn = (): { isOpen: boolean } => {
  const form = { isOpen: false };
  const { querySelector } = page;
  page.querySelector = (selector: string) => (form.isOpen && selector === '[data-testid="new-task-dialog"]' ? {} : null);
  endings.push(() => { page.querySelector = querySelector; });
  return form;
};

const scene = async (state: LayoutState, steps: Step[]): Promise<unknown[]> => {
  const lines = await play([['start'], ...steps].flatMap((step): Step[] => [step as Step, ['look']]), ({ note, send }) => {
    // Nothing here has the keyboard, and the originals ask what has.
    replaceGlobals({ Element: class {}, HTMLElement: class {} });
    startOver();
    useAnswers.setState(useAnswers.getInitialState(), true);
    useWindowStore.setState(useWindowStore.getInitialState(), true);
    answersAtOnce();
    fill(state);
    const form = formIn();
    // Where a step to another terminal ends.
    useSessionStore.setState({
      selectActiveSession: (sessionId) => note('selects', sessionId),
      setDetailTaskId: (taskId) => note('opens', taskId),
    });
    let layout: Mounted<object, unknown>;
    /** Calls what the layout gave this part of another crate. */
    const tell = (part: string, handler: string, ...values: unknown[]) => {
      const drawn = elements(layout.result()).find((element) => nameOf(element) === part);
      (drawn?.props[handler] as (...values: unknown[]) => void)(...values);
    };
    return {
      start: () => { layout = mount(AppLayout, {}); },
      look: () => note('look', look(layout)),
      fill,
      answers: (given: object) => useAnswers.setState(given),
      press: (letter: string, shiftKey = true) => send('keydown', {
        key: shiftKey ? letter : letter.toLowerCase(), code: `Key${letter}`, ctrlKey: true, metaKey: false, altKey: false, shiftKey, repeat: false,
      }),
      tab: () => send('keydown', { key: 'Tab', code: 'Tab', ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, repeat: false }),
      form: (isOpen: boolean) => { form.isOpen = isOpen; },
      // The button of the toolbar, which does what that of the rail does.
      button: () => tell('ViewToggle', 'onToggleCommandTerminal'),
      launch: (projectId: string, promptId: string) => tell('ViewToggle', 'onLaunchPrompt', projectId, promptId),
      hide: () => tell('CommandTerminalLayer', 'onHide'),
      'search closes': () => tell('SearchPalette', 'onClose'),
      find: () => note('finds', given.onPlainFindKey?.()),
      given: () => note('given', useBoardStore.getState().boardSearchFocusNonce, useSessionStore.getState().commandTerminalPromptLaunches, given.sidebar?.sidebarVisible, given.sidebar?.sidebar.width),
      window: openWindow,
      // In one moment, as when a project comes back with its windows.
      'window and fill': (taskId: string, given: LayoutState) => { openWindow(taskId); fill(given); },
      'window goes': (taskId: string) => {
        const { windows, closeWindow } = useWindowStore.getState();
        for (const { id, anchor } of Object.values(windows)) if (anchor === taskId) closeWindow(id);
      },
      // It stays in the page out of sight, as when its agent still works in its browser.
      'window parks': (taskId: string) => {
        const { windows, parkWindow } = useWindowStore.getState();
        for (const { id, anchor } of Object.values(windows)) if (anchor === taskId) parkWindow(id);
      },
    };
  }) as Line[][];
  // Each step with what was written down in it, and how it all is after it.
  return lines.flatMap((given, place) => (place % 2 === 0 ? [[...given, ...lines[place + 1]].flatMap(heard)] : []));
};

const P = project();
const OTHER = project({ id: 'project-2', name: 'Other', path: 'C:\\Users\\dev\\other' });
const running = session();
/** A board that knows the checklist already. */
const open: LayoutState = {
  project: P, projects: [P, OTHER], projectsHydrated: true, launchChecked: true, sessionsHydrated: true, swimlanes: LANES, tasks: [task()],
  sessions: [running], sessionActivity: { 'session-1': 'thinking' }, config: { onboardedProjectIds: ['project-9'] },
};
/** Two agents to step between. */
const two: LayoutState = { ...open, sessions: [running, session({ id: 'session-2', taskId: 'task-2' })], tasks: [task(), task({ id: 'task-2' })] };
/** A terminal of the Command Terminal. */
const command = session({ id: 'session-3', taskId: 'slot-1', transient: true, commandTerminalSlot: 'slot-1' });

const PAGES = ['statsOpen', 'monitorOpen', 'graphOpen', 'workflowsOpen', 'newsOpen', 'updatesOpen'] as const;
const KEYS = { statsOpen: 'U', monitorOpen: 'M', graphOpen: 'A', workflowsOpen: 'L' } as const;
const WINDOWS = { statsOpen: 'stats', monitorOpen: 'monitor', graphOpen: 'knowledge-graph', workflowsOpen: 'workflows' } as const;
const byKey = Object.keys(KEYS) as Array<keyof typeof KEYS>;

const done = (...steps: Array<keyof typeof NO_PROGRESS>) => ['answers', { progress: { ...NO_PROGRESS, ...Object.fromEntries(steps.map((step) => [step, true])) } }] as Step;
const ALL = ['defaultsChosen', 'boardShaped', 'taskCreated', 'draggedToAutoSpawnLane', 'taskDetailOpened', 'complete'] as const;

const cases: Array<[LayoutState, Step[]]> = [
  // Each page after each other one, and both at once.
  ...PAGES.map((page): [LayoutState, Step[]] => [
    { ...open, [page]: true },
    PAGES.filter((other) => other !== page).flatMap((other): Step[] => [['fill', { [other]: true }], ['fill', { [page]: true }]]),
  ]),
  ...PAGES.flatMap((page, place) => PAGES.slice(place + 1).map((other): [LayoutState, Step[]] => [
    { ...open, [page]: true, [other]: true }, [['fill', Object.fromEntries(PAGES.map((name) => [name, false]))], ['fill', { [page]: true, [other]: true }]],
  ])),
  // A page hides the Command Terminal, and the Command Terminal closes a page.
  ...PAGES.map((page): [LayoutState, Step[]] => [open, [['press', 'P'], ['fill', { [page]: true }], ['press', 'P'], ['button'], ['button'], ['button']]]),
  // A page that opens in a window of its own closes here, and its key brings the window forward.
  ...byKey.map((page): [LayoutState, Step[]] => [
    { ...open, [page]: true },
    [['fill', { poppedOut: [WINDOWS[page]] }], ['press', KEYS[page]], ['fill', { [page]: true }], ['press', KEYS[page]], ['fill', { poppedOut: [] }], ['press', KEYS[page]], ['press', KEYS[page]]],
  ]),
  // With the settings over it, the key of a page in a window of its own brings that window forward too.
  ...byKey.map((page): [LayoutState, Step[]] => [
    { ...open, poppedOut: [WINDOWS[page]] }, [['fill', { [page]: true }], ['fill', { settingsOpen: true }], ['press', KEYS[page]], ['press', KEYS[page]]],
  ]),
  // The key of each page opens it and closes it, and with the settings over it shows it again.
  ...byKey.map((page): [LayoutState, Step[]] => [
    open, [['press', KEYS[page]], ['press', KEYS[page]], ['press', KEYS[page]], ['press', 'S'], ['press', KEYS[page]], ['press', 'S'], ['fill', { [page]: false }], ['press', KEYS[page]]],
  ]),
  // The other keys, with a project, without one and on the backlog.
  [open, [['press', 'S'], ['press', 'S'], ['press', 'E'], ['press', 'E'], ['press', 'N', false], ['press', 'N', false], ['press', 'P'], ['press', 'S'], ['press', 'P'], ['press', 'P'], ['press', 'P']]],
  [{ projectsHydrated: true, launchChecked: true, projects: [P] }, [['press', 'S'], ['press', 'S'], ['press', 'N', false], ['press', 'E'], ['press', 'J'], ['press', 'P'], ['press', 'U'], ['press', 'A']]],
  [{ ...open, activeView: 'backlog' }, [['press', 'N', false], ['press', 'J'], ['wait', 300], ['fill', { activeView: 'board' }], ['press', 'N', false], ['fill', { project: null }], ['press', 'N', false]]],
  [open, [['button'], ['button'], ['press', 'S'], ['button'], ['press', 'S'], ['button'], ['fill', { project: OTHER }], ['button'], ['fill', { project: null }]]],
  [{ ...open, poppedOut: ['command-terminal:project-1'] }, [['press', 'P'], ['fill', { poppedOut: [] }], ['press', 'P'], ['fill', { poppedOut: ['command-terminal:project-1'] }], ['button']]],
  // The terminal panel: by its key, and held closed while nothing runs, while windows come back and while one has the terminal.
  [open, [['press', 'J'], ['wait', 100], ['wait', 150], ['press', 'J'], ['wait', 300], ['press', 'J'], ['press', 'J'], ['wait', 300]]],
  [open, [['fill', { sessions: [] }], ['wait', 300], ['press', 'J'], ['fill', { sessions: [running] }], ['wait', 300], ['fill', { pendingDetailWindowsProjectId: 'project-1' }], ['wait', 300], ['press', 'J'], ['fill', { pendingDetailWindowsProjectId: null }], ['wait', 300]]],
  [open, [['fill', { project: OTHER }], ['wait', 300], ['fill', { project: P, sessionsHydrated: false }], ['wait', 300], ['fill', { config: { terminalPanelVisible: false, statusBarVisible: false } }], ['press', 'J'], ['fill', { config: { terminalPanelVisible: true } }], ['wait', 300]]],
  // The first project of all opens the checklist once.
  [{ ...open, config: { onboardedProjectIds: [] } }, [['fill', { checklistOpen: false }], ['fill', { project: OTHER }], ['fill', { checklistOpen: false }], ['fill', { project: P }], ['fill', { config: { onboardedProjectIds: ['project-1'] } }]]],
  [{}, [['fill', { projectsHydrated: true, launchChecked: true }], ['fill', { project: P, projects: [P] }], ['fill', { config: { onboardedProjectIds: [] } }], ['fill', { checklistOpen: false }], done(...ALL), ['fill', { project: OTHER }]]],
  // A window of a task that opens counts once, and one that was open when its project came does not.
  [open, [['window', 'task-1'], ['window', 'task-2'], ['window goes', 'task-1'], ['window goes', 'task-2'], ['window', 'task-1'], ['fill', { project: OTHER }], ['window goes', 'task-1'], ['window', 'task-3']]],
  [{ ...open, project: null }, [['window', 'task-1'], ['fill', { project: P }], ['window goes', 'task-1'], ['fill', { project: null }], ['window', 'task-1']]],
  [open, [['window and fill', 'task-1', { project: OTHER }], ['window goes', 'task-1'], ['window', 'task-1']]],
  // The walkthrough: a step that is done leads to the next one, and what was open and closed again leads back to the list.
  [open, [['fill', { walkthroughStep: 'defaultsChosen' }], ['fill', { settingsOpen: true }], done('defaultsChosen'), ['fill', { settingsOpen: false }], ['fill', { boardManagerOpen: true }], ['fill', { boardManagerOpen: false }], ['fill', { checklistOpen: false }]]],
  [open, [['fill', { walkthroughStep: 'taskDetailOpened' }], ['window', 'task-1'], done('taskDetailOpened'), ['window goes', 'task-1'], done(...ALL)]],
  [open, [['fill', { walkthroughStep: 'taskDetailOpened' }], ['window', 'task-1'], ['window goes', 'task-1']]],
  [open, [['fill', { walkthroughStep: 'draggedToAutoSpawnLane' }], ['fill', { settingsOpen: true }], ['fill', { settingsOpen: false }], ['window', 'task-1'], ['window goes', 'task-1'], done('draggedToAutoSpawnLane'), done('draggedToAutoSpawnLane', 'taskDetailOpened')]],
  [open, [done('defaultsChosen', 'boardShaped', 'taskCreated', 'draggedToAutoSpawnLane'), ['fill', { walkthroughStep: 'taskCreated' }], ['window', 'task-1'], done(...ALL)]],
  [open, [['fill', { walkthroughStep: 'boardShaped' }], ['fill', { boardManagerOpen: true }], ['fill', { walkthroughStep: 'defaultsChosen' }], ['fill', { boardManagerOpen: false }], ['fill', { settingsOpen: true }], ['fill', { walkthroughStep: null }], ['fill', { settingsOpen: false }]]],
  [open, [['fill', { walkthroughStep: 'boardShaped', checklistOpen: true }], ['fill', { boardManagerOpen: true }], ['fill', { boardManagerOpen: false }], done('boardShaped'), ['fill', { checklistOpen: false }]]],
  // What another step had open does not lead back to the list.
  [open, [['fill', { walkthroughStep: 'defaultsChosen' }], ['fill', { settingsOpen: true }], ['fill', { walkthroughStep: 'draggedToAutoSpawnLane' }], ['fill', { settingsOpen: false }]]],
  // The form of a new task, which the layout looks for in every frame of a step.
  [open, [['fill', { walkthroughStep: 'taskCreated' }], ['form', true], ['wait', 40], ['form', false], ['wait', 40]]],
  [open, [['fill', { walkthroughStep: 'taskCreated' }], ['form', true], ['wait', 40], done('taskCreated'), ['form', false], ['wait', 40]]],
  [open, [['form', true], ['wait', 40], ['fill', { walkthroughStep: 'taskDetailOpened' }], ['wait', 40], ['form', false], ['wait', 40]]],
  // After the walkthrough it keeps what it saw last.
  [open, [['fill', { walkthroughStep: 'taskCreated' }], ['form', true], ['wait', 40], ['fill', { walkthroughStep: null }], ['form', false], ['wait', 40], ['fill', { walkthroughStep: 'taskCreated' }], ['wait', 40]]],
  // The key that steps to the next terminal: with the panel open, closed, held closed and hidden.
  [two, [['tab'], ['wait', 40], ['press', 'J'], ['wait', 300], ['tab'], ['wait', 300], ['tab'], ['wait', 40]]],
  [two, [['fill', { pendingDetailWindowsProjectId: 'project-1' }], ['wait', 300], ['tab'], ['wait', 40], ['fill', { pendingDetailWindowsProjectId: null }], ['wait', 300], ['tab'], ['wait', 40]]],
  [{ ...two, config: { ...two.config, terminalPanelVisible: false } }, [['tab'], ['wait', 40]]],
  // It does nothing under a page, closes the Command Terminal, and opens it for a terminal of its own.
  ...PAGES.map((page): [LayoutState, Step[]] => [{ ...two, [page]: true }, [['tab'], ['wait', 40], ['fill', { [page]: false }], ['tab'], ['wait', 40]]]),
  [two, [['press', 'P'], ['tab'], ['wait', 40]]],
  [{ ...open, sessions: [command] }, [['tab'], ['wait', 40]]],
  // What the layout gives other parts: the key to find on the board, a picked prompt, and how they close.
  [open, [['find'], ['given'], ['fill', { activeView: 'backlog' }], ['find'], ['given'], ['fill', { config: { sidebarVisible: false, sidebar: { width: 311 } } }], ['given']]],
  [open, [['launch', 'project-1', 'prompt-1'], ['wait', 300], ['given'], ['hide'], ['wait', 300], ['launch', 'project-2', 'prompt-2'], ['wait', 300], ['given'], ['press', 'P'], ['hide']]],
  [{ ...open, poppedOut: ['command-terminal:project-1'] }, [['launch', 'project-1', 'prompt-1'], ['wait', 300], ['given']]],
  [open, [['answers', { searchOpen: true }], ['search closes']]],
  // A window that is parked counts as closed, and one that comes back is not a new one.
  [open, [['fill', { walkthroughStep: 'taskDetailOpened' }], ['window', 'task-1'], ['window parks', 'task-1'], ['window goes', 'task-1']]],
  [two, [['window', 'task-1'], ['window', 'task-2'], ['window parks', 'task-1'], ['window parks', 'task-2'], ['window', 'task-1'], ['fill', { project: OTHER }]]],
  // The search over all projects.
  [open, [['answers', { searchOpen: true }], ['fill', { statsOpen: true }], ['answers', { searchOpen: false }]]],
];

export default {
  'layout-effects': { call: scene, inputs: cases, now: NOW },
};

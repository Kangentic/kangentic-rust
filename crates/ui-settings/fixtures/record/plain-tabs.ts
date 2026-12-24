// The tabs that show what the settings say and nothing else. Each is drawn as it starts, with everything the other way
// around, and with what an older or a newer version may have written.
import { OPEN, PROJECTS, type TabState } from './state';

const flipped = {
  columnWidth: 'fill', shrinkEmptyColumns: true, terminalPanelVisible: false, statusBarVisible: false, skipBoardConfigConfirm: true,
  cardDensity: 'comfortable', cardPreview: 'description', showTaskNumbers: false, showTaskPriority: false, showTaskLabels: false,
  showTaskArtifacts: false, showTaskIssues: false, showTaskPullRequests: false,
  contextBar: {
    showShell: false, showVersion: false, showElapsed: true, showCost: true, showToolCalls: false,
    showAgentActive: true, showTokens: false, showContextFraction: false, showProgressBar: false, showRateLimits: false,
  },
  diffViewMode: 'inline', diffDefaultScope: 'branch', diffIgnoreWhitespace: true, diffCollapseUnchanged: false, diffWrapLines: false,
  diffUseInlineWhenNarrow: false, diffFileSort: 'ext', diffFlatList: true,
  autoUpdate: false, autoFocusIdleSession: true, agent: { autoResumeSessionsOnRestart: false }, stopLeftoverProcesses: false,
  windowLightDismiss: 'all', restoreWindowPosition: false, linkClickTarget: 'kangentic',
  browserAutomation: { enabled: true, allowInteraction: false, allowNavigation: false, restrictNavigationToLocalhost: true, allowEval: true },
};
/** The third of what has three, and a scope that is not offered any more. */
const between = {
  columnWidth: 'narrow', cardDensity: 'compact', cardPreview: 'agent-messages', diffDefaultScope: 'staged', diffFileSort: 'size',
  windowLightDismiss: 'focused', browserAutomation: { restrictNavigationToLocalhost: true },
};
const unknown = {
  columnWidth: 'enormous', cardDensity: 'roomy', cardPreview: 'poem', diffViewMode: 'stacked', diffDefaultScope: 'planet', diffFileSort: 'age',
  windowLightDismiss: 'sometimes', linkClickTarget: 'elsewhere',
};
const TABS = ['board', 'task', 'changes', 'behavior', 'browserAutomation'];

export const plainTabs: [string, TabState][] = [
  ...TABS.flatMap((tab): [string, TabState][] => [{}, flipped, between, unknown].map((global) => [tab, { global }])),
  ['browserAutomation', { global: { browserAutomation: { enabled: false } } }],
  ['developer', {}],
  ['developer', { global: { developer: { activityDebugOverlay: true, persistConsoleLogs: true, recordIpcTraffic: true }, hotkeyOverrides: { 'debug.toggleOverlay': 'Mod+Alt+ArrowUp' } } }],
  ['developer', { global: { hotkeyOverrides: { 'debug.toggleOverlay': '' } } }],
  ['general', {}],
  ['general', OPEN],
  ['general', { ...OPEN, settingsPath: PROJECTS[1].path }],
  ['general', { ...OPEN, settingsPath: 'C:\\Users\\dev\\gone' }],
  ['browser', OPEN],
  ['browser', { ...OPEN, overrides: { browser: { defaultUrl: 'http://localhost:3000/<b>"x"' } } }],
  ['browser', { ...OPEN, global: { browser: { defaultUrl: 'http://localhost:1' } }, overrides: { browser: { enabled: true } } }],
  ['browser', { ...OPEN, overrides: { browser: { enabled: false, defaultUrl: 'http://localhost:3000' } } }],
];

/** Scenarios for the settings, the toasts and the accounts. */
import type { Data, Part, Scenario, Step } from './stage';
import { main } from './window';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { useToastStore, type ToastInput, type ToastPatch } from '../../../../../../src/renderer/stores/toast-store';
import { accountNameFor, artifactAccountNameFor, useAccountsStore } from '../../../../../../src/renderer/stores/accounts-store';

/** A toast as a scenario writes it: a callback is `true`, and says in the log that it ran. */
function withCallbacks(toast: Data): Data {
  const callbacks: Data = {};
  if (toast.action) callbacks.action = { ...(toast.action as Data), onClick: () => main.note('clicked', (toast.action as Data).label) };
  if (toast.onOpen) callbacks.onOpen = () => main.note('opened', toast.title ?? null);
  if (toast.onDismiss) callbacks.onDismiss = () => main.note('dismissed', toast.title ?? null);
  return { ...toast, ...callbacks };
}

const settings = () => useConfigStore.getState();
const toasts = () => useToastStore.getState();
export const settingsStores: Record<string, Part> = {
  config: {
    store: useConfigStore,
    differences: ['config', 'globalConfig'],
    actions: {
      setSystemPrefersDark: ((dark: boolean) => { useConfigStore.setState({ systemPrefersDark: dark }); }) as never,
      /** Adds shortcuts to those the file holds. */
      addHotkeys: ((hotkeys: Record<string, string>, target?: string) => settings().updateProjectOverride((current) => ({ hotkeyOverrides: { ...current.hotkeyOverrides, ...hotkeys } }), target)) as never,
    },
  },
  toasts: {
    store: useToastStore,
    rows: { toasts: 'id' },
    actions: {
      add: ((toast: Data) => toasts().addToast(withCallbacks(toast) as unknown as ToastInput)) as never,
      update: ((id: string, patch: Data) => toasts().updateToast(id, withCallbacks(patch) as ToastPatch)) as never,
      click: ((id: string) => {
        const toast = toasts().toasts.find((candidate) => candidate.id === id);
        toast?.action?.onClick();
        toast?.onOpen?.();
        toast?.onDismiss?.();
      }) as never,
    },
  },
  accounts: {
    store: useAccountsStore,
    actions: { nameFor: accountNameFor as never, artifactNameFor: artifactAccountNameFor as never },
  },
};

const layout = (focusedTaskId: string) => ({ version: 1, windows: [], tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 0.5 }, focusedTaskId });
const place = (x: number) => ({ x, y: 0.1, w: 0.5, h: 0.5, maximized: false });
const agent = (name: string) => ({ name, displayName: name, found: true, path: `/bin/${name}`, version: '1.0.0', permissions: [], defaultPermission: 'acceptEdits' });
const saved = { persisted: true };
const update = (patch: Data): Step => ({ do: 'config.updateConfig', with: [patch] });

const config: Scenario[] = [
  {
    about: 'the settings load, and then this window owns its layouts',
    steps: [
      { do: 'config.saveWorkspaceForProject', with: ['project-1', layout('early')] },
      { do: 'config.loadConfig' },
      { settings: { theme: 'sand', workspaceByProject: { 'project-1': layout('from the file') }, commandTerminalPanel: place(0.2) }, global: { workspaceByProject: { 'project-2': layout('global') }, commandTerminalPanel: place(0.3), commandTerminalPanelByShape: { one: place(0.4) } } },
      { do: 'config.saveWorkspaceForProject', with: ['project-1', layout('task-1')] },
      { do: 'config.flushWorkspaceForProject', with: ['project-2', layout('task-2')] },
      { do: 'config.saveCommandTerminalWorkspace', with: [layout('terminal')] },
      { do: 'config.flushCommandTerminalWorkspace', with: [layout('terminal-2')] },
      { do: 'config.saveMonitorWorkspace', with: [layout('monitor')] },
      { do: 'config.flushMonitorWorkspace', with: [layout('monitor-2')] },
      { do: 'config.loadConfig' },
      { settings: { theme: 'moon', workspaceByProject: { 'project-1': layout('old') }, monitorWorkspace: layout('monitor-file') }, global: {} },
      { do: 'config.loadConfig' },
      { fail: 'config.getGlobal' },
      { fail: 'config.get' },
    ],
  },
  {
    about: 'the Command Terminal keeps its place, its rail and its project',
    steps: [
      { do: 'config.saveCommandTerminalPanelPlaces', with: [{ grid: place(0.1) }] },
      { do: 'config.saveCommandTerminalPanelPlaces', with: [{ one: place(0.2), grid: place(0.3) }] },
      { do: 'config.saveCommandTerminalRail', with: [{ width: 280, collapsed: true }] },
      { do: 'config.adoptCommandTerminalRail', with: [{ width: 320, collapsed: false }] },
      { do: 'config.saveCommandTerminalOpenProject', with: ['project-1'] },
      { do: 'config.saveCommandTerminalOpenProject', with: [null] },
    ],
  },
  {
    about: 'a change is saved, then read back',
    steps: [
      update({ theme: 'forest' }),
      { answer: 'config.set', value: saved },
      { settings: { theme: 'forest' } },
      update({ agent: { maxConcurrentSessions: 2 } }),
      { answer: 'config.set', value: { persisted: false } },
      { settings: { agent: { maxConcurrentSessions: 2 } } },
      { answer: 'agents.list', value: [agent('claude')] },
      update({ discoveredModelsByAgent: {} }),
      { answer: 'config.set', value: saved },
      { settings: {} },
      { fail: 'agents.list' },
      update({ agent: null }),
      { answer: 'config.set', value: saved },
      { settings: {} },
      update({ theme: 'sky' }),
      { fail: 'config.set', message: 'disk full' },
      update({ theme: 'sky' }),
      { answer: 'config.set', value: saved },
      { fail: 'config.get', message: 'closed' },
      { do: 'config.saveDesignGuide', with: [{ opened: [], changes: [] }] },
      { answer: 'localArtifacts.saveDesignGuide', value: { persisted: false } },
      { settings: { theme: 'mint' } },
      { do: 'config.saveDesignGuide', with: [{ opened: [], changes: [] }] },
      { fail: 'localArtifacts.saveDesignGuide', message: 'closed' },
    ],
  },
  {
    about: 'the first steps of a project',
    settings: { onboardedProjectIds: ['project-0', 'project-1'] },
    steps: [
      { do: 'config.markProjectOnboarded', with: ['project-1'] },
      { do: 'config.markProjectOnboarded', with: ['project-2'] },
      { fail: 'config.set', message: 'closed' },
      { do: 'config.captureOnboardingBaseline', with: ['project-1', { defaultAgent: 'claude', defaultModel: null, defaultEffort: null, permissionMode: 'acceptEdits', swimlaneSignature: 'a|b' }] },
      { answer: 'config.set', value: saved },
      { settings: { onboardedProjectIds: ['project-0', 'project-1'], onboardingBaseline: { 'project-1': { defaultAgent: 'claude', defaultModel: null, defaultEffort: null, permissionMode: 'acceptEdits', swimlaneSignature: 'a|b' } } } },
      { do: 'config.captureOnboardingBaseline', with: ['project-1', { defaultAgent: 'codex', defaultModel: null, defaultEffort: null, permissionMode: 'plan', swimlaneSignature: 'c' }] },
      // Another project keeps its own beside it, and starting the first one over leaves it alone.
      { do: 'config.captureOnboardingBaseline', with: ['project-2', { defaultAgent: 'codex', defaultModel: null, defaultEffort: null, permissionMode: 'plan', swimlaneSignature: 'd' }] },
      { answer: 'config.set', value: saved },
      { settings: { onboardedProjectIds: ['project-0', 'project-1'], onboardingBaseline: {
        'project-1': { defaultAgent: 'claude', defaultModel: null, defaultEffort: null, permissionMode: 'acceptEdits', swimlaneSignature: 'a|b' },
        'project-2': { defaultAgent: 'codex', defaultModel: null, defaultEffort: null, permissionMode: 'plan', swimlaneSignature: 'd' },
      } } },
      { do: 'config.setOnboardingChecklistOpen', with: [true] },
      { do: 'config.setWalkthroughStep', with: ['boardShaped'] },
      { do: 'config.markOnboardingStepCompleted', with: ['project-1', 'boardShaped'] },
      { do: 'config.markOnboardingStepCompleted', with: ['project-1', 'boardShaped'] },
      { do: 'config.markOnboardingStepCompleted', with: ['project-1', 'taskCreated'] },
      { do: 'config.markOnboardingStepCompleted', with: ['project-2', 'taskCreated'] },
      { do: 'config.resetOnboarding', with: ['project-1'] },
      { answer: 'config.set', value: saved },
      { settings: { onboardedProjectIds: ['project-0'] } },
      { do: 'config.resetOnboarding', with: ['not there'] },
      { fail: 'config.set', message: 'closed' },
    ],
  },
  {
    about: 'the first steps with nothing saved',
    steps: [
      { do: 'config.markProjectOnboarded', with: ['project-1'] },
      { do: 'config.resetOnboarding', with: ['project-1'] },
    ],
  },
  {
    about: 'columns fold and open',
    steps: [
      { do: 'config.setColumnCollapsed', with: ['project-1', 'lane-1', false] },
      { do: 'config.setColumnCollapsed', with: ['project-1', 'lane-1', true] },
      { do: 'config.setColumnCollapsed', with: ['project-1', 'lane-1', true] },
      { do: 'config.setColumnCollapsed', with: ['project-1', 'lane-2', true] },
      { do: 'config.setColumnCollapsed', with: ['project-2', 'lane-1', true] },
      { do: 'config.setColumnCollapsed', with: ['project-1', 'lane-1', false] },
      { do: 'config.setColumnCollapsed', with: ['project-1', 'lane-2', false] },
    ],
  },
  {
    about: 'the app finds out what is installed',
    steps: [
      { do: 'config.loadAppVersion' },
      { answer: 'app.getVersion', value: '0.74.0' },
      { do: 'config.loadAppVersion' },
      { fail: 'app.getVersion' },
      { do: 'config.detectGit' },
      { answer: 'git.detect', value: { found: true, path: '/usr/bin/git', version: '2.50.0', meetsMinimum: true } },
      { do: 'config.detectGit', with: [true] },
      { fail: 'git.detect', message: 'gone' },
      { do: 'config.loadAgentList' },
      { answer: 'agents.list', value: [agent('claude'), agent('codex')] },
      { do: 'config.loadAgentList', with: [true] },
      { fail: 'agents.list', message: 'gone' },
    ],
  },
  {
    about: 'models that agents ran are remembered',
    settings: { discoveredModelsByAgent: { claude: ['claude-opus-5', 'Éclair-1'] }, discoveredContextWindowsByAgent: { claude: { 'claude-opus-5': 200000 } } },
    steps: [
      { do: 'config.rememberDiscoveredModel', with: ['', 'claude-opus-5'] },
      { do: 'config.rememberDiscoveredModel', with: ['claude', ''] },
      { do: 'config.rememberDiscoveredModel', with: ['claude', 'not a model'] },
      { do: 'config.rememberDiscoveredModel', with: ['claude', 'claude-opus-5'] },
      { do: 'config.rememberDiscoveredModel', with: ['claude', 'Echo-2'] },
      { fail: 'config.set', message: 'closed' },
      { do: 'config.rememberDiscoveredModel', with: ['codex', 'gpt-5.2-codex'] },
      { do: 'config.rememberModelContextWindow', with: ['', 'claude-opus-5', 1] },
      { do: 'config.rememberModelContextWindow', with: ['claude', '', 1] },
      { do: 'config.rememberModelContextWindow', with: ['claude', 'claude-opus-5', 0] },
      { do: 'config.rememberModelContextWindow', with: ['claude', 'claude-opus-5', -1] },
      { do: 'config.rememberModelContextWindow', with: ['claude', 'claude-opus-5', 200000] },
      { do: 'config.rememberModelContextWindow', with: ['claude', 'claude-opus-5[1m]', 1000000] },
      { do: 'config.rememberModelContextWindow', with: ['codex', 'gpt-5.2-codex', 400000] },
    ],
  },
  {
    about: 'the models are read again at most once a minute',
    steps: [
      { do: 'config.rescanModels' },
      { do: 'config.rescanModels' },
      { answer: 'agents.list', value: [agent('claude')] },
      { wait: 59999 },
      { do: 'config.rescanModels' },
      { wait: 1 },
      { do: 'config.rescanModels' },
      { fail: 'agents.list', message: 'gone' },
      { do: 'config.rescanModels' },
      { wait: 60000 },
      { do: 'config.rescanModels' },
    ],
  },
  {
    about: 'the settings panel opens on a project and closes',
    steps: [
      { do: 'config.leaveSettings' },
      { do: 'config.setSettingsOpen', with: [true] },
      { do: 'config.setLastSettingsTab', with: ['agent'] },
      { do: 'config.leaveSettings' },
      { settings: { theme: 'ember' } },
      { do: 'config.loadProjectOverrides' },
      { do: 'config.openProjectSettings', with: ['/work/one', 'One', 'git'] },
      { answer: 'config.getProjectOverridesByPath', value: { git: { defaultBaseBranch: 'develop' } } },
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { fail: 'config.getProjectOverridesByPath' },
      { do: 'config.openProjectSettings', with: ['/work/two', 'Two', ''] },
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sky' } },
      { do: 'config.loadProjectOverrides' },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'mint' }, nth: 1 },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'late' } },
      { do: 'config.loadProjectOverrides' },
      { answer: 'config.getProjectOverridesByPath', value: null },
      { do: 'config.clearProjectSettingsTarget' },
      { do: 'config.setSettingsOpen', with: [false] },
      { fail: 'config.get' },
    ],
  },
  {
    about: 'settings of the project on screen change one after the other',
    settings: { theme: 'clay' },
    steps: [
      { do: 'config.updateProjectOverride', with: [{ theme: 'sky' }] },
      { do: 'config.updateProjectOverride', with: [{ theme: 'sky' }, ''] },
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { do: 'config.updateProjectOverride', with: [{ theme: 'sky' }] },
      { do: 'config.updateProjectOverride', with: [{ agent: { cliPaths: { claude: '/bin/claude' } } }] },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'too late' } },
      { answer: 'config.setProjectOverridesByPath', value: { persisted: false } },
      { answer: 'agents.list', value: [agent('claude')] },
      { do: 'config.updateProjectOverride', with: [{ git: { defaultBaseBranch: 'develop' } }] },
      { do: 'config.updateProjectOverride', with: [{ theme: 'moon' }] },
      { do: 'config.setSettingsOpen', with: [false] },
      { fail: 'config.setProjectOverridesByPath', message: 'read only' },
      { answer: 'config.setProjectOverridesByPath', value: saved },
    ],
  },
  {
    about: 'settings of a project change by its path, and from what the file holds',
    steps: [
      { do: 'config.updateProjectOverride', with: [{ theme: 'sky' }, '/work/two'] },
      { answer: 'config.getProjectOverridesByPath', value: null },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { do: 'config.addHotkeys', with: [{ 'board.search': 'Mod+K' }] },
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sand' } },
      { do: 'config.updateProjectOverride', with: [{ theme: 'mint' }, '/work/one'] },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { do: 'config.addHotkeys', with: [{ 'board.search': 'Mod+K' }] },
      { answer: 'config.getProjectOverridesByPath', value: { hotkeyOverrides: { 'task.new': 'Mod+N' } } },
      { answer: 'config.setProjectOverridesByPath', value: { persisted: false } },
      { do: 'config.addHotkeys', with: [{ 'board.search': 'Mod+K' }] },
      { answer: 'config.getProjectOverridesByPath', value: { hotkeyOverrides: { 'task.new': 'Mod+N' } } },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { do: 'config.addHotkeys', with: [{ 'board.search': 'Mod+J' }, '/work/three'] },
      { answer: 'config.getProjectOverridesByPath', value: null },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { do: 'config.addHotkeys', with: [{ 'board.search': 'Mod+J' }] },
      { do: 'config.openProjectSettings', with: ['/work/two', 'Two'] },
      { fail: 'config.getProjectOverridesByPath', message: 'gone' },
    ],
  },
  {
    about: 'the theme follows the pointer, the pick and the system',
    steps: [
      { do: 'config.setThemePreview', with: ['sand'] },
      { do: 'config.setThemePreview', with: ['sand'] },
      update({ theme: 'sand' }),
      { answer: 'config.set', value: saved },
      { settings: { theme: 'sand' } },
      { do: 'config.setThemePreview', with: ['dark'] },
      { do: 'config.setThemePreview', with: [null] },
      { do: 'config.loadConfig' },
      { settings: { theme: 'sand', themeFollowsSystem: true, themeDark: 'moon', themeLight: 'forest', animationsEnabled: false } },
      { do: 'config.setSystemPrefersDark', with: [true] },
      { do: 'config.setThemePreview', with: ['mint'] },
      { do: 'config.setSystemPrefersDark', with: [false] },
      { do: 'config.loadConfig' },
      { settings: { animationsEnabled: true, theme: 'rust' } },
      { do: 'config.setThemePreview', with: [null] },
    ],
  },
  {
    about: 'a setting of a project that is not on screen',
    steps: [
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sand' } },
      { do: 'config.updateProjectOverride', with: [{ theme: 'mint' }, '/work/four'] },
      { answer: 'config.getProjectOverridesByPath', value: { git: { defaultBaseBranch: 'develop' } } },
      { answer: 'config.setProjectOverridesByPath', value: saved },
    ],
  },
  {
    about: 'another project comes on screen while two changes wait',
    steps: [
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sand' } },
      { do: 'config.updateProjectOverride', with: [{ theme: 'mint' }] },
      { do: 'config.updateProjectOverride', with: [{ git: { defaultBaseBranch: 'develop' } }] },
      { do: 'config.openProjectSettings', with: ['/work/two', 'Two'] },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { answer: 'config.setProjectOverridesByPath', value: saved },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'moon' } },
    ],
  },
  {
    about: 'the project leaves the screen while its settings are read',
    steps: [
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { do: 'config.clearProjectSettingsTarget' },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sand' } },
    ],
  },
  {
    about: 'a setting changes by path while the settings of that project are read',
    steps: [
      { do: 'config.openProjectSettings', with: ['/work/one', 'One'] },
      { do: 'config.updateProjectOverride', with: [{ theme: 'mint' }, '/work/one'] },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sand', git: { defaultBaseBranch: 'develop' } } },
      { answer: 'config.getProjectOverridesByPath', value: { theme: 'sand', git: { defaultBaseBranch: 'develop' } } },
      { answer: 'config.setProjectOverridesByPath', value: saved },
    ],
  },
];

const toastTexts = (title: string) => ({ title, message: `${title} happened.` });
const toastScenarios: Scenario[] = [
  {
    about: 'toasts of each kind',
    settings: { notifications: { toasts: { durationSeconds: 2.5, maxCount: 10 } } },
    steps: [
      { do: 'toasts.add', with: [toastTexts('Plain')] },
      { do: 'toasts.add', with: [{ ...toastTexts('Whole'), titleTag: 'Beta', variant: 'error', durationMs: 0, since: '2026-05-01T07:59:00.000Z', onOpen: true, reported: true }] },
      { do: 'toasts.add', with: [{ ...toastTexts('Stays'), persistent: true, variant: 'warning', action: { label: 'Retry', icon: 'retry' }, onOpen: true, onDismiss: true, reported: false }] },
      { do: 'toasts.add', with: [{ ...toastTexts('Bare'), persistent: true, variant: 'success' }] },
      { do: 'toasts.click', with: ['id-2'] },
      { do: 'toasts.click', with: ['id-3'] },
      { do: 'toasts.update', with: ['id-1', { message: 'Größer 🎉' }] },
      { do: 'toasts.update', with: ['id-1', { title: 'New', variant: 'error', since: 'now', action: { label: 'Go' }, onOpen: true, reported: true }] },
      { do: 'toasts.update', with: ['id-1', {}] },
      { do: 'toasts.update', with: ['missing', { message: 'x' }] },
      { do: 'toasts.dismissToast', with: ['id-2'] },
      { do: 'toasts.dismissToast', with: ['id-2'] },
    ],
  },
  {
    about: 'the countdown is held and goes on',
    steps: [
      { do: 'toasts.add', with: [toastTexts('Plain')] },
      { do: 'toasts.add', with: [{ ...toastTexts('Stays'), persistent: true }] },
      { do: 'toasts.releaseCountdown', with: ['id-1', 1777622401000] },
      { do: 'toasts.holdCountdown', with: ['id-1', 1777622401000] },
      { do: 'toasts.holdCountdown', with: ['id-1', 1777622402000] },
      { do: 'toasts.releaseCountdown', with: ['id-1', 1777622403000] },
      { do: 'toasts.holdCountdown', with: ['id-1', 1777622999000] },
      { do: 'toasts.holdCountdown', with: ['id-2', 1777622401000] },
      { do: 'toasts.releaseCountdown', with: ['id-2', 1777622401000] },
      { do: 'toasts.holdCountdown', with: ['missing', 1] },
    ],
  },
  {
    about: 'a duration of no seconds',
    settings: { notifications: { toasts: { durationSeconds: 0 } } },
    steps: [{ do: 'toasts.add', with: [toastTexts('Plain')] }, { do: 'toasts.add', with: [{ ...toastTexts('Stays'), persistent: true }] }],
  },
  ...[3, 0, 1, 2.5].map((maxCount): Scenario => ({
    about: `at most ${maxCount} toasts`,
    settings: { notifications: { toasts: { maxCount } } },
    steps: ['timed', 'stays', 'timed', 'stays', 'stays', 'stays', 'timed', 'timed'].map((kind, index) => ({ do: 'toasts.add', with: [{ ...toastTexts(`${kind} ${index}`), ...(kind === 'stays' ? { persistent: true } : {}) }] })),
  })),
];

const account = (id: string, email: string | null = `${id}@example.com`, keyFilePath: string | null = null) => ({
  id, agent: 'claude', kind: keyFilePath ? 'key-file' : 'folder', folderPath: null, keyFilePath, keyNames: [], email, orgId: null, plan: null, status: 'signed-in', position: 1,
  historyPrivate: false, lastUsage: null, lastUsageAt: null, absentWindowIds: [], refusedAt: null, refusalText: null, createdAt: '2026-01-01T00:00:00.000Z',
});
const card = (agentName: string, accounts: unknown[]) => ({ agent: agentName, kind: 'folder', accounts, activeAccountId: null, reportsUsage: true, usageWindows: [], signInIsInteractive: false, switchMovesSessions: true, overrides: [], unsupportedTarget: false });
const list = (...cards: unknown[]) => ({ cards, checked: true, removedNames: { gone: 'old@example.com' } });
const both = list(card('claude', [account('a'), account('b'), account('c')]), card('codex', [account('d')]));
const answerList: Step = { answer: 'accounts.list', value: list() };
const accounts: Scenario[] = [
  {
    about: 'an answer to an older question never wins, and one to a newer always does',
    steps: [
      { do: 'accounts.loadAccounts' },
      { do: 'accounts.loadAccounts' },
      { do: 'accounts.loadAccounts' },
      { answer: 'accounts.list', value: both, nth: 1 },
      { answer: 'accounts.list', value: list() },
      { answer: 'accounts.list', value: { ...list(), checked: false } },
      { do: 'accounts.loadAccounts' },
      { fail: 'accounts.list' },
    ],
  },
  {
    about: 'the usage is read, twice at once',
    steps: [
      { do: 'accounts.refreshUsage' },
      { do: 'accounts.refreshUsage' },
      { fail: 'accounts.refreshUsage', message: 'offline' },
      answerList,
      { answer: 'accounts.refreshUsage' },
      { fail: 'accounts.list', message: 'gone' },
    ],
  },
  {
    // One scenario, because the original numbers its sign-ins for as long as the window lives.
    about: 'a sign-in runs and ends, does not start, or was closed before it did',
    steps: [
      { do: 'accounts.startLogin', with: ['claude'] },
      { do: 'accounts.receiveLoginEnded', with: [{ loginId: 'login-1', account: null, duplicateOf: null, cancelled: false }] },
      { answer: 'accounts.startLogin', value: { ok: true, loginId: 'login-1', accountId: 'a' } },
      { do: 'accounts.receiveLoginEnded', with: [{ loginId: 'other', account: null, duplicateOf: null, cancelled: false }] },
      { do: 'accounts.receiveLoginEnded', with: [{ loginId: 'login-1', account: account('a'), duplicateOf: null, cancelled: false }] },
      { do: 'accounts.closeLogin' },
      { do: 'accounts.closeLogin' },
      { do: 'accounts.startLoginAgain', with: [account('b')] },
      { answer: 'accounts.startLogin', value: { ok: true, loginId: 'login-2', accountId: 'b' } },
      { do: 'accounts.closeLogin' },
      { fail: 'accounts.cancelLogin', message: 'gone' },
      { do: 'accounts.startLogin', with: ['claude'] },
      { answer: 'accounts.startLogin', value: { ok: false, reason: 'no-cli' } },
      { do: 'accounts.startLogin', with: ['claude'] },
      { fail: 'accounts.startLogin', message: 'gone' },
      { do: 'accounts.startLogin', with: ['claude'] },
      { do: 'accounts.closeLogin' },
      { answer: 'accounts.startLogin', value: { ok: true, loginId: 'login-3', accountId: 'a' } },
      { do: 'accounts.startLogin', with: ['claude'] },
      { do: 'accounts.startLogin', with: ['codex'] },
      { answer: 'accounts.startLogin', value: { ok: false, reason: 'failed', message: 'no' } },
      { do: 'accounts.closeLogin' },
      { do: 'accounts.startLogin', with: ['claude'] },
      { fail: 'accounts.startLogin', message: 'gone' },
    ],
  },
  {
    about: 'accounts change places',
    steps: [
      { do: 'accounts.loadAccounts' },
      { answer: 'accounts.list', value: both },
      { do: 'accounts.reorder', with: ['claude', ['c', 'missing', 'a']] },
      { answer: 'accounts.reorder' },
      answerList,
      { do: 'accounts.reorder', with: ['claude', ['a']] },
      { fail: 'accounts.reorder', message: 'gone' },
      answerList,
    ],
  },
  {
    about: 'the sessions switch to another account',
    steps: [
      { do: 'accounts.switchTo', with: ['a'] },
      { answer: 'accounts.switchTo', value: { ok: true, agent: 'claude', accountName: 'a@example.com', moved: 0, pending: 0, failed: 2 } },
      answerList,
      { do: 'accounts.switchTo', with: ['a'] },
      { fail: 'accounts.switchTo', message: 'gone' },
      { fail: 'accounts.list', message: 'gone' },
    ],
  },
  {
    about: 'an account is removed, or not',
    steps: [
      { do: 'accounts.remove', with: ['a'] },
      { answer: 'accounts.remove' },
      answerList,
      { do: 'accounts.remove', with: ['a'] },
      { fail: 'accounts.remove', message: 'Error: a session runs on it' },
      answerList,
    ],
  },
  {
    about: 'a refused plan is asked again',
    steps: [
      { do: 'accounts.checkPlan', with: ['a'] },
      { do: 'accounts.checkPlan', with: ['a'] },
      { do: 'accounts.checkPlan', with: ['b'] },
      { answer: 'accounts.checkPlan', value: { outcome: 'refused', agent: null, accountName: null } },
      answerList,
      { fail: 'accounts.checkPlan', message: 'Timed out!' },
      { do: 'accounts.checkPlan', with: ['a'] },
      { answer: 'accounts.checkPlan', value: { outcome: 'refused', agent: 'claude', accountName: 'a@example.com' } },
      answerList,
      { do: 'accounts.checkPlan', with: ['a'] },
      { answer: 'accounts.checkPlan', value: { outcome: 'answered', agent: 'claude', accountName: 'a@example.com' } },
      answerList,
      { do: 'accounts.checkPlan', with: ['a'] },
      { answer: 'accounts.checkPlan', value: { outcome: 'refused', agent: null, accountName: null } },
      answerList,
    ],
  },
  {
    about: 'an account has a name',
    steps: [
      { do: 'accounts.nameFor', with: [both.cards, null] },
      { do: 'accounts.nameFor', with: [both.cards, ''] },
      { do: 'accounts.nameFor', with: [both.cards, 'b'] },
      { do: 'accounts.nameFor', with: [both.cards, 'd'] },
      { do: 'accounts.nameFor', with: [both.cards, 'missing'] },
      { do: 'accounts.nameFor', with: [[card('claude', [account('key', null, 'C:\\keys\\work.env'), account('none', null)])], 'key'] },
      { do: 'accounts.nameFor', with: [[card('claude', [account('key', null, 'C:\\keys\\work.env'), account('none', null)])], 'none'] },
      { do: 'accounts.artifactNameFor', with: [both.cards, both.removedNames, 'd'] },
      { do: 'accounts.artifactNameFor', with: [both.cards, both.removedNames, 'gone'] },
      { do: 'accounts.artifactNameFor', with: [both.cards, both.removedNames, 'missing'] },
    ],
  },
];

export const settingsScenarios = { config, toasts: toastScenarios, accounts };

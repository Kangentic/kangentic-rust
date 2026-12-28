import type { AppLocale } from '../../../../../src/shared/i18n/locales';
import type { AppConfig, ArtifactsConfig, ArtifactsOnDone, ColumnWidth, ConfigSetResult, DesignAgentConfig, DesignGuideChange, DesignGuideChangedEvent, DesignGuideEdit, DictationConfig, LanguageInfo, LinkClickTarget, NotificationConfig, NotificationEventKey, NotificationSound, OnboardingBaseline, OnboardingStepKey, SerializedTileNode, SerializedWorkspace, WindowLightDismiss } from '../../../../../src/shared/types';

export const samples = {
  NotificationConfigDesktop: [
    { onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true },
    { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false },
  ] satisfies NonNullable<NotificationConfig['desktop']>[],
  NotificationConfigToasts: [
    { onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true, durationSeconds: 1.5, maxCount: 1.5 },
    { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false, durationSeconds: 0, maxCount: 0 },
  ] satisfies NonNullable<NotificationConfig['toasts']>[],
  NotificationConfig: [
    { muted: true, appBadge: true, sounds: { onAgentIdle: 'custom', onAgentCrash: 'custom', onPlanComplete: 'custom', onWorkflowComplete: 'custom', onWorkflowStalled: 'custom', onSpawnStalled: 'custom' }, customSounds: { onAgentIdle: 'text 5' }, desktop: { onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true }, toasts: { onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true, durationSeconds: 1.5, maxCount: 1.5 }, cooldownSeconds: 1.5 },
    { muted: false, appBadge: false, sounds: { onAgentIdle: 'off', onAgentCrash: 'off', onPlanComplete: 'off', onWorkflowComplete: 'off', onWorkflowStalled: 'off', onSpawnStalled: 'off' }, customSounds: {}, desktop: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false }, toasts: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false, durationSeconds: 0, maxCount: 0 }, cooldownSeconds: 0 },
  ] satisfies NotificationConfig[],
  ArtifactsConfig: [
    { onDone: 'delete', designAgent: { agent: 'text 6', model: 'text 7', effort: 'text 8', permissionMode: 'auto' }, drawerHeight: 1.5, designGuideChanges: [{ id: 'text 9', at: 'text 0', text: 'text 1', after: 'text 2' }] },
    {  },
    { drawerHeight: null },
  ] satisfies ArtifactsConfig[],
  DesignGuideChange: [
    { id: 'text 3', at: 'text 4', text: 'text 5', after: 'text 6' },
    { id: 'text 7', at: null, text: null, after: null },
  ] satisfies DesignGuideChange[],
  DesignGuideEdit: [
    { opened: [{ id: 'text 8', at: 'text 9', text: 'text 0', after: 'text 1' }], changes: [{ id: 'text 2', at: 'text 3', text: 'text 4', after: 'text 5' }] },
    { opened: [], changes: [] },
  ] satisfies DesignGuideEdit[],
  DesignGuideChangedEvent: [
    { summary: 'text 6' },
    { summary: 'text 7' },
  ] satisfies DesignGuideChangedEvent[],
  DesignAgentConfig: [
    { agent: 'text 8', model: 'text 9', effort: 'text 0', permissionMode: 'auto' },
    {  },
    { agent: null, model: null, effort: null, permissionMode: null },
  ] satisfies DesignAgentConfig[],
  OnboardingBaseline: [
    { defaultAgent: 'text 1', defaultModel: 'text 2', defaultEffort: 'text 3', permissionMode: 'auto', swimlaneSignature: 'text 4' },
    { defaultAgent: 'text 5', defaultModel: null, defaultEffort: null, permissionMode: 'default', swimlaneSignature: 'text 6' },
  ] satisfies OnboardingBaseline[],
  AppConfigTerminal: [
    { shell: 'text 7', fontFamily: 'text 8', fontSize: 1.5, showPreview: true, panelHeight: 1.5, panelCollapsed: true, cursorStyle: 'bar', colors: { background: 'text 9', foreground: 'text 0', cursor: 'text 1' }, lineHeight: 1.5 },
    { shell: null, fontFamily: 'text 2', fontSize: 0, showPreview: false, panelHeight: 0, panelCollapsed: false, cursorStyle: 'block', colors: {  } },
  ] satisfies NonNullable<AppConfig['terminal']>[],
  AppConfigAgent: [
    { permissionMode: 'auto', cliPaths: { b: 'text 3', a: 'text 4' }, maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 1.5, idleTimeoutEnabled: true, idleTimeoutMinutes: 1.5, autoResumeSessionsOnRestart: true, executionServers: { b: { url: 'text 5', auth: { kind: 'bearerEnv', envVarName: 'text 6' } }, a: { url: 'text 7', auth: { kind: 'bearerEnv', envVarName: 'text 8' } } }, execution: { b: { mode: 'remote', workingDirectory: 'text 9' }, a: { mode: 'remote', workingDirectory: 'text 0' } }, launchOptions: { b: { b: true, a: true }, a: { b: true, a: true } }, accounts: { orderMode: 'manual', autoSwitchAtLimit: true } },
    { permissionMode: 'default', cliPaths: {}, maxConcurrentSessionsEnabled: false, maxConcurrentSessions: 0, idleTimeoutEnabled: false, idleTimeoutMinutes: 0, autoResumeSessionsOnRestart: false, executionServers: {}, execution: {}, launchOptions: {}, accounts: { orderMode: 'automatic', autoSwitchAtLimit: false } },
  ] satisfies NonNullable<AppConfig['agent']>[],
  AppConfigSidebar: [
    { width: 1.5 },
    { width: 0 },
  ] satisfies NonNullable<AppConfig['sidebar']>[],
  AppConfigGit: [
    { worktreesEnabled: true, autoCleanup: true, defaultBaseBranch: 'text 1', copyFiles: ['text 2'], initScript: 'text 3', stopScript: 'text 4', linkNodeModules: true, linkFolders: ['text 5'], holdPromptForInitScript: true, prAutoRefresh: true, autoFetch: true, prBypassCountsAsReady: true },
    { worktreesEnabled: false, autoCleanup: false, defaultBaseBranch: 'text 6', copyFiles: [], initScript: null, stopScript: null, linkNodeModules: false, linkFolders: [], holdPromptForInitScript: false, prAutoRefresh: false, autoFetch: false, prBypassCountsAsReady: false },
  ] satisfies NonNullable<AppConfig['git']>[],
  AppConfigMcpServer: [
    { enabled: true, bindAddress: 'text 7', callbackHost: 'text 8' },
    { enabled: false, bindAddress: 'text 9' },
  ] satisfies NonNullable<AppConfig['mcpServer']>[],
  AppConfigContextBar: [
    { showShell: true, showVersion: true, showElapsed: true, showCost: true, showToolCalls: true, showAgentActive: true, showTokens: true, showContextFraction: true, showProgressBar: true, showRateLimits: true },
    { showShell: false, showVersion: false, showElapsed: false, showCost: false, showToolCalls: false, showAgentActive: false, showTokens: false, showContextFraction: false, showProgressBar: false, showRateLimits: false },
  ] satisfies NonNullable<AppConfig['contextBar']>[],
  AppConfigBacklogPriority: [
    { label: 'text 0', color: 'text 1' },
    { label: 'text 2', color: 'text 3' },
  ] satisfies NonNullable<NonNullable<AppConfig['backlog']>['priorities']>[number][],
  AppConfigBacklog: [
    { priorities: [{ label: 'text 4', color: 'text 5' }], labelColors: { b: 'text 6', a: 'text 7' } },
    { priorities: [], labelColors: {} },
  ] satisfies NonNullable<AppConfig['backlog']>[],
  AppConfigBrowser: [
    { enabled: true, defaultUrl: 'text 8' },
    {  },
  ] satisfies NonNullable<AppConfig['browser']>[],
  AppConfigDeveloper: [
    { activityDebugOverlay: true, persistConsoleLogs: true, recordIpcTraffic: true, previewInspectionServer: true, previewEvalEnabled: true, stallProfiler: true },
    {  },
  ] satisfies NonNullable<AppConfig['developer']>[],
  AppConfigBrowserAutomation: [
    { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: true },
    {  },
  ] satisfies NonNullable<AppConfig['browserAutomation']>[],
  AppConfigDevServer: [
    { portRangeStart: 1.5, portRangeEnd: 1.5 },
    {  },
  ] satisfies NonNullable<AppConfig['devServer']>[],
  AppConfigKnowledgeGraph: [
    { indexingEnabled: true, enabled: true, localModel: 'text 9', acceleration: 'cpu', agent: 'text 0', model: 'text 1', effort: 'text 2', taskSummaries: true, sourceCode: true },
    {  },
    { agent: null, model: null, effort: null },
  ] satisfies NonNullable<AppConfig['knowledgeGraph']>[],
  AppConfigAutomation: [
    { agent: 'text 3', model: 'text 4', effort: 'text 5' },
    {  },
    { agent: null, model: null, effort: null },
  ] satisfies NonNullable<AppConfig['automation']>[],
  AppConfigWorkflows: [
    { agent: 'text 6', model: 'text 7', effort: 'text 8', agentPrompt: 'text 9', agentPaneWidth: 1.5 },
    {  },
    { agent: null, model: null, effort: null, agentPrompt: null, agentPaneWidth: null },
  ] satisfies NonNullable<AppConfig['workflows']>[],
  AppConfigDictation: [
    { enabled: true, engineMode: 'remote', modelId: 'text 0', language: 'text 1', autoSubmit: true, releaseBufferMs: 1.5, experience: 'live', liveModelId: 'text 2', mode: 'custom', remote: { url: 'text 3', apiKey: 'text 4', model: 'text 5' } },
    {  },
    { modelId: null, liveModelId: null },
  ] satisfies NonNullable<AppConfig['dictation']>[],
  AppConfigMobileBridge: [
    { enabled: true, relayUrl: 'text 6', relayMode: 'custom' },
    {  },
  ] satisfies NonNullable<AppConfig['mobileBridge']>[],
  AppConfigWindowBounds: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies NonNullable<AppConfig['windowBounds']>[],
  AppConfigPopOutBoundBounds: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies NonNullable<NonNullable<NonNullable<AppConfig['popOutBounds']>>[string]['bounds']>[],
  AppConfigPopOutBound: [
    { bounds: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, displayId: 1.5, maximized: true },
    { bounds: { x: 0, y: 0, width: 0, height: 0 }, displayId: 0, maximized: false },
  ] satisfies NonNullable<NonNullable<AppConfig['popOutBounds']>>[string][],
  AppConfig: [
    { theme: 'peach', themeFollowsSystem: true, themeLight: 'peach', themeDark: 'peach', sidebarVisible: true, boardLayout: 'vertical', cardDensity: 'comfortable', cardPreview: 'description', columnWidth: 'fill', shrinkEmptyColumns: true, showTaskNumbers: true, showTaskPriority: true, showTaskLabels: true, showTaskArtifacts: true, showTaskIssues: true, showTaskPullRequests: true, terminalPanelVisible: true, animationsEnabled: true, statusBarVisible: true, graphicsAccelerationEnabled: true, graphicsAccelerationOffBy: 'user', diffViewMode: 'inline', diffDefaultScope: 'branch', diffIgnoreWhitespace: true, diffCollapseUnchanged: true, diffWrapLines: true, diffUseInlineWhenNarrow: true, diffFileSort: 'ext', diffFlatList: true, changesChecksOpen: true, changesHistoryOpen: true, workflowsRunningFolded: true, workflowsPausedFolded: true, workflowsDraftFolded: true, workflowsFinishedFolded: true, gitPushAfterCommit: true, gitCreatePrAsDraft: true, monitor: { layout: 'list', groupBy: 'project', sort: 'recently-started', liveOnly: true, projectFilter: ['text 7'], stateFilter: ['finished'], textFilter: 'text 8' }, terminal: { shell: 'text 9', fontFamily: 'text 0', fontSize: 1.5, showPreview: true, panelHeight: 1.5, panelCollapsed: true, cursorStyle: 'bar', colors: { background: 'text 1', foreground: 'text 2', cursor: 'text 3' }, lineHeight: 1.5 }, agent: { permissionMode: 'auto', cliPaths: { b: 'text 4', a: 'text 5' }, maxConcurrentSessionsEnabled: true, maxConcurrentSessions: 1.5, idleTimeoutEnabled: true, idleTimeoutMinutes: 1.5, autoResumeSessionsOnRestart: true, executionServers: { b: { url: 'text 6', auth: { kind: 'bearerEnv', envVarName: 'text 7' } }, a: { url: 'text 8', auth: { kind: 'bearerEnv', envVarName: 'text 9' } } }, execution: { b: { mode: 'remote', workingDirectory: 'text 0' }, a: { mode: 'remote', workingDirectory: 'text 1' } }, launchOptions: { b: { b: true, a: true }, a: { b: true, a: true } }, accounts: { orderMode: 'manual', autoSwitchAtLimit: true } }, sidebar: { width: 1.5 }, git: { worktreesEnabled: true, autoCleanup: true, defaultBaseBranch: 'text 2', copyFiles: ['text 3'], initScript: 'text 4', stopScript: 'text 5', linkNodeModules: true, linkFolders: ['text 6'], holdPromptForInitScript: true, prAutoRefresh: true, autoFetch: true, prBypassCountsAsReady: true }, mcpServer: { enabled: true, bindAddress: 'text 7', callbackHost: 'text 8' }, contextBar: { showShell: true, showVersion: true, showElapsed: true, showCost: true, showToolCalls: true, showAgentActive: true, showTokens: true, showContextFraction: true, showProgressBar: true, showRateLimits: true }, notifications: { muted: true, appBadge: true, sounds: { onAgentIdle: 'custom', onAgentCrash: 'custom', onPlanComplete: 'custom', onWorkflowComplete: 'custom', onWorkflowStalled: 'custom', onSpawnStalled: 'custom' }, customSounds: { onAgentIdle: 'text 9' }, desktop: { onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true }, toasts: { onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true, durationSeconds: 1.5, maxCount: 1.5 }, cooldownSeconds: 1.5 }, backlog: { priorities: [{ label: 'text 0', color: 'text 1' }], labelColors: { b: 'text 2', a: 'text 3' } }, browser: { enabled: true, defaultUrl: 'text 4' }, hasCompletedFirstRun: true, lastSeenReleaseNotesVersion: 'text 5', lastWhatsNewShownVersion: 'text 6', artifactsIntroSeen: true, skipDeleteConfirm: true, skipBoardConfigConfirm: true, autoFocusIdleSession: true, stopLeftoverProcesses: true, stayAwake: true, closeIdleBrowsers: true, autoUpdate: true, windowLightDismiss: 'all', linkClickTarget: 'kangentic', artifacts: { onDone: 'delete', designAgent: { agent: 'text 7', model: 'text 8', effort: 'text 9', permissionMode: 'auto' }, drawerHeight: 1.5, designGuideChanges: [{ id: 'text 0', at: 'text 1', text: 'text 2', after: 'text 3' }] }, hasMigratedWindowLightDismissDefault: true, hasMigratedNativeTerminalDefaults: true, hasMigratedIdleTimeoutDefault: true, hasMigratedSkipBoardConfigConfirmDefault: true, hasPurgedSeededDiscoveredModels: true, hasAnsweredLanguageSuggestion: true, autoNameAskedTaskIds: ['text 4'], autoNameRateLimitPerHour: 1.5, restoreWindowPosition: true, windowBounds: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, windowMaximized: true, popOutBounds: { b: { bounds: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, displayId: 1.5, maximized: true }, a: { bounds: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, displayId: 1.5, maximized: true } }, statusBarPeriod: 'all', usageStatsPeriod: 'all', usageStatsScope: 'all', lastActiveTaskByProject: { b: 'text 5', a: 'text 6' }, workspaceByProject: { b: { version: 1.5, windows: [{ taskId: 'text 7', kind: 'conversation', title: 'text 8', geometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, restoreGeometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, state: 'maximized' }], tileTree: { kind: 'split', direction: 'vertical', children: [{ kind: 'leaf', taskId: 'text 9' }], sizes: [1.5] }, tileTreeRect: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, focusedTaskId: 'text 0' }, a: { version: 1.5, windows: [{ taskId: 'text 1', kind: 'conversation', title: 'text 2', geometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, restoreGeometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, state: 'maximized' }], tileTree: { kind: 'split', direction: 'vertical', children: [{ kind: 'leaf', taskId: 'text 3' }], sizes: [1.5] }, tileTreeRect: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, focusedTaskId: 'text 4' } }, collapsedColumnsByProject: { b: ['text 5'], a: ['text 6'] }, commandTerminalWorkspace: { version: 1.5, windows: [{ taskId: 'text 7', kind: 'conversation', title: 'text 8', geometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, restoreGeometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, state: 'maximized' }], tileTree: { kind: 'split', direction: 'vertical', children: [{ kind: 'leaf', taskId: 'text 9' }], sizes: [1.5] }, tileTreeRect: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, focusedTaskId: 'text 0' }, commandTerminalPanel: { x: 1.5, y: 1.5, w: 1.5, h: 1.5, maximized: true }, commandTerminalPanelByShape: { one: { x: 1.5, y: 1.5, w: 1.5, h: 1.5, maximized: true } }, commandTerminalRail: { width: 1.5, collapsed: true }, commandTerminalOpenProjectId: 'text 1', monitorWorkspace: { version: 1.5, windows: [{ taskId: 'text 2', kind: 'conversation', title: 'text 3', geometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, restoreGeometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, state: 'maximized' }], tileTree: { kind: 'split', direction: 'vertical', children: [{ kind: 'leaf', taskId: 'text 4' }], sizes: [1.5] }, tileTreeRect: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, focusedTaskId: 'text 5' }, discoveredModelsByAgent: { b: ['text 6'], a: ['text 7'] }, discoveredContextWindowsByAgent: { b: { b: 1.5, a: 1.5 }, a: { b: 1.5, a: 1.5 } }, hotkeyOverrides: { b: 'text 8', a: 'text 9' }, knowledgeGraph: { indexingEnabled: true, enabled: true, localModel: 'text 0', acceleration: 'cpu', agent: 'text 1', model: 'text 2', effort: 'text 3', taskSummaries: true, sourceCode: true }, dictation: { enabled: true, engineMode: 'remote', modelId: 'text 4', language: 'text 5', autoSubmit: true, releaseBufferMs: 1.5, experience: 'live', liveModelId: 'text 6', mode: 'custom', remote: { url: 'text 7', apiKey: 'text 8', model: 'text 9' } }, mobileBridge: { enabled: true, relayUrl: 'text 0', relayMode: 'custom' }, boardPrompts: { custom: [{ id: 'text 1', name: 'text 2', body: 'text 3', icon: 'text 4' }], builtIn: { icon: 'text 5', name: 'text 6', body: 'text 7' }, order: ['text 8'] }, displayLanguage: 'hu', developer: { activityDebugOverlay: true, persistConsoleLogs: true, recordIpcTraffic: true, previewInspectionServer: true, previewEvalEnabled: true, stallProfiler: true }, browserAutomation: { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: true }, devServer: { portRangeStart: 1.5, portRangeEnd: 1.5 }, automation: { agent: 'text 9', model: 'text 0', effort: 'text 1' }, workflows: { agent: 'text 2', model: 'text 3', effort: 'text 4', agentPrompt: 'text 5', agentPaneWidth: 1.5 }, onboardedProjectIds: ['text 6'], onboardingBaseline: { b: { defaultAgent: 'text 7', defaultModel: 'text 8', defaultEffort: 'text 9', permissionMode: 'auto', swimlaneSignature: 'text 0' }, a: { defaultAgent: 'text 1', defaultModel: 'text 2', defaultEffort: 'text 3', permissionMode: 'auto', swimlaneSignature: 'text 4' } } },
    { theme: 'dark', themeFollowsSystem: false, themeLight: 'dark', themeDark: 'dark', sidebarVisible: false, boardLayout: 'horizontal', cardDensity: 'compact', cardPreview: 'agent-messages', columnWidth: 'narrow', shrinkEmptyColumns: false, showTaskNumbers: false, showTaskPriority: false, showTaskLabels: false, showTaskArtifacts: false, showTaskIssues: false, showTaskPullRequests: false, terminalPanelVisible: false, animationsEnabled: false, statusBarVisible: false, graphicsAccelerationEnabled: false, graphicsAccelerationOffBy: null, diffViewMode: 'split', diffDefaultScope: 'working', diffIgnoreWhitespace: false, diffCollapseUnchanged: false, diffWrapLines: false, diffUseInlineWhenNarrow: false, diffFileSort: 'name', diffFlatList: false, changesChecksOpen: false, changesHistoryOpen: false, workflowsRunningFolded: false, workflowsPausedFolded: false, workflowsDraftFolded: false, workflowsFinishedFolded: false, gitPushAfterCommit: false, gitCreatePrAsDraft: false, monitor: { layout: 'cards', groupBy: 'state', sort: 'longest-running', liveOnly: false, projectFilter: [], stateFilter: [], textFilter: 'text 5' }, terminal: { shell: null, fontFamily: 'text 6', fontSize: 0, showPreview: false, panelHeight: 0, panelCollapsed: false, cursorStyle: 'block', colors: {  } }, agent: { permissionMode: 'default', cliPaths: {}, maxConcurrentSessionsEnabled: false, maxConcurrentSessions: 0, idleTimeoutEnabled: false, idleTimeoutMinutes: 0, autoResumeSessionsOnRestart: false, executionServers: {}, execution: {}, launchOptions: {}, accounts: { orderMode: 'automatic', autoSwitchAtLimit: false } }, sidebar: { width: 0 }, git: { worktreesEnabled: false, autoCleanup: false, defaultBaseBranch: 'text 7', copyFiles: [], initScript: null, stopScript: null, linkNodeModules: false, linkFolders: [], holdPromptForInitScript: false, prAutoRefresh: false, autoFetch: false, prBypassCountsAsReady: false }, mcpServer: { enabled: false, bindAddress: 'text 8' }, contextBar: { showShell: false, showVersion: false, showElapsed: false, showCost: false, showToolCalls: false, showAgentActive: false, showTokens: false, showContextFraction: false, showProgressBar: false, showRateLimits: false }, notifications: { muted: false, appBadge: false, sounds: { onAgentIdle: 'off', onAgentCrash: 'off', onPlanComplete: 'off', onWorkflowComplete: 'off', onWorkflowStalled: 'off', onSpawnStalled: 'off' }, customSounds: {}, desktop: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false }, toasts: { onAgentIdle: false, onAgentCrash: false, onPlanComplete: false, onWorkflowComplete: false, onWorkflowStalled: false, onSpawnStalled: false, durationSeconds: 0, maxCount: 0 }, cooldownSeconds: 0 }, backlog: { priorities: [], labelColors: {} }, hasCompletedFirstRun: false, lastSeenReleaseNotesVersion: 'text 9', lastWhatsNewShownVersion: 'text 0', artifactsIntroSeen: false, skipDeleteConfirm: false, skipBoardConfigConfirm: false, autoFocusIdleSession: false, stopLeftoverProcesses: false, stayAwake: false, closeIdleBrowsers: false, autoUpdate: false, windowLightDismiss: 'off', hasMigratedWindowLightDismissDefault: false, hasMigratedNativeTerminalDefaults: false, hasMigratedIdleTimeoutDefault: false, hasMigratedSkipBoardConfigConfirmDefault: false, hasPurgedSeededDiscoveredModels: false, hasAnsweredLanguageSuggestion: false, autoNameAskedTaskIds: [], autoNameRateLimitPerHour: 0, restoreWindowPosition: false, windowBounds: null, windowMaximized: false, popOutBounds: {}, statusBarPeriod: 'live', usageStatsPeriod: 'live', usageStatsScope: 'project', lastActiveTaskByProject: {}, workspaceByProject: {}, commandTerminalWorkspace: null, commandTerminalPanel: null, commandTerminalPanelByShape: {}, commandTerminalRail: { width: 0, collapsed: false }, commandTerminalOpenProjectId: null, monitorWorkspace: null, discoveredModelsByAgent: {}, discoveredContextWindowsByAgent: {}, hotkeyOverrides: {} },
  ] satisfies AppConfig[],
  DictationConfig: [
    { enabled: true, engineMode: 'remote', modelId: 'text 1', language: 'text 2', autoSubmit: true, releaseBufferMs: 1.5, experience: 'live', liveModelId: 'text 3', mode: 'custom', remote: { url: 'text 4', apiKey: 'text 5', model: 'text 6' } },
    {  },
    { modelId: null, liveModelId: null },
  ] satisfies DictationConfig[],
  SerializedWorkspaceWindowGeometry: [
    { x: 1.5, y: 1.5, w: 1.5, h: 1.5 },
    { x: 0, y: 0, w: 0, h: 0 },
  ] satisfies NonNullable<NonNullable<SerializedWorkspace['windows']>[number]['geometry']>[],
  SerializedWorkspaceWindowRestoreGeometry: [
    { x: 1.5, y: 1.5, w: 1.5, h: 1.5 },
    { x: 0, y: 0, w: 0, h: 0 },
  ] satisfies NonNullable<NonNullable<SerializedWorkspace['windows']>[number]['restoreGeometry']>[],
  SerializedWorkspaceWindow: [
    { taskId: 'text 7', kind: 'conversation', title: 'text 8', geometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, restoreGeometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, state: 'maximized' },
    { taskId: 'text 9', title: 'text 0', geometry: { x: 0, y: 0, w: 0, h: 0 }, restoreGeometry: null, state: 'floating' },
  ] satisfies NonNullable<SerializedWorkspace['windows']>[number][],
  SerializedWorkspaceTileTreeRect: [
    { x: 1.5, y: 1.5, w: 1.5, h: 1.5 },
    { x: 0, y: 0, w: 0, h: 0 },
  ] satisfies NonNullable<SerializedWorkspace['tileTreeRect']>[],
  SerializedWorkspace: [
    { version: 1.5, windows: [{ taskId: 'text 1', kind: 'conversation', title: 'text 2', geometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, restoreGeometry: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, state: 'maximized' }], tileTree: { kind: 'split', direction: 'vertical', children: [{ kind: 'leaf', taskId: 'text 3' }], sizes: [1.5] }, tileTreeRect: { x: 1.5, y: 1.5, w: 1.5, h: 1.5 }, focusedTaskId: 'text 4' },
    { version: 0, windows: [], tileTree: null, tileTreeRect: { x: 0, y: 0, w: 0, h: 0 }, focusedTaskId: null },
  ] satisfies SerializedWorkspace[],
  SerializedTileNode: [
    { kind: 'leaf', taskId: 'text 5' },
    { kind: 'leaf', taskId: 'text 6' },
    { kind: 'split', direction: 'vertical', children: [{ kind: 'leaf', taskId: 'text 7' }], sizes: [1.5] },
    { kind: 'split', direction: 'horizontal', children: [], sizes: [] },
  ] satisfies SerializedTileNode[],
  ConfigSetResult: [
    { persisted: true },
    { persisted: false },
  ] satisfies ConfigSetResult[],
  LanguageInfo: [
    { locale: 'hu', shippedLocales: ['hu'], suggestion: 'hu' },
    { locale: 'en', shippedLocales: [], suggestion: null },
  ] satisfies LanguageInfo[],
};

export const values = {
  NotificationEventKey: Object.keys({ onAgentIdle: true, onAgentCrash: true, onPlanComplete: true, onWorkflowComplete: true, onWorkflowStalled: true, onSpawnStalled: true } satisfies Record<NotificationEventKey, true>),
  NotificationSound: Object.keys({ off: true, chime: true, rise: true, fall: true, tick: true, system: true, custom: true } satisfies Record<NotificationSound, true>),
  WindowLightDismiss: Object.keys({ off: true, single: true, focused: true, all: true } satisfies Record<WindowLightDismiss, true>),
  ColumnWidth: Object.keys({ narrow: true, default: true, wide: true, fill: true } satisfies Record<ColumnWidth, true>),
  LinkClickTarget: Object.keys({ default: true, kangentic: true } satisfies Record<LinkClickTarget, true>),
  ArtifactsOnDone: Object.keys({ keep: true, delete: true } satisfies Record<ArtifactsOnDone, true>),
  OnboardingStepKey: Object.keys({ defaultsChosen: true, boardShaped: true, taskCreated: true, draggedToAutoSpawnLane: true, taskDetailOpened: true } satisfies Record<OnboardingStepKey, true>),
  AppConfigBoardLayout: Object.keys({ horizontal: true, vertical: true } satisfies Record<NonNullable<AppConfig['boardLayout']>, true>),
  AppConfigCardDensity: Object.keys({ compact: true, default: true, comfortable: true } satisfies Record<NonNullable<AppConfig['cardDensity']>, true>),
  AppConfigCardPreview: Object.keys({ 'agent-messages': true, 'agent-latest-message': true, description: true } satisfies Record<NonNullable<AppConfig['cardPreview']>, true>),
  AppConfigGraphicsAccelerationOffBy: Object.keys({ app: true, user: true } satisfies Record<NonNullable<AppConfig['graphicsAccelerationOffBy']>, true>),
  AppConfigDiffViewMode: Object.keys({ split: true, inline: true } satisfies Record<NonNullable<AppConfig['diffViewMode']>, true>),
  AppConfigDiffFileSort: Object.keys({ name: true, status: true, size: true, ext: true } satisfies Record<NonNullable<AppConfig['diffFileSort']>, true>),
  TerminalCursorStyle: Object.keys({ block: true, underline: true, bar: true } satisfies Record<NonNullable<NonNullable<AppConfig['terminal']>['cursorStyle']>, true>),
  AppConfigDictationExperience: Object.keys({ popup: true, docked: true, live: true } satisfies Record<NonNullable<NonNullable<AppConfig['dictation']>['experience']>, true>),
  AppConfigMobileBridgeRelayMode: Object.keys({ hosted: true, local: true, custom: true } satisfies Record<NonNullable<NonNullable<AppConfig['mobileBridge']>['relayMode']>, true>),
  SerializedWorkspaceWindowKind: Object.keys({ 'task-detail': true, 'command-terminal': true, conversation: true } satisfies Record<NonNullable<NonNullable<SerializedWorkspace['windows']>[number]['kind']>, true>),
  SerializedWorkspaceWindowState: Object.keys({ floating: true, tiled: true, snapped: true, maximized: true } satisfies Record<NonNullable<NonNullable<SerializedWorkspace['windows']>[number]['state']>, true>),
  SerializedTileNodeSplitDirection: Object.keys({ horizontal: true, vertical: true } satisfies Record<NonNullable<Extract<SerializedTileNode, { "kind": 'split' }>['direction']>, true>),
  AppLocale: Object.keys({ en: true, 'zh-CN': true, 'zh-TW': true, fr: true, de: true, it: true, es: true, ja: true, ko: true, ru: true, 'pt-BR': true, tr: true, pl: true, cs: true, hu: true } satisfies Record<AppLocale, true>),
};

/**
 * What `scripts/port-walk.ts` plays on the tabs of the original and on the port's. Each state of `fixtures/record/` is
 * looked at once, for its places and styles. The other walks are from the cases of the specs in `tests/ui/`.
 */
import type { State, Step, Walk } from '../../../../scripts/port-walk';
import { AGENTS, CLAUDE, CODEX, OPENCODE } from '../../fixtures/record/agents';
import { agentTab, starting } from '../../fixtures/record/agent-tab';
import { configTabs } from '../../fixtures/record/config-tabs';
import { FONTS, lookTabs } from '../../fixtures/record/look-tabs';
import { DROPPED, LEARNED, REWORDED, noticeTabs } from '../../fixtures/record/notice-tabs';
import { EDITOR, MINE, PROMPTS, TERMINAL, listTabs } from '../../fixtures/record/list-tabs';
import { plainTabs } from '../../fixtures/record/plain-tabs';
import { OPEN, PROJECTS, project, type TabState } from '../../fixtures/record/state';

const given = (state: TabState): State => state as State;
/** The walk server is a development build, where the original's Developer tab also has tools that are not of this crate. */
const NOT_HERE = new Set(['developer']);
/** What the walk server's original is, for the port: the Hotkeys tab lists the keys of developers then. */
const IN_DEVELOPMENT: State = { isDev: true };
const looks = (states: [string, TabState][]): Walk[] => states
  .map(([draw, state], index): Walk => ({ name: `look ${draw} ${index}`, draw, state: draw === 'hotkeys' ? { ...given(state), ...IN_DEVELOPMENT } : given(state) }))
  .filter(({ draw }) => !NOT_HERE.has(draw));

const URL_FIELD = 'css:input[placeholder="http://localhost:5173"]';
const plain: Walk[] = [
  {
    name: 'a row and its switch each change it once',
    draw: 'board',
    steps: [
      { click: 'setting-row-shrinkEmptyColumns' }, { wait: 50 },
      { click: 'text:Fill' }, { wait: 50 },
      // The row, beside its switch.
      { click: 'css:.cursor-pointer' }, { wait: 50 }, { click: 'css:.cursor-pointer@1' }, { wait: 50 },
      { key: 'ArrowLeft' }, { wait: 50 },
    ] satisfies Step[],
  },
  {
    name: 'the keyboard walks a choice',
    draw: 'task',
    steps: [
      { tabTo: 'text:Default' }, { key: 'ArrowRight' }, { wait: 50 }, { key: 'ArrowRight' }, { wait: 50 }, { key: 'ArrowLeft' }, { wait: 50 },
      { moveOn: 'text:Recent' }, { wait: 600 }, { click: 'text:Recent' }, { wait: 50 },
    ],
  },
  {
    name: 'what it is about shows on its icon',
    draw: 'changes',
    steps: [{ moveOn: 'css:button[aria-label^="About "]' }, { wait: 600 }, { key: 'Escape' }, { wait: 200 }],
  },
  {
    name: 'a page that cannot be opened hides what belongs to it',
    draw: 'browserAutomation',
    steps: [
      { click: 'setting-row-browserAutomation.allowNavigation' }, { wait: 50 }, { click: 'setting-row-browserAutomation.allowNavigation' }, { wait: 50 },
      { click: 'setting-row-browserAutomation.enabled' }, { wait: 50 },
    ],
  },
  {
    name: 'clearing the browser, and thinking again',
    draw: 'browser',
    state: given(OPEN),
    steps: [
      { click: 'browser-clear-storage' }, { wait: 300 }, { click: 'text:Cancel' }, { wait: 300 },
      { click: 'browser-clear-storage' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 },
    ],
  },
  {
    name: 'clearing the browser',
    draw: 'browser',
    state: given(OPEN),
    answers: { 'browser.clearStorage': { ok: null, after: 200 } },
    steps: [
      { click: 'browser-clear-storage' }, { wait: 300 }, { click: 'text:Clear data@1' }, { wait: 50 }, { wait: 400 },
      { answers: { 'browser.clearStorage': { error: 'simulated electron failure' } } },
      { click: 'browser-clear-storage' }, { wait: 300 }, { key: 'Enter' }, { wait: 300 },
    ],
  },
  {
    name: 'the address of the browser',
    draw: 'browser',
    state: given(OPEN),
    steps: [
      { click: URL_FIELD }, { type: ' http://localhost:4321 ' }, { wait: 50 }, { key: 'Enter' }, { wait: 50 },
      { click: URL_FIELD }, { type: 'http://localhost:9' }, { press: 'page' }, { wait: 50 },
      { click: URL_FIELD }, { type: '' }, { press: 'page' }, { wait: 50 },
      { click: 'setting-row-browser.enabled' }, { wait: 50 },
    ],
  },
  {
    name: 'a setting that is not saved says so',
    draw: 'behavior',
    answers: { 'config.set': { error: 'The disk is full' } },
    steps: [{ click: 'setting-row-autoUpdate' }, { wait: 50 }, { click: 'text:Kangentic browser' }, { wait: 50 }],
  },
];

const PROMPT = 'workflow-agent-prompt';
const STOP = 'css:input[placeholder="npm run stop"]';
const INIT = 'css:input[placeholder="npm install"]';
/** Only the part the tab reads. */
const readScript = (stopScript: string | null) => ({ ok: { git: { stopScript } } });
const config: Walk[] = [
  {
    name: 'the settings of git',
    draw: 'git',
    state: given(OPEN),
    answers: { 'config.get': readScript('npm run stop'), 'boardConfig.setStopScript': { ok: null } },
    steps: [
      { wait: 50 }, { click: INIT }, { type: 'npm ci' }, { key: 'Enter' }, { wait: 50 },
      { click: 'setting-row-git.holdPromptForInitScript' }, { wait: 50 },
      { click: STOP }, { type: 'down' }, { answers: { 'config.get': readScript('down') } }, { press: 'page' }, { wait: 50 },
      { click: STOP }, { type: '' }, { press: 'page' }, { wait: 50 },
      { click: 'setting-row-git.worktreesEnabled' }, { wait: 50 },
    ],
  },
  {
    name: 'a base branch is chosen',
    draw: 'git',
    state: given(OPEN),
    answers: { 'git.listBranches': { ok: [{ name: 'main', local: false }, { name: 'develop', local: false }, { name: 'feature/one', local: true }] }, 'boardConfig.setDefaultBaseBranch': { error: 'the file is locked' } },
    steps: [
      { click: 'branch-picker-input' }, { wait: 100 }, { key: 'ArrowDown' }, { wait: 50 }, { click: 'text:develop' }, { wait: 100 },
      { click: 'branch-picker-input' }, { wait: 100 }, { key: 'Escape' }, { wait: 100 },
    ],
  },
  {
    name: 'a language is looked for',
    draw: 'language',
    answers: { 'language.getInfo': { ok: { shippedLocales: ['en', 'zh-CN', 'zh-TW', 'fr'], osLocale: 'en', suggestion: null, locale: 'en' } } },
    steps: [
      { wait: 50 }, { click: 'display-language' }, { wait: 100 }, { type: '(zh' }, { wait: 50 }, { key: 'Escape' }, { wait: 50 },
      { click: 'display-language-toggle' }, { wait: 100 }, { key: 'ArrowDown' }, { wait: 50 }, { click: 'display-language-option-en' }, { wait: 50 },
    ],
  },
  {
    name: 'numbers of agents and minutes',
    draw: 'performance',
    steps: [
      { click: 'max-concurrent-sessions-increment' }, { wait: 50 }, { click: 'idle-timeout-minutes-value' }, { type: '500' }, { key: 'Enter' }, { wait: 50 },
      { click: 'setting-row-agent.idleTimeoutEnabled' }, { wait: 50 }, { click: 'setting-row-agent.maxConcurrentSessionsEnabled' }, { wait: 50 },
      { click: 'setting-row-stayAwake' }, { wait: 50 },
    ],
  },
  {
    name: 'graphics and a restart',
    draw: 'performance',
    answers: { 'gpuHealth.setAccelerationAndRestart': { error: 'no', after: 100 } },
    steps: [
      { click: 'setting-row-graphicsAccelerationEnabled' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 },
      { click: 'setting-row-graphicsAccelerationEnabled' }, { wait: 300 }, { key: 'Enter' }, { key: 'Enter' }, { wait: 50 }, { wait: 400 },
    ],
  },
  {
    name: 'the connection and the tools',
    draw: 'mcpServer',
    answers: { 'mcpServer.checkConnection': { ok: { connected: true } } },
    steps: [
      { wait: 50 }, { answers: { 'mcpServer.checkConnection': { ok: { connected: false, error: 'connect ECONNREFUSED 127.0.0.1:4100' }, after: 100 } } },
      { click: 'mcp-connection-test' }, { wait: 50 }, { wait: 200 }, { moveOn: 'mcp-tool-cell' }, { wait: 600 }, { click: 'mcp-tool-cell' }, { wait: 50 },
      { click: 'mcp-tool-group-tasks-toggle' }, { wait: 300 }, { click: 'mcp-tool-group-tasks-toggle' }, { wait: 300 },
      { click: 'setting-row-mcpServer.enabled' }, { wait: 50 },
    ],
  },
  {
    name: 'the analytics id is copied',
    draw: 'privacy',
    answers: { 'analytics.getClientId': { ok: '0c0d-11' } },
    steps: [{ wait: 50 }, { moveOn: 'privacy-analytics-id-copy' }, { wait: 600 }, { click: 'privacy-contact-email' }, { wait: 50 }],
  },
  {
    name: 'an agent for workflows',
    draw: 'workflows',
    state: given({ agents: AGENTS }),
    steps: [
      { click: 'workflow-agent-setting-agent' }, { wait: 100 }, { click: 'workflow-agent-setting-agent-option-claude' }, { wait: 100 },
      { click: 'workflow-agent-setting-model' }, { wait: 100 }, { key: 'ArrowDown' }, { key: 'ArrowDown' }, { wait: 50 }, { key: 'Enter' }, { wait: 100 },
      { click: 'workflow-agent-setting-effort' }, { wait: 100 }, { click: 'workflow-agent-setting-effort-option-high' }, { wait: 100 },
      { click: 'automation-agent-agent-toggle' }, { wait: 100 }, { click: 'automation-agent-agent-option-droid' }, { wait: 100 },
    ],
  },
  {
    name: 'the prompt in its card',
    draw: 'workflows',
    steps: [
      { click: PROMPT }, { type: 'Plan {{projectName}} and {{title}}.' }, { wait: 50 }, { press: 'page' }, { wait: 50 },
      { click: `${PROMPT}-variable-trigger` }, { wait: 200 }, { key: 'Escape' }, { wait: 200 }, { click: `${PROMPT}-reset` }, { wait: 50 },
    ],
  },
  {
    name: 'the prompt in a dialog of its own',
    draw: 'workflows',
    steps: [
      { click: `${PROMPT}-expand` }, { wait: 300 }, { click: `${PROMPT}-dialog-field` }, { type: 'Plan it small, {{projectName}}.' }, { wait: 50 },
      { key: 'Escape' }, { wait: 300 }, { click: 'text:Keep editing' }, { wait: 300 }, { click: `${PROMPT}-dialog-save` }, { wait: 300 },
    ],
  },
];

const REFRESH = 'css:button[aria-label="Re-detect agent"]';
const row = (place: number, more: Parameters<typeof project>[2]) => ({ ...PROJECTS[place], ...more });
/** The board shows the first project and the settings the second. */
const TWO: TabState = {
  projects: [row(0, { default_model: 'opus', default_effort: 'high' }), row(1, { default_model: 'claude-sonnet-5-5', default_effort: 'low' })],
  openProject: 'one', settingsPath: PROJECTS[1].path, agents: AGENTS,
};
const agent: Walk[] = [
  {
    name: 'what a project starts',
    draw: 'agent',
    state: given(TWO),
    answers: {
      'agents.list': { ok: [{ ...CLAUDE, version: '9.9.9' }, CODEX, OPENCODE], after: 50 },
      'projects.setDefaultAgent': { ok: row(1, { default_agent: 'codex' }), after: 50 },
      'projects.setDefaultModel': { ok: row(1, { default_agent: 'codex' }) }, 'projects.setDefaultEffort': { ok: row(1, { default_agent: 'codex', default_effort: 'high' }) },
    },
    steps: [
      { wait: 200 }, { click: 'agent-permission-mode' }, { wait: 100 }, { click: 'agent-permission-mode-option-plan' }, { wait: 200 },
      { click: 'project-default-agent' }, { wait: 100 }, { click: 'project-default-agent-option-codex' }, { wait: 300 },
      { click: 'project-default-effort' }, { wait: 100 }, { click: 'project-default-effort-option-high' }, { wait: 200 },
    ],
  },
  {
    name: 'a model is chosen',
    draw: 'agent',
    state: given(starting('claude')),
    answers: { 'projects.setDefaultModel': { ok: row(0, { default_model: 'claude-opus-5-5' }) }, 'agents.list': { ok: AGENTS } },
    steps: [
      { click: 'project-default-model' }, { wait: 100 }, { key: 'ArrowDown' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 50 }, { key: 'Enter' }, { wait: 100 },
      { click: 'project-default-model' }, { wait: 100 }, { key: 'Escape' }, { wait: 100 },
    ],
  },
  {
    name: 'the path of the tool, and looking for it anew',
    draw: 'agent',
    state: given(starting('claude')),
    answers: { 'agents.list': { ok: [{ ...CLAUDE, found: false, version: null, detectionError: 'the file does not exist on disk' }, CODEX], after: 100 } },
    steps: [
      { click: 'agent-cli-path-claude' }, { type: 'C:\\no' }, { wait: 200 }, { type: '' }, { wait: 200 },
      { moveOn: REFRESH }, { wait: 600 }, { click: REFRESH }, { wait: 50 }, { wait: 1000 },
    ],
  },
  {
    name: 'the command that signs in is copied',
    draw: 'agent',
    state: given(starting('opencode', { agents: [{ ...OPENCODE, found: true, authenticated: false }] })),
    steps: [{ click: 'agent-tab-copy-login-opencode' }, { wait: 50 }, { wait: 2100 }],
  },
  {
    name: 'an agent on a server',
    draw: 'agent',
    state: given(starting('opencode')),
    answers: { 'agents.probeExecutionServer': { ok: { reachable: true, version: '1.14.25' }, after: 100 }, 'agents.list': { ok: AGENTS } },
    steps: [
      { click: 'execution-mode-opencode-remote' }, { wait: 100 }, { click: 'execution-server-url-opencode' }, { type: 'http://10.0.0.5:4096' }, { wait: 50 },
      { click: 'execution-server-username-opencode' }, { type: 'dev' }, { click: 'execution-server-password-opencode' }, { type: 'secret' }, { wait: 50 },
      { click: 'execution-working-directory-opencode' }, { type: '/home/dev/one' }, { wait: 50 },
      { click: 'execution-test-connection-opencode' }, { wait: 50 }, { wait: 200 },
      { answers: { 'agents.probeExecutionServer': { ok: { reachable: false, reason: 'ECONNREFUSED' } } } }, { click: 'execution-test-connection-opencode' }, { wait: 100 },
      { moveOn: 'css:.text-attention' }, { wait: 600 }, { click: 'execution-mode-opencode-local' }, { wait: 100 },
    ],
  },
  {
    name: 'a startup switch, and where agents run from WSL',
    draw: 'agent',
    state: given(starting('codex', { agents: [CLAUDE, { ...CODEX, unsupportedTarget: true }] })),
    answers: { 'agents.list': { ok: [CLAUDE, CODEX] } },
    steps: [
      { click: 'css:[aria-label="Quiet"]' }, { wait: 100 }, { click: 'css:[aria-label="Disable ChatGPT Apps"]' }, { wait: 100 },
      { moveOn: 'agent-cli-status-codex' }, { wait: 600 },
    ],
  },
];

const BOX = 'css:[data-testid="hotkey-row-view.toggleSidebar"] [data-testid="key-capture-input"]';
const SIZE = 'css:input[type="number"]';
const look: Walk[] = [
  {
    name: 'a theme is pointed at and picked',
    draw: 'theme',
    state: given({ ...OPEN, global: { theme: 'moon' } }),
    steps: [
      { hover: 'theme-tile-clay' }, { wait: 50 }, { hover: 'theme-tile-sand' }, { wait: 200 }, { hover: 'css:p' }, { wait: 200 },
      { hover: 'theme-tile-ember' }, { wait: 200 }, { click: 'theme-tile-ember' }, { wait: 200 }, { hover: 'css:p' }, { wait: 200 },
    ],
  },
  {
    name: 'the keys of the themes',
    draw: 'theme',
    state: given({ ...OPEN, global: { theme: 'moon' } }),
    steps: [
      { tabTo: 'theme-tile-moon' }, { wait: 50 }, { key: 'ArrowRight' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 50 }, { key: 'End' }, { wait: 50 },
      { key: 'ArrowDown' }, { wait: 50 }, { key: 'm' }, { wait: 50 }, { key: 'q' }, { wait: 50 }, { key: 'Home' }, { wait: 50 },
    ],
  },
  {
    name: 'the system picks the theme',
    draw: 'theme',
    state: given({ ...OPEN, global: { theme: 'moon' } }),
    steps: [
      { click: 'setting-row-themeFollowsSystem' }, { wait: 100 }, { set: { systemPrefersDark: true } }, { wait: 50 }, { click: 'theme-tile-peach' }, { wait: 100 },
      { hover: 'theme-tile-ocean' }, { wait: 200 }, { hover: 'css:p' }, { wait: 100 },
      { click: 'setting-row-themeFollowsSystem' }, { wait: 100 },
    ],
  },
  {
    name: 'the size of the font',
    draw: 'terminal',
    steps: [
      { click: SIZE }, { type: '7' }, { wait: 50 }, { type: '18' }, { wait: 50 }, { type: '180' }, { wait: 50 }, { set: { global: { terminal: { fontSize: 20 } } } }, { wait: 50 },
      { type: '3' }, { wait: 50 }, { press: 'page' }, { wait: 50 },
    ],
  },
  {
    name: 'the font, the shell and the cursor',
    draw: 'terminal',
    state: given({ shells: [{ name: 'PowerShell 7', path: 'C:\\pwsh.exe' }], fonts: FONTS } as TabState),
    steps: [
      { choose: ['css:select', 'C:\\pwsh.exe'] }, { wait: 50 }, { choose: ['css:select', ''] }, { wait: 50 }, { click: 'text:Bar' }, { wait: 50 },
      { click: 'terminal-font-family' }, { wait: 100 }, { type: 'fira' }, { wait: 100 }, { key: 'ArrowDown' }, { wait: 50 }, { key: 'Enter' }, { wait: 100 },
      { click: 'terminal-font-family' }, { wait: 100 }, { type: '' }, { wait: 100 }, { type: 'zzz' }, { wait: 100 }, { key: 'Escape' }, { wait: 100 },
    ],
  },
  {
    name: 'the colors of the terminal',
    draw: 'terminal',
    state: given({ ...OPEN, overrides: { theme: 'clay' } }),
    steps: [
      { moveOn: 'terminal-color-swatch-cursor' }, { wait: 600 }, { click: 'terminal-color-swatch-cursor' }, { wait: 100 },
      { click: 'css:.grid-cols-6 > button@1' }, { wait: 100 }, { key: 'Escape' }, { wait: 100 },
      { click: 'terminal-color-swatch-background' }, { wait: 100 }, { press: 'page' }, { wait: 100 }, { click: 'terminal-colors-reset-all' }, { wait: 100 },
    ],
  },
  {
    name: 'a hotkey is bound again',
    draw: 'hotkeys',
    state: IN_DEVELOPMENT,
    answers: { 'keybindings.probeGlobal': { ok: { 'Mod+Shift+G': 'taken' } } },
    steps: [
      { wait: 50 }, { click: BOX }, { wait: 50 }, { key: 'Escape' }, { wait: 50 },
      { click: BOX }, { wait: 50 }, { key: 'Mod+Shift+G' }, { wait: 100 }, { key: 'Mod+Shift+P' }, { wait: 100 },
      { moveOn: 'hotkeys-reset-all' }, { wait: 600 }, { click: 'hotkeys-reset-all' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 },
      { click: 'hotkeys-reset-all' }, { wait: 300 }, { click: 'text:Reset all' }, { wait: 300 },
    ],
  },
];

const GUIDE = given({ agents: AGENTS, global: { artifacts: { designGuideChanges: [REWORDED, LEARNED] } } });
const notice: Walk[] = [
  {
    name: 'the menu of sounds by pointer',
    draw: 'notifications',
    steps: [
      { click: 'notify-sound-onAgentIdle' }, { wait: 200 }, { click: 'notify-sound-play-tick' }, { wait: 50 }, { click: 'notify-sound-option-rise' }, { wait: 200 },
      { click: 'notify-sound-onAgentIdle' }, { wait: 200 }, { press: 'page' }, { wait: 200 },
      { click: 'notify-sound-onSpawnStalled' }, { wait: 200 }, { click: 'notify-sound-onSpawnStalled' }, { wait: 200 },
      { click: 'notify-sound-onSpawnStalled' }, { wait: 200 }, { click: 'notify-sound-option-system' }, { wait: 200 },
    ],
  },
  {
    name: 'the menu of sounds by keys',
    draw: 'notifications',
    state: given({ global: { notifications: { sounds: { onAgentIdle: 'custom' }, customSounds: { onAgentIdle: 'doorbell.wav' } } } }),
    steps: [
      { moveOn: 'notify-sound-onAgentIdle' }, { wait: 600 }, { click: 'notify-sound-onAgentIdle' }, { wait: 200 },
      { key: 'ArrowDown' }, { wait: 50 }, { key: 'ArrowDown' }, { wait: 50 }, { key: 'ArrowUp' }, { wait: 50 }, { key: 'ArrowUp' }, { wait: 50 }, { key: 'ArrowUp' }, { wait: 50 },
      { key: 'Escape' }, { wait: 200 },
    ],
  },
  {
    name: 'a sound of your own',
    draw: 'notifications',
    answers: { 'notifications.pickSound': { ok: { status: 'refused', reason: 'Larger than 2 MB' } }, 'notifications.readSound': { ok: null } },
    steps: [
      { click: 'notify-sound-onAgentIdle' }, { wait: 200 }, { click: 'notify-sound-option-custom' }, { wait: 200 },
      { answers: { 'notifications.pickSound': { error: 'The disk is gone' } } }, { click: 'notify-sound-onAgentIdle' }, { wait: 200 }, { click: 'notify-sound-option-custom' }, { wait: 200 },
      { answers: { 'notifications.pickSound': { ok: { status: 'cancelled' } } } }, { click: 'notify-sound-onAgentIdle' }, { wait: 200 }, { click: 'notify-sound-option-custom' }, { wait: 200 },
      { answers: { 'notifications.pickSound': { ok: { status: 'picked', fileName: 'doorbell.wav' } } } }, { click: 'notify-sound-onAgentIdle' }, { wait: 200 }, { click: 'notify-sound-option-custom' }, { wait: 200 },
    ],
  },
  {
    name: 'the switches of notifications',
    draw: 'notifications',
    steps: [
      { click: 'setting-row-notifications.muted' }, { wait: 50 }, { click: 'setting-row-notifications.appBadge' }, { wait: 50 },
      { click: 'notify-channel-onAgentIdle-toast' }, { wait: 50 }, { click: 'notify-channel-onAgentIdle-desktop' }, { wait: 50 }, { moveOn: 'notify-sound-onAgentIdle' }, { wait: 600 },
    ],
  },
  {
    name: 'the agent that designs',
    draw: 'artifacts',
    state: given({ agents: [CLAUDE, { ...CODEX, kangenticMcp: 'per-session' }], global: { artifacts: { designAgent: { agent: 'claude', permissionMode: 'plan' } } } }),
    steps: [
      { click: 'design-agent-setting-permission' }, { wait: 200 }, { click: 'design-agent-setting-permission-option-acceptEdits' }, { wait: 200 },
      { click: 'design-agent-setting-agent' }, { wait: 200 }, { click: 'design-agent-setting-agent-option-codex' }, { wait: 200 },
      { click: 'css:button[aria-label="Clear"]' }, { wait: 200 }, { press: 'page' }, { wait: 200 }, { moveOn: 'text:Delete' }, { wait: 600 }, { click: 'text:Delete' }, { wait: 50 },
    ],
  },
  {
    name: 'the changes of the design guide',
    draw: 'artifacts',
    state: GUIDE,
    steps: [
      { click: 'design-guide-expand' }, { wait: 300 }, { moveOn: 'design-guide-undo' }, { wait: 600 }, { click: 'design-guide-undo' }, { wait: 100 },
      { key: 'Escape' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, { click: 'design-guide-dialog-save' }, { wait: 300 },
    ],
  },
  {
    name: 'the text of the design guide',
    draw: 'artifacts',
    state: given({ global: { artifacts: { designGuideChanges: [DROPPED] } } }),
    steps: [
      { click: 'design-guide-expand' }, { wait: 300 }, { click: 'design-guide-view-text' }, { wait: 100 }, { click: 'design-guide-dialog-field' }, { type: 'One rule.\n\nAnother one.' }, { wait: 100 },
      { click: 'design-guide-view-changes' }, { wait: 100 }, { click: 'design-guide-dialog-save' }, { wait: 300 },
    ],
  },
  {
    name: 'the design guide as it came',
    draw: 'artifacts',
    state: GUIDE,
    steps: [
      { click: 'design-guide-reset' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 }, { click: 'design-guide-reset' }, { wait: 300 },
      { click: 'design-guide-reset-confirm-confirm' }, { wait: 300 }, { click: 'design-guide-expand' }, { wait: 300 }, { click: 'design-guide-dialog-cancel' }, { wait: 300 },
    ],
  },
];

const THREE = given({ ...OPEN, shortcuts: [EDITOR, TERMINAL, MINE] });
const NO_IDS = given({ ...OPEN, shortcuts: [EDITOR, { ...TERMINAL, id: 'editor' }, { label: 'Loose', command: 'echo loose', source: 'team' }] });
const BOARD_ROW = 'board-prompt-summary-starter:review-board';
const lists: Walk[] = [
  {
    name: 'a shortcut is changed',
    draw: 'shortcuts',
    state: THREE,
    steps: [
      { click: 'shortcut-summary-editor' }, { wait: 100 }, { click: 'shortcut-label' }, { type: 'Open the editor' }, { key: 'Enter' }, { wait: 100 },
      { click: 'shortcut-command' }, { type: 'code --wait' }, { wait: 100 }, { key: 'Enter' }, { wait: 100 },
      { click: 'shortcut-variable-trigger' }, { wait: 200 }, { key: 'Escape' }, { wait: 200 }, { moveOn: 'text:Personal' }, { wait: 600 }, { click: 'text:Personal' }, { wait: 100 },
      { click: 'shortcut-duplicate-editor' }, { wait: 100 }, { click: 'shortcut-summary-id-1' }, { wait: 100 }, { click: 'shortcut-delete-editor' }, { wait: 100 },
    ],
  },
  {
    name: 'a shortcut is added',
    draw: 'shortcuts',
    state: THREE,
    steps: [
      { click: 'add-shortcut' }, { wait: 100 }, { type: 'Half done' }, { click: 'shortcut-command' }, { wait: 50 }, { click: 'add-shortcut' }, { wait: 100 },
      { click: 'css:[data-testid^="shortcut-summary-id-"]' }, { wait: 100 }, { click: 'shortcut-command' }, { type: 'echo' }, { wait: 50 }, { key: 'Enter' }, { wait: 100 },
      { click: 'shortcut-command' }, { type: '' }, { key: 'Enter' }, { wait: 100 }, { click: 'shortcut-summary-terminal' }, { wait: 100 },
    ],
  },
  {
    name: 'the icon of a shortcut',
    draw: 'shortcuts',
    state: THREE,
    steps: [
      { click: 'shortcut-summary-editor' }, { wait: 100 }, { moveOn: 'shortcut-icon' }, { wait: 600 }, { click: 'shortcut-icon' }, { wait: 600 }, { type: 'rocket' }, { wait: 300 },
      { click: 'css:[aria-label="Rocket"]' }, { wait: 300 },
    ],
  },
  {
    name: 'shortcuts written by hand',
    draw: 'shortcuts',
    state: NO_IDS,
    steps: [{ click: 'shortcut-summary-id-2' }, { wait: 100 }, { click: 'shortcut-command' }, { type: 'echo two' }, { key: 'Enter' }, { wait: 100 }],
  },
  {
    name: 'shortcuts that cannot be written',
    draw: 'shortcuts',
    state: THREE,
    answers: { 'boardConfig.setShortcuts': { error: 'The file could not be read.' } },
    steps: [
      { click: 'shortcut-summary-editor' }, { wait: 100 }, { click: 'text:Personal' }, { wait: 100 },
      { answers: { 'boardConfig.setShortcuts': { ok: null } } }, { click: 'shortcut-label' }, { press: 'page' }, { wait: 100 },
    ],
  },
  {
    name: 'a shortcut is dragged',
    draw: 'shortcuts',
    state: THREE,
    steps: [
      { down: 'shortcut-grip-mine' }, { moveTo: [0, -12] }, { wait: 100 }, { moveInto: 'shortcut-row-editor' }, { wait: 300 }, { up: true }, { wait: 400 },
      { key: 'Enter' }, { wait: 100 },
    ],
  },
  {
    name: 'a shortcut is moved by keys',
    draw: 'shortcuts',
    state: THREE,
    steps: [
      { tabTo: 'shortcut-grip-editor' }, { wait: 50 }, { key: 'Space' }, { wait: 100 }, { key: 'ArrowDown' }, { wait: 300 }, { key: 'Space' }, { wait: 400 },
      { key: 'Space' }, { wait: 100 }, { key: 'ArrowUp' }, { wait: 300 }, { key: 'Escape' }, { wait: 400 },
    ],
  },
  {
    name: 'a prompt is added, copied and removed',
    draw: 'boardPrompts',
    state: given(OPEN),
    steps: [
      { wait: 100 }, { click: 'board-prompt-new' }, { wait: 100 }, { type: 'Weekly review' }, { click: 'board-prompt-body' }, { wait: 50 }, { type: 'Look at the week.' }, { click: 'board-prompt-name' }, { wait: 100 },
      { click: 'board-prompt-duplicate-id-1' }, { wait: 100 }, { click: 'board-prompt-delete-id-2' }, { wait: 300 }, { click: 'board-prompt-delete-confirm-cancel' }, { wait: 300 },
      { click: 'board-prompt-delete-id-2' }, { wait: 300 }, { click: 'board-prompt-delete-confirm-confirm' }, { wait: 300 },
    ],
  },
  {
    name: 'a starter is changed',
    draw: 'boardPrompts',
    state: given(OPEN),
    steps: [
      { wait: 100 }, { tabTo: 'board-prompt-name-starter:review-board' }, { key: 'Enter' }, { wait: 100 }, { click: 'board-prompt-body' }, { type: 'Check the board.' }, { wait: 50 }, { click: 'text:Personal' }, { wait: 100 },
      { click: 'board-prompt-name' }, { type: '' }, { key: 'Enter' }, { wait: 100 }, { click: BOARD_ROW }, { wait: 100 },
      { click: 'board-prompt-name' }, { type: 'Right-size models' }, { key: 'Enter' }, { wait: 100 }, { click: 'board-prompt-name' }, { type: 'Mine' }, { key: 'Enter' }, { wait: 100 }, { click: BOARD_ROW }, { wait: 100 },
    ],
  },
  {
    name: 'the presets',
    draw: 'boardPrompts',
    state: given({ ...OPEN, prompts: PROMPTS }),
    steps: [
      { wait: 100 }, { click: 'board-prompt-presets' }, { wait: 200 }, { click: 'board-prompt-preset-review-board' }, { wait: 200 }, { key: 'Escape' }, { wait: 200 },
      { click: 'board-prompt-presets' }, { wait: 200 }, { press: 'page' }, { wait: 200 }, { click: 'board-prompt-presets' }, { wait: 200 }, { click: 'board-prompt-preset-review-backlog' }, { wait: 300 },
    ],
  },
  {
    name: 'a prompt is dragged',
    draw: 'boardPrompts',
    state: given(OPEN),
    steps: [
      { wait: 100 }, { down: 'board-prompt-grip-starter:review-backlog' }, { moveTo: [0, -12] }, { wait: 100 }, { moveInto: 'board-prompt-row-starter:review-board' }, { wait: 300 }, { up: true }, { wait: 400 },
      { answers: { 'boardConfig.applyPromptChange': { error: 'The board file is not writable.' } } },
      { down: 'board-prompt-grip-starter:review-board' }, { moveTo: [0, -12] }, { wait: 100 }, { moveInto: 'board-prompt-row-starter:review-backlog' }, { wait: 300 }, { up: true }, { wait: 400 },
    ],
  },
  {
    name: 'prompts that cannot be written or read',
    draw: 'boardPrompts',
    state: given(OPEN),
    answers: { 'boardConfig.applyPromptChange': { after: 100, ok: { ok: false, reason: 'stale' } } },
    steps: [
      { wait: 100 }, { click: BOARD_ROW }, { wait: 100 }, { click: 'board-prompt-body' }, { type: 'Another text.' }, { click: 'text:Personal' }, { wait: 50 }, { wait: 300 },
    ],
  },
];

export const walks: Walk[] = [...looks(plainTabs), ...looks(configTabs), ...looks(agentTab), ...looks(lookTabs), ...looks(noticeTabs), ...looks(listTabs), ...plain, ...config, ...agent, ...look, ...notice, ...lists];

/**
 * What `scripts/port-walk.ts` plays on the tabs of the original and on the port's. Each state of `fixtures/record/` is
 * looked at once, for its places and styles. The other walks are from the cases of the specs in `tests/ui/`.
 */
import type { State, Step, Walk } from '../../../../../../../scripts/port-walk';
import { ANSWERING, CLAUDE_CARD, KEY_CARD, MANUAL, ONE, PLAIN, REFUSED, TWO, account, accountTabs, accounts, card } from '../../fixtures/record/account-tabs';
import { AGENTS, CLAUDE, CODEX, OPENCODE } from '../../fixtures/record/agents';
import { agentTab, starting } from '../../fixtures/record/agent-tab';
import { configTabs } from '../../fixtures/record/config-tabs';
import { NEMOTRON, PARAKEET, dictationTab, info, on, progress } from '../../fixtures/record/dictation-tab';
import { FONTS, lookTabs } from '../../fixtures/record/look-tabs';
import { PIXEL, SOME, VIEWER, bridge, mobileTab, phone, status } from '../../fixtures/record/mobile-tab';
import { DROPPED, LEARNED, REWORDED, noticeTabs } from '../../fixtures/record/notice-tabs';
import { EDITOR, MINE, PROMPTS, TERMINAL, listTabs } from '../../fixtures/record/list-tabs';
import { plainTabs } from '../../fixtures/record/plain-tabs';
import { BUILD, CHANGED, FOUND, LAB, host, sshTab } from '../../fixtures/record/ssh-tab';
import { OPEN, PROJECTS, project, type TabState } from '../../fixtures/record/state';

const given = (state: TabState): State => state as State;
/** The walk server is a development build, where the original's Developer tab also has tools that are not of this crate. */
const NOT_HERE = new Set(['developer']);
/** What the walk server's original is, for the port: the Hotkeys tab lists the keys of developers then, and Mobile Devices the local relay. */
const IN_DEVELOPMENT: State = { isDev: true };
const looks = (states: [string, TabState][]): Walk[] => states
  .map(([draw, state], index): Walk => ({ name: `look ${draw} ${index}`, draw, state: ['hotkeys', 'mobile'].includes(draw) ? { ...given(state), ...IN_DEVELOPMENT } : given(state) }))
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
    name: 'another language asks for a restart',
    draw: 'language',
    answers: {
      'language.getInfo': { ok: { shippedLocales: ['en', 'zh-CN', 'zh-TW', 'fr'], osLocale: 'en', suggestion: null, locale: 'en' } },
      'language.setLanguageAndRestart': { error: 'the app is busy', after: 200 },
    },
    steps: [
      { wait: 50 }, { click: 'display-language-toggle' }, { wait: 100 }, { click: 'display-language-option-fr' }, { wait: 300 }, { click: 'language-restart-confirm-cancel' }, { wait: 400 },
      { click: 'display-language-toggle' }, { wait: 100 }, { click: 'display-language-option-zh-CN' }, { wait: 300 }, { click: 'language-restart-confirm-confirm' }, { wait: 50 }, { wait: 600 },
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
    name: 'the agents of another project are asked for again when its paths or the settings of the person are saved',
    draw: 'agent',
    state: given(TWO),
    answers: { 'agents.list': { ok: AGENTS } },
    steps: [
      { wait: 200 }, { click: 'agent-permission-mode' }, { wait: 100 }, { click: 'agent-permission-mode-option-plan' }, { wait: 200 },
      { click: 'agent-cli-path-claude' }, { type: 'C:\\no' }, { wait: 200 },
      { click: 'agent-permission-mode' }, { wait: 100 }, { click: 'agent-permission-mode-option-default' }, { wait: 200 },
      { set: { global: { autoUpdate: false } } }, { wait: 200 },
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
    name: 'what is typed and not saved goes away',
    draw: 'agent',
    state: given(starting('opencode', { overrides: { agent: { execution: { opencode: { mode: 'remote', workingDirectory: '/srv' } }, cliPaths: { opencode: 'C:\\old' } } } })),
    answers: { 'config.set': { error: 'The disk is full' }, 'config.setProjectOverridesByPath': { error: 'The disk is full' }, 'agents.list': { ok: AGENTS } },
    steps: [
      ...['agent-cli-path-opencode', 'execution-server-url-opencode', 'execution-server-username-opencode', 'execution-server-password-opencode', 'execution-working-directory-opencode']
        .flatMap((field): Step[] => [{ click: field }, { type: 'x' }, { wait: 100 }]),
      // One that takes a while to be saved.
      { answers: { 'config.setProjectOverridesByPath': { ok: { persisted: true }, after: 200 } } }, { click: 'agent-cli-path-opencode' }, { type: 'C:\\new' }, { wait: 50 }, { wait: 300 },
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
    name: 'a size with a zero before it',
    draw: 'terminal',
    steps: [
      { click: SIZE }, { type: '014' }, { wait: 50 }, { press: 'page' }, { wait: 50 }, { set: { global: { terminal: { fontSize: 20 } } } }, { wait: 50 },
      { click: SIZE }, { type: '016' }, { wait: 50 }, { press: 'page' }, { wait: 50 },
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
    name: 'the colors of the terminal under a theme nobody knows',
    draw: 'terminal',
    state: given({ global: { theme: 'gone', terminal: { colors: { background: '#ff0000' } } } }),
    steps: [
      { click: 'terminal-color-swatch-background' }, { wait: 100 }, { click: 'css:.grid-cols-6 > button@1' }, { wait: 100 },
      { click: 'terminal-color-swatch-cursor' }, { wait: 100 },
    ],
  },
  {
    name: 'a hotkey is bound to the keys it has',
    draw: 'hotkeys',
    state: { ...given({ global: { hotkeyOverrides: { 'view.toggleSidebar': 'Mod+Shift+G' } } }), ...IN_DEVELOPMENT },
    answers: { 'keybindings.probeGlobal': { ok: { 'Mod+Shift+G': 'available' } } },
    steps: [
      { wait: 50 }, { click: BOX }, { wait: 50 }, { key: 'Mod+Shift+G' }, { wait: 100 }, { set: { global: { autoUpdate: false } } }, { wait: 100 },
    ],
  },
  {
    name: 'a hotkey is bound again',
    draw: 'hotkeys',
    state: { ...given({ global: { hotkeyOverrides: { 'session.cycleNext': 'F9' } } }), ...IN_DEVELOPMENT },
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
    name: 'a shortcut that is not saved yet changes its scope',
    draw: 'shortcuts',
    state: given({ ...OPEN, shortcuts: [EDITOR, MINE] }),
    steps: [
      { click: 'add-shortcut' }, { wait: 100 }, { click: 'text:Personal' }, { wait: 100 }, { click: 'text:Team' }, { wait: 100 }, { key: 'ArrowRight' }, { wait: 100 },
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
    name: 'the icon of a prompt',
    draw: 'boardPrompts',
    state: given(OPEN),
    steps: [
      { wait: 100 }, { click: BOARD_ROW }, { wait: 100 }, { click: 'board-prompt-icon' }, { wait: 600 }, { type: 'rocket' }, { wait: 300 },
      { click: 'css:[aria-label="Rocket"]' }, { wait: 300 },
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

const STATUS = {
  indexingEnabled: true, semantic: 'hybrid', activeBackend: 'DirectML (GPU)',
  model: { id: 'granite-r2', displayName: 'Granite R2', tier: 'best', approxSizeMb: 110, dimensions: 384, state: 'ready' },
  sources: { conversations: { count: 1002, percent: 40, minutesLeft: 5 }, tasks: { count: 684, percent: null, minutesLeft: null }, commits: { count: 0, percent: null, minutesLeft: null } },
  summaries: { written: 200, finishedTasks: 674, skipped: 0, state: 'retrying', retryInMs: 300_000, minutesLeft: null, writtenWith: [], choice: null, awaitingRewrite: 0 },
  code: { state: 'indexing', files: 1488, passages: 12186, embedded: 4210, minutesLeft: 150 },
};
const REBUILD = 'knowledge-graph-rebuild-index';
const MENU = 'account-menu';
const accountRow = (id: string) => `css:[data-testid="account-row-${id}"]`;
const grip = (id: string) => `${accountRow(id)} [aria-label="Reorder"]`;
const listed = (...cards: object[]) => ({ ok: { cards, checked: true, removedNames: {} } });
const graphAndAccounts: Walk[] = [
  {
    name: 'what the index holds',
    draw: 'knowledgeGraph',
    state: given(ANSWERING),
    answers: { 'knowledgeGraph.getStatus': { ok: STATUS } },
    steps: [
      { wait: 200 }, { click: 'setting-row-knowledgeGraph.taskSummaries' }, { wait: 100 }, { click: 'setting-row-knowledgeGraph.sourceCode' }, { wait: 100 },
      { click: 'embedding-model-bge-small' }, { wait: 100 }, { click: 'knowledge-graph-acceleration-cpu' }, { wait: 100 }, { click: 'embedding-model-license-link' }, { wait: 100 },
    ],
  },
  {
    name: 'what a source of the index is',
    draw: 'knowledgeGraph',
    state: given(ANSWERING),
    steps: [{ moveOn: 'css:[data-testid="index-source-summaries"] button[aria-label^="About "]' }, { wait: 600 }],
  },
  {
    name: 'a model that failed, and one that does not run',
    draw: 'knowledgeGraph',
    state: given(ANSWERING),
    answers: { 'knowledgeGraph.getStatus': { ok: { ...STATUS, semantic: 'error', workerError: 'exit 5', model: { ...STATUS.model, state: 'error' } } } },
    steps: [
      { wait: 200 }, { answers: { 'knowledgeGraph.getStatus': { ok: { ...STATUS, model: { ...STATUS.model, state: 'downloading', progress: 0.42 } } } } }, { wait: 1700 },
    ],
  },
  {
    name: 'the graph and the index are switched',
    draw: 'knowledgeGraph',
    state: given(ANSWERING),
    steps: [
      { click: 'css:[role="switch"][aria-label="Index"]' }, { wait: 100 }, { click: 'css:[role="switch"][aria-label="Knowledge Graph"]' }, { wait: 100 },
      { click: 'css:[role="switch"][aria-label="Knowledge Graph"]' }, { wait: 100 },
    ],
  },
  {
    name: 'a rebuild asks first',
    draw: 'knowledgeGraph',
    state: given(ANSWERING),
    answers: { 'knowledgeGraph.rebuildPlan': { ok: { summariesToRewrite: 674 }, after: 100 }, 'knowledgeGraph.rebuildIndex': { ok: { summariesToRewrite: 674 }, after: 100 } },
    steps: [
      { click: REBUILD }, { wait: 50 }, { wait: 400 }, { click: 'rebuild-confirm-cancel' }, { wait: 300 },
      { click: REBUILD }, { wait: 400 }, { click: 'rebuild-confirm-confirm' }, { wait: 300 }, { wait: 1500 },
    ],
  },
  {
    name: 'a rebuild that fails',
    draw: 'knowledgeGraph',
    state: given(ANSWERING),
    answers: { 'knowledgeGraph.rebuildPlan': { error: 'The disk is full' } },
    steps: [
      { click: REBUILD }, { wait: 100 }, { answers: { 'knowledgeGraph.rebuildPlan': { ok: { summariesToRewrite: 0 } }, 'knowledgeGraph.rebuildIndex': { error: 'The disk is full' } } },
      { click: REBUILD }, { wait: 100 }, { wait: 1400 },
    ],
  },
  {
    name: 'the accounts are switched and removed from their menus',
    draw: 'accounts',
    state: given(accounts([CLAUDE_CARD])),
    steps: [
      { wait: 50 }, { click: `${accountRow('three')} [data-testid="${MENU}"]` }, { wait: 200 }, { key: 'Escape' }, { wait: 200 },
      { click: `${accountRow('three')} [data-testid="${MENU}"]` }, { wait: 200 }, { click: 'account-remove' }, { wait: 300 }, { click: 'account-remove-confirm-cancel' }, { wait: 300 },
      { click: `${accountRow('three')} [data-testid="${MENU}"]` }, { wait: 200 }, { click: 'account-remove' }, { wait: 300 }, { click: 'account-remove-confirm-confirm' }, { wait: 300 },
      { click: 'text:Manual' }, { wait: 100 }, { click: 'setting-row-accounts.autoSwitchAtLimit' }, { wait: 100 },
    ],
  },
  {
    name: 'an account is switched to, signed in again and tried again',
    draw: 'accounts',
    state: given(accounts([card('claude', [ONE, account('claude', 'free'), REFUSED, account('claude', 'three', { status: 'signed-out' })])])),
    answers: { 'accounts.switchTo': { error: 'The disk is full' }, 'accounts.checkPlan': { error: 'The disk is full' }, 'accounts.startLogin': { ok: { ok: false, reason: 'no-cli' } } },
    steps: [
      { wait: 50 }, { click: 'account-switch-to' }, { wait: 200 }, { click: 'account-try-again' }, { wait: 200 },
      { click: `${accountRow('three')} [data-testid="${MENU}"]` }, { wait: 200 }, { click: 'account-sign-in' }, { wait: 300 },
    ],
  },
  {
    name: 'an account is dragged',
    draw: 'accounts',
    state: given({ ...accounts([CLAUDE_CARD]), global: MANUAL }),
    answers: { 'accounts.list': listed(CLAUDE_CARD), 'accounts.refreshUsage': { ok: null } },
    steps: [
      { wait: 200 }, { answers: { 'accounts.list': listed(card('claude', [TWO, ONE])) } },
      { down: grip('one') }, { moveTo: [0, 12] }, { wait: 100 }, { moveInto: accountRow('two') }, { wait: 300 }, { up: true }, { wait: 1200 },
    ],
  },
  {
    name: 'an account is moved with the keyboard',
    draw: 'accounts',
    state: given({ ...accounts([CLAUDE_CARD]), global: MANUAL }),
    steps: [
      { wait: 100 }, { tabTo: grip('one') }, { key: ' ' }, { wait: 300 }, { key: 'ArrowDown' }, { wait: 400 }, { key: ' ' }, { wait: 1200 },
      { key: ' ' }, { wait: 300 }, { key: 'ArrowUp' }, { wait: 400 }, { key: 'Escape' }, { wait: 1200 },
    ],
  },
  {
    name: 'an account is added',
    draw: 'accounts',
    state: given(accounts([KEY_CARD, ...PLAIN])),
    answers: { 'accounts.addKeyFile': { ok: { ok: false, reason: 'no-keys' } }, 'accounts.startLogin': { ok: { ok: false, reason: 'no-cli' } } },
    steps: [
      { wait: 50 }, { click: 'accounts-add-codex' }, { wait: 100 }, { answers: { 'accounts.addKeyFile': { error: 'The disk is full' } } }, { click: 'accounts-add-codex' }, { wait: 100 },
      { click: 'accounts-add-more' }, { wait: 200 }, { key: 'Escape' }, { wait: 200 }, { click: 'accounts-add-more' }, { wait: 200 }, { click: 'accounts-add-droid' }, { wait: 300 },
    ],
  },
  {
    name: 'the usage is read',
    draw: 'accounts',
    state: given(accounts([card('claude', [ONE])], { usageReads: 1 })),
    steps: [{ wait: 50 }, { moveOn: 'accounts-usage-reading' }, { wait: 600 }],
  },
];

const ENDPOINT = 'css:input[aria-label="Cloud transcription endpoint"]';
const DICTATION_INFO = 'dictation.getInfo';
const BEST = info({ mode: 'accurate' });
const EVERY_MODEL = info({ mode: 'custom', liveModelId: PARAKEET, modelId: PARAKEET }, [PARAKEET]);
const CUSTOM = { mode: 'custom', liveModelId: PARAKEET, modelId: PARAKEET };
const dictation: Walk[] = [
  {
    name: 'dictation is switched on and off',
    draw: 'dictation',
    answers: { [DICTATION_INFO]: { ok: BEST, after: 100 } },
    steps: [
      { click: 'css:[role="switch"][aria-label="Voice dictation"]' }, { wait: 50 }, { wait: 200 }, { click: 'dictation-rebind-cta' }, { wait: 50 },
      { click: 'setting-row-dictation.autoSubmit' }, { wait: 50 }, { click: 'css:[role="switch"][aria-label="Voice dictation"]' }, { wait: 100 },
    ],
  },
  {
    name: 'the tips of the dictation tab',
    draw: 'dictation',
    state: given(on()),
    answers: { [DICTATION_INFO]: { ok: BEST } },
    steps: [
      { wait: 50 }, { moveOn: 'dictation-rebind-cta' }, { wait: 600 }, { moveOn: 'css:button[aria-label="About Push-to-talk"]' }, { wait: 600 },
      { moveOn: 'css:button[aria-label="About Refinement model"]' }, { wait: 600 }, { moveOn: 'dictation-license-link' }, { wait: 600 }, { click: 'dictation-license-link@1' }, { wait: 50 },
    ],
  },
  {
    name: 'the release buffer',
    draw: 'dictation',
    state: given(on()),
    steps: [{ focus: 'dictation-release-buffer' }, { type: '300' }, { wait: 50 }, { focus: 'dictation-release-buffer' }, { type: '0' }, { wait: 50 }],
  },
  {
    name: 'a release buffer that is not saved',
    draw: 'dictation',
    state: given(on()),
    answers: { 'config.set': { error: 'The disk is full' } },
    steps: [{ focus: 'dictation-release-buffer' }, { type: '300' }, { wait: 100 }],
  },
  {
    name: 'the models come one after the other',
    draw: 'dictation',
    state: given(on()),
    answers: { [DICTATION_INFO]: { ok: BEST } },
    steps: [
      { wait: 50 }, { set: given({ modelProgress: progress(NEMOTRON, { modelDownloadedBytes: 50, modelTotalBytes: 100 }) }) }, { wait: 400 },
      { answers: { [DICTATION_INFO]: { ok: info({ mode: 'accurate' }, [NEMOTRON]) } } },
      { set: given({ modelProgress: progress(PARAKEET, { modelDownloadedBytes: 10, modelTotalBytes: 100 }) }) }, { wait: 400 },
      { set: given({ modelProgress: progress(PARAKEET, { status: 'verifying' }) }) }, { wait: 400 },
      { set: given({ modelProgress: progress(PARAKEET, { status: 'error', error: 'No space left on device' }) }) }, { wait: 400 },
      { moveOn: 'css:button[aria-label="About Refinement model"]' }, { wait: 600 }, { set: given({ modelProgress: null }) }, { wait: 1200 },
    ],
  },
  {
    name: 'a preset, and then the own models',
    draw: 'dictation',
    state: given(on()),
    answers: { [DICTATION_INFO]: { ok: EVERY_MODEL } },
    steps: [
      { wait: 50 }, { click: 'dictation-preset-balanced' }, { wait: 100 }, { click: 'dictation-preset-custom' }, { wait: 100 },
      { choose: ['dictation-live-model-select', NEMOTRON] }, { wait: 100 }, { choose: ['dictation-final-model-select', 'none'] }, { wait: 100 },
      { choose: ['dictation-language-select', 'de'] }, { wait: 100 }, { click: 'dictation-preset-fast' }, { wait: 100 }, { key: 'ArrowLeft' }, { wait: 100 },
    ],
  },
  {
    name: 'the refinement in the cloud',
    draw: 'dictation',
    state: given(on(CUSTOM)),
    answers: { [DICTATION_INFO]: { ok: EVERY_MODEL } },
    steps: [
      { wait: 50 }, { choose: ['dictation-final-model-select', 'cloud'] }, { wait: 100 }, { focus: ENDPOINT }, { type: 'https://speech.example.com/v1' }, { wait: 50 },
      { focus: 'css:input[type="password"]' }, { type: 'a-key' }, { key: 'Enter' }, { wait: 50 },
      { choose: ['dictation-language-select', 'de'] }, { wait: 100 }, { choose: ['dictation-final-model-select', PARAKEET] }, { wait: 100 },
    ],
  },
  {
    name: 'a dictation that crashed',
    draw: 'dictation',
    state: given(on()),
    answers: { [DICTATION_INFO]: { ok: info({ mode: 'accurate' }, [], { workerUnavailable: true, workerError: 'exit code 3 (SIGSEGV)' }) } },
    steps: [{ wait: 50 }],
  },
  {
    name: 'a dictation that main says nothing about',
    draw: 'dictation',
    state: given(on()),
    answers: { [DICTATION_INFO]: { error: 'gone' } },
    steps: [{ wait: 50 }],
  },
  {
    name: 'a dictation with nothing to run',
    draw: 'dictation',
    state: given(on({ mode: 'custom', liveModelId: 'none', modelId: 'none' })),
    answers: { [DICTATION_INFO]: { ok: info({ mode: 'custom', liveModelId: 'none', modelId: 'none' }, [], { liveModels: [], finalModels: [] }) } },
    steps: [{ wait: 50 }],
  },
];

/** The bridge is on, with these phones, and main says the same of them. */
const paired = (phones: ReturnType<typeof phone>[], more: object = {}): Pick<Walk, 'state' | 'answers'> => ({
  state: { ...given(bridge(phones, more)), ...IN_DEVELOPMENT },
  answers: {
    'mobile.getStatus': { ok: status({ pairedDeviceCount: phones.length }) }, 'mobile.listDevices': { ok: phones },
    'mobile.startPairing': { ok: { qrUri: 'kangentic-pair://v1?relay=wss%3A%2F%2Frelay.mock.dev&key=feedfacecafebeef', expiresAt: '2026-11-02T09:10:00.000Z' } },
    'mobile.cancelPairing': { ok: null }, 'mobile.revokeDevice': { ok: null }, 'mobile.renameDevice': { ok: null }, 'mobile.setDeviceCapabilities': { ok: null },
  },
});
const told = (name: string, payload: unknown = null): Step => ({ set: { push: [[`mobile.${name}`, payload]] } });
const DIGITS = told('onPairingSas', { digits: '123456', phoneStaticPublicKeyHex: 'deadbeef' });
const mobile: Walk[] = [
  {
    name: 'the bridge goes off and on',
    draw: 'mobile',
    ...paired([PIXEL]),
    steps: [
      { wait: 50 }, { click: 'setting-row-mobileBridge.enabled' }, { wait: 100 }, { click: 'mobile-relay-docs-link' }, { wait: 50 }, { click: 'mobile-get-app-docs-link' }, { wait: 50 },
      { click: 'setting-row-mobileBridge.enabled' }, { wait: 100 },
    ],
  },
  {
    name: 'the relay changes and its address is typed',
    draw: 'mobile',
    ...paired([]),
    steps: [
      { wait: 50 }, { click: 'mobile-relay-mode-local' }, { wait: 100 }, { key: 'ArrowRight' }, { wait: 100 }, { key: 'ArrowRight' }, { wait: 100 },
      { focus: 'mobile-relay-url-input' }, { type: 'http://relay.mock.dev' }, { wait: 50 }, { focus: 'mobile-relay-test-connection' }, { wait: 100 },
      { focus: 'mobile-relay-url-input' }, { type: 'wss://relay.mock.dev' }, { wait: 50 }, { focus: 'mobile-relay-test-connection' }, { wait: 100 },
      { focus: 'mobile-relay-url-input' }, { type: '' }, { wait: 50 }, { focus: 'mobile-relay-mode-custom' }, { wait: 100 },
      { click: 'mobile-relay-mode-hosted' }, { wait: 100 }, { focus: 'mobile-relay-url-input' }, { focus: 'mobile-relay-mode-hosted' }, { wait: 100 },
    ],
  },
  {
    name: 'Enter saves the address of the relay',
    draw: 'mobile',
    ...paired([], { relayMode: 'custom', relayUrl: '' }),
    steps: [
      { wait: 50 }, { focus: 'mobile-relay-url-input' }, { type: 'http://relay.mock.dev' }, { key: 'Enter' }, { wait: 100 },
      { focus: 'mobile-relay-url-input' }, { type: 'wss://relay.mock.dev' }, { key: 'Enter' }, { wait: 100 },
    ],
  },
  {
    name: 'a relay is tested',
    draw: 'mobile',
    ...paired([]),
    steps: [
      { wait: 50 }, { answers: { 'mobile.testRelay': { ok: { reachable: true, version: '0.4.0', latencyMs: 42 }, after: 300 } } },
      { click: 'mobile-relay-test-connection' }, { wait: 50 }, { wait: 500 }, { moveOn: 'mobile-relay-test-result' }, { wait: 1200 },
      { answers: { 'mobile.testRelay': { ok: { reachable: false, reason: 'connect ECONNREFUSED' } } } },
      { click: 'mobile-relay-test-connection' }, { wait: 100 }, { moveOn: 'mobile-relay-test-result' }, { wait: 1200 },
      { click: 'mobile-relay-mode-custom' }, { wait: 100 },
    ],
  },
  {
    name: 'the relay changes while its test runs',
    draw: 'mobile',
    ...paired([], { relayMode: 'custom', relayUrl: 'wss://relay-one.mock.dev/' }),
    steps: [
      { wait: 50 }, { answers: { 'mobile.testRelay': { ok: { reachable: false, reason: 'STALE' }, after: 400 } } }, { click: 'mobile-relay-test-connection' }, { wait: 50 },
      { focus: 'mobile-relay-url-input' }, { type: 'wss://relay-two.mock.dev' }, { wait: 50 }, { wait: 600 },
    ],
  },
  {
    name: 'a phone is paired',
    draw: 'mobile',
    ...paired([]),
    steps: [
      { wait: 50 }, { click: 'mobile-pair-start' }, { wait: 200 }, { click: 'text:Copy pairing link' }, { wait: 100 }, { wait: 2500 }, DIGITS, { wait: 100 },
      { answers: { 'mobile.listDevices': { ok: [PIXEL] }, 'mobile.getStatus': { ok: status({ pairedDeviceCount: 1 }) } } },
      told('onPairingConfirmed', { deviceId: PIXEL.deviceId, displayName: 'Pixel 9' }), { wait: 50 }, told('onStateChanged'), { wait: 200 }, { wait: 3500 },
    ],
  },
  {
    name: 'a pairing is called off, fails and cannot start',
    draw: 'mobile',
    ...paired([VIEWER]),
    steps: [
      { wait: 50 }, { click: 'mobile-pair-start' }, { wait: 200 }, { click: 'text:Cancel' }, { wait: 100 },
      { click: 'mobile-pair-start' }, { wait: 200 }, DIGITS, { wait: 50 }, { click: 'text:Cancel' }, { wait: 100 },
      { click: 'mobile-pair-start' }, { wait: 200 }, told('onPairingEnded', { reason: 'Nobody sees this.', kind: 'cancelled' }), { wait: 100 },
      { click: 'mobile-pair-start' }, { wait: 200 }, told('onPairingEnded', { reason: 'The code ran out.', kind: 'failed' }), { wait: 100 },
      { answers: { 'mobile.startPairing': { error: "Error invoking remote method 'mobile:startPairing': RelayDialError: Relay connection closed before it opened" } } },
      { click: 'mobile-pair-start' }, { wait: 200 },
    ],
  },
  {
    name: 'the tips of a phone',
    draw: 'mobile',
    ...paired([VIEWER, SOME]),
    steps: [
      { wait: 50 }, { moveOn: 'mobile-device-connection-since' }, { wait: 1200 }, { moveOn: 'mobile-device-edit' }, { wait: 1200 }, { moveOn: 'mobile-device-revoke' }, { wait: 1200 },
      { moveOn: 'mobile-device-permission-count' }, { wait: 1200 }, { moveOn: 'mobile-device-access-view' }, { wait: 1200 },
    ],
  },
  {
    name: 'a level applies at once, and a refused one does not',
    draw: 'mobile',
    ...paired([PIXEL]),
    steps: [
      { wait: 50 }, { click: 'mobile-device-access-full' }, { wait: 100 },
      { answers: { 'mobile.listDevices': { ok: [{ ...PIXEL, capabilities: VIEWER.capabilities, accessLevel: 'view' }] } } }, { click: 'mobile-device-access-view' }, { wait: 200 },
      { answers: { 'mobile.setDeviceCapabilities': { error: 'stub rejection' } } }, { click: 'mobile-device-access-full' }, { wait: 200 },
    ],
  },
  {
    name: 'a phone gets a name and its own permissions',
    draw: 'mobile',
    ...paired([PIXEL, SOME]),
    steps: [
      { wait: 50 }, { click: 'mobile-device-edit' }, { wait: 200 }, { focus: 'edit-phone-name' }, { type: 'Work phone' }, { wait: 50 },
      { click: 'edit-phone-section-toggle-control' }, { wait: 50 }, { click: 'edit-phone-permission-read-diff' }, { wait: 50 }, { click: 'edit-phone-access-full' }, { wait: 50 },
      { click: 'edit-phone-permission-move-task' }, { wait: 50 },
      { answers: { 'mobile.listDevices': { ok: [{ ...PIXEL, displayName: 'Work phone', capabilities: SOME.capabilities, accessLevel: 'custom' }, SOME] } } },
      { click: 'edit-phone-save' }, { wait: 400 },
    ],
  },
  {
    name: 'the dialog of a phone closes without a change',
    draw: 'mobile',
    ...paired([PIXEL]),
    steps: [
      { wait: 50 }, { click: 'mobile-device-access-custom' }, { wait: 200 }, { click: 'edit-phone-cancel' }, { wait: 400 }, { click: 'mobile-device-edit' }, { wait: 200 },
      { focus: 'edit-phone-name' }, { type: 'Not kept' }, { wait: 50 }, { key: 'Escape' }, { wait: 400 }, { click: 'mobile-device-edit' }, { wait: 200 },
      { focus: 'edit-phone-name' }, { type: '  ' }, { key: 'Enter' }, { wait: 400 },
    ],
  },
  {
    name: 'a phone that cannot be saved keeps its dialog',
    draw: 'mobile',
    ...paired([PIXEL]),
    steps: [
      { wait: 50 }, { answers: { 'mobile.renameDevice': { error: 'stub rejection', after: 200 } } }, { click: 'mobile-device-edit' }, { wait: 200 }, { focus: 'edit-phone-name' }, { type: 'Renamed' },
      { click: 'edit-phone-save' }, { wait: 50 }, { wait: 400 }, { answers: { 'mobile.listDevices': { ok: [] } } }, told('onStateChanged'), { wait: 400 },
    ],
  },
  {
    name: 'a phone is revoked',
    draw: 'mobile',
    ...paired([PIXEL, VIEWER]),
    steps: [
      { wait: 50 }, { click: 'mobile-device-revoke' }, { wait: 200 }, { click: 'text:Cancel' }, { wait: 400 }, { click: 'mobile-device-revoke' }, { wait: 200 },
      { answers: { 'mobile.listDevices': { ok: [VIEWER] }, 'mobile.getStatus': { ok: status({ pairedDeviceCount: 1 }) } } }, { click: 'text:Revoke' }, { wait: 400 },
    ],
  },
];

const LAB_KEY = { hostname: 'lab.example.com', port: 22, keyType: 'ssh-ed25519', fingerprint: 'SHA256:Zk3Qn8vL0t1mXq5bPcR7yHdE2uWf9aJsKoT4iVgN6xA' };
const KEY_FILE = 'C:\\Users\\dev\\.ssh\\id_ed25519';
/** Main says these hosts, and answers the rest as it does when all goes well. */
const reached = (hosts: ReturnType<typeof host>[], more: Walk['answers'] = {}, state: TabState = {}): Pick<Walk, 'state' | 'answers'> => ({
  state: given(state),
  answers: {
    'ssh.listHosts': { ok: hosts }, 'ssh.detectClient': { ok: FOUND },
    'ssh.listConfigHosts': { ok: [{ alias: 'build-box', hostName: 'build.example.com', user: 'dev' }, { alias: 'gpu-rig', hostName: 'gpu.example.com', user: null }, { alias: 'gpu-spare', hostName: null, user: null }] },
    'ssh.hostProgram': { ok: { version: '0.52.0', appVersion: '0.53.0', startedAt: '2026-11-01T12:00:00.000Z', liveSessions: 1, installedVersions: ['0.52.0'] } },
    'ssh.probeHostKey': { ok: LAB_KEY }, 'ssh.addHost': { ok: LAB }, 'ssh.updateHost': { ok: LAB }, 'ssh.removeHost': { ok: null }, 'ssh.reconnectHost': { ok: LAB },
    'ssh.clearHostData': { ok: { foldersLeft: [{ path: 'C:\\Users\\dev\\left', reported: false }] } }, 'ssh.checkKeyFile': { ok: null }, 'ssh.trustNewKey': { ok: LAB },
    'ssh.probeChangedKey': { ok: { ...LAB_KEY, previousFingerprint: 'SHA256:b7Hc1nUe5oYw2DpQzR8kLm0XjVt3sAiG9fKq4NxE6yM' } },
    'dialog.selectFile': { ok: KEY_FILE }, 'shell.showItemInFolder': { ok: null }, 'projects.list': { ok: state.projects ?? [] }, ...more,
  },
});
const ON_LAB = [PROJECTS[0], project('two', 'Beta', { remote: { hostId: 'lab', path: '/home/dev/beta' } }), project('three', 'Gamma', { remote: { hostId: 'lab', path: '/home/dev/gamma' } })];
const DETAILS: Step[] = [
  { wait: 100 }, { click: 'ssh-add-host' }, { wait: 100 }, { type: 'Lab' }, { focus: 'ssh-add-destination' }, { type: 'dev@lab.example.com' }, { wait: 50 },
];
const TO_SIGN_IN: Step[] = [...DETAILS, { click: 'ssh-add-continue' }, { wait: 100 }, { click: 'ssh-add-trust-accept' }, { wait: 100 }];
const ssh: Walk[] = [
  {
    name: 'a host is added step by step',
    draw: 'ssh',
    ...reached([]),
    steps: [
      ...DETAILS, { answers: { 'ssh.probeHostKey': { ok: LAB_KEY, after: 200 } } }, { click: 'ssh-add-continue' }, { wait: 50 }, { wait: 300 }, { click: 'ssh-add-trust-accept' }, { wait: 100 },
      { answers: { 'ssh.addHost': { ok: LAB, after: 200 }, 'ssh.listHosts': { ok: [LAB] } } }, { click: 'ssh-add-submit' }, { wait: 50 }, { wait: 400 },
    ],
  },
  {
    name: 'the three ways to sign in and their tips',
    draw: 'ssh',
    ...reached([]),
    steps: [
      ...TO_SIGN_IN, { moveOn: 'ssh-signin-config' }, { wait: 1200 }, { click: 'ssh-signin-key-file' }, { wait: 100 }, { moveOn: 'ssh-signin-key-file' }, { wait: 1200 },
      { click: 'ssh-add-key-choose' }, { wait: 200 }, { click: 'ssh-signin-password' }, { wait: 100 }, { moveOn: 'ssh-signin-password' }, { wait: 1200 },
      { key: 'ArrowLeft' }, { wait: 100 }, { key: 'ArrowLeft' }, { wait: 100 },
    ],
  },
  {
    name: 'a key file that is refused',
    draw: 'ssh',
    ...reached([], { 'ssh.checkKeyFile': { error: 'That key has a passphrase, and Kangentic never asks for one.' } }),
    steps: [...TO_SIGN_IN, { click: 'ssh-signin-key-file' }, { wait: 100 }, { focus: 'ssh-add-key-path' }, { type: '/typed/by/hand' }, { wait: 50 }, { click: 'ssh-add-key-choose' }, { wait: 200 }],
  },
  {
    name: 'a refused password is dropped',
    draw: 'ssh',
    ...reached([], { 'ssh.addHost': { error: 'Permission denied (password).', after: 200 } }),
    steps: [...TO_SIGN_IN, { click: 'ssh-signin-password' }, { wait: 100 }, { focus: 'ssh-add-password' }, { type: 'wrong' }, { wait: 50 }, { key: 'Enter' }, { wait: 50 }, { wait: 400 }, { key: 'Enter' }, { wait: 100 }],
  },
  {
    name: 'a host out of reach keeps the form, and Cancel clears it',
    draw: 'ssh',
    ...reached([], { 'ssh.probeHostKey': { error: 'ssh: connect to host lab port 22: Connection timed out', after: 200 } }),
    steps: [
      ...DETAILS, { key: 'Enter' }, { wait: 50 }, { wait: 400 }, { click: 'ssh-add-continue' }, { wait: 50 }, { click: 'ssh-add-cancel' }, { wait: 400 }, { click: 'ssh-add-host' }, { wait: 100 },
    ],
  },
  {
    name: 'names from the SSH config are suggested',
    draw: 'ssh',
    ...reached([]),
    steps: [
      { wait: 100 }, { click: 'ssh-add-host' }, { wait: 100 }, { type: 'Lab' }, { focus: 'ssh-add-destination' }, { wait: 50 }, { type: 'g' }, { wait: 300 },
      { key: 'ArrowDown' }, { key: 'ArrowDown' }, { key: 'ArrowUp' }, { wait: 50 }, { key: 'Enter' }, { wait: 300 }, { type: 'b' }, { wait: 300 }, { key: 'Escape' }, { wait: 300 },
      { type: 'bu' }, { wait: 300 }, { click: 'ssh-add-destination-suggestion' }, { wait: 300 },
    ],
  },
  {
    name: 'what the parts of a row are called',
    draw: 'ssh',
    ...reached([CHANGED, LAB]),
    steps: [
      { wait: 100 }, { moveOn: 'ssh-host-trust-new-key' }, { wait: 1200 }, { moveOn: 'ssh-host-reconnect' }, { wait: 1200 }, { moveOn: 'ssh-host-edit' }, { wait: 1200 }, { moveOn: 'ssh-host-remove' }, { wait: 1200 },
      { moveOn: 'ssh-host-destination' }, { wait: 1200 }, { moveOn: 'ssh-host-connection-since' }, { wait: 1200 },
    ],
  },
  {
    name: 'a host is reached again, or not',
    draw: 'ssh',
    ...reached([BUILD], { 'ssh.reconnectHost': { error: 'no route to host' } }),
    steps: [
      { wait: 100 }, { click: 'ssh-host-reconnect' }, { wait: 100 }, { answers: { 'ssh.reconnectHost': { ok: LAB }, 'ssh.listHosts': { ok: [{ ...BUILD, state: 'connected', detail: null }] } } },
      { click: 'ssh-host-reconnect' }, { wait: 200 },
    ],
  },
  {
    name: 'a new key is shown before it is trusted',
    draw: 'ssh',
    ...reached([CHANGED]),
    steps: [
      { wait: 100 }, { click: 'ssh-host-trust-new-key' }, { wait: 300 }, { click: 'ssh-trust-new-key-cancel' }, { wait: 400 }, { click: 'ssh-host-trust-new-key' }, { wait: 300 }, { key: 'Escape' }, { wait: 400 },
      { click: 'ssh-host-trust-new-key' }, { wait: 300 }, { answers: { 'ssh.trustNewKey': { error: 'The host key changed again.', after: 200 } } }, { click: 'ssh-trust-new-key-confirm' }, { wait: 50 }, { wait: 600 },
    ],
  },
  {
    name: 'removing asks first',
    draw: 'ssh',
    ...reached([LAB, BUILD]),
    steps: [
      { wait: 100 }, { click: 'ssh-host-remove' }, { wait: 300 }, { click: 'ssh-remove-host-confirm-cancel' }, { wait: 400 }, { click: 'ssh-host-remove@1' }, { wait: 300 },
      { answers: { 'ssh.listHosts': { ok: [LAB] } } }, { click: 'ssh-remove-host-confirm-confirm' }, { wait: 500 },
    ],
  },
  {
    name: 'clearing names the projects',
    draw: 'ssh',
    ...reached([{ ...LAB, projectCount: 2 }], {}, { ...OPEN, projects: ON_LAB }),
    steps: [
      { wait: 100 }, { click: 'ssh-host-clear-data' }, { wait: 300 }, { click: 'ssh-clear-data-confirm-cancel' }, { wait: 400 }, { click: 'ssh-host-clear-data' }, { wait: 300 },
      { answers: { 'ssh.listHosts': { ok: [LAB] }, 'projects.list': { ok: PROJECTS } } }, { click: 'ssh-clear-data-confirm-confirm' }, { wait: 500 },
    ],
  },
  {
    name: 'a host is edited in its row',
    draw: 'ssh',
    ...reached([LAB, BUILD]),
    steps: [
      { wait: 100 }, { click: 'ssh-host-edit' }, { wait: 100 }, { moveOn: 'ssh-edit-signin-keep' }, { wait: 1200 }, { focus: 'ssh-edit-destination' }, { type: 'dev@lab2.example.com' }, { wait: 100 },
      { answers: { 'ssh.probeHostKey': { ok: LAB_KEY, after: 200 } } }, { key: 'Enter' }, { wait: 50 }, { wait: 400 }, { type: 'dev@lab3.example.com' }, { wait: 50 }, { key: 'Enter' }, { wait: 400 },
      { answers: { 'ssh.updateHost': { error: 'Stop the terminals running on this host first.', after: 200 } } }, { key: 'Enter' }, { wait: 50 }, { wait: 400 }, { focus: 'ssh-edit-name' }, { key: 'Escape' }, { wait: 100 }, { key: 'Escape' }, { wait: 100 },
      { click: 'ssh-host-edit@1' }, { wait: 100 }, { type: 'Renamed' }, { wait: 50 }, { key: 'Escape' }, { wait: 100 },
    ],
  },
  {
    name: 'a key of the app does not go with a new address',
    draw: 'ssh',
    ...reached([host('own', 'Own key', 'dev@own.example.com', {}, { key_created: true })]),
    steps: [
      { wait: 100 }, { click: 'ssh-host-edit' }, { wait: 100 }, { focus: 'ssh-edit-destination' }, { type: 'dev@new.example.com' }, { wait: 100 }, { click: 'ssh-edit-signin-password' }, { wait: 100 },
      { focus: 'ssh-edit-password' }, { type: 'pw' }, { wait: 100 }, { click: 'ssh-edit-signin-key-file' }, { wait: 100 }, { click: 'ssh-edit-key-choose' }, { wait: 200 }, { click: 'ssh-edit-cancel' }, { wait: 100 },
    ],
  },
];

export const walks: Walk[] = [...looks(plainTabs), ...looks(configTabs), ...looks(agentTab), ...looks(lookTabs), ...looks(noticeTabs), ...looks(listTabs), ...looks(accountTabs), ...looks(dictationTab), ...looks(mobileTab), ...looks(sshTab), ...plain, ...config, ...agent, ...look, ...notice, ...lists, ...graphAndAccounts, ...dictation, ...mobile, ...ssh];

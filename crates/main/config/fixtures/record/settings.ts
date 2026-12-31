// The settings files: what is read from them, and what is written back.
import { DEFAULT_CONFIG, type AppConfig } from '../../../../../src/shared/types';
import { ConfigManager, pickOverridableSubset } from '../../../../../src/main/config/config-manager';
import { PATHS } from '../../../../../src/main/config/paths';
import { SHIPPED_DESIGN_GUIDES } from '../../../../../src/main/config/shipped-design-guides';

const GLOBAL = '/data/config.json';
const PROJECT = '/data/test-projects/one';
const PROJECT_FILE = `${PROJECT}/.kangentic/config.json`;

const manager = () => {
  PATHS.configDir = '/data';
  PATHS.modelCacheDir = '/models';
  return new ConfigManager();
};

const present = (files: Record<string, string | null>) =>
  Object.fromEntries(Object.entries(files).filter((entry): entry is [string, string] => entry[1] !== null));

const text = (value: unknown) => `${JSON.stringify(value, null, 2)}\n`;

// The marks of the changes 0.74.0 makes once, which its own files all have.
const marks = {
  hasMigratedWindowLightDismissDefault: true,
  hasMigratedIdleTimeoutDefault: true,
  hasMigratedSkipBoardConfigConfirmDefault: true,
  hasPurgedSeededDiscoveredModels: true,
  hasMigratedNativeTerminalDefaults: true,
};

const used = {
  ...DEFAULT_CONFIG,
  ...marks,
  theme: 'forest',
  windowLightDismiss: 'single',
  skipBoardConfigConfirm: false,
  discoveredModelsByAgent: { claude: [{ id: 'one', displayName: 'One' }] },
  agent: { ...DEFAULT_CONFIG.agent, idleTimeoutEnabled: false, idleTimeoutMinutes: 45, cliPaths: { claude: 'C:\\Tools\\claude.exe', codex: null } },
  terminal: { ...DEFAULT_CONFIG.terminal, fontFamily: 'Mine', colors: { red: '#ff0000' } },
  fromLater: { deep: [1, 2.5, { a: null }], text: 'é ☃ \u2028 "quoted"' },
};

const small = text({ ...marks, theme: 'forest', agent: { idleTimeoutEnabled: true, idleTimeoutMinutes: 45, fromLater: true }, 10: 'ten', 2: 'two' });

const loadOn = (platform: 'win32' | 'darwin' | 'linux') => ({
  platform,
  call: (_file: string | null) => manager().load(),
  files: (file: string | null) => present({ [GLOBAL]: file }),
  inputs: [
    [null],
    [''],
    ['{ "theme": "for'],
    ['[1, 2]'],
    ['null'],
    ['"text"'],
    ['\uFEFF{}'],
    [text(used)],
    [JSON.stringify(used)],
    [small],
    [text({ ...marks, terminal: { fontSize: 20 }, agent: {}, sidebar: null })],
    [text({ ...marks, boardPrompts: { actions: [] }, theme: 'forest' })],
    [text({ ...marks, theme: 'forest', agent: { cliPaths: { claude: 'a' } }, hotkeyOverrides: { one: 'Ctrl+1' } })],
    [text({ ...marks, agent: { autoResumeSessionsOnRestart: false }, stopLeftoverProcesses: false })],
    // A Design agent that was cleared stays cleared at the next start.
    [text({ ...marks, artifacts: { designAgent: { agent: null, model: null, effort: null } } })],
    // Some of the notification switches only: each one that is not named stays at its default.
    [text({ ...marks, notifications: { muted: false, desktop: { onAgentIdle: false }, toasts: { onPlanComplete: false } } })],
  ],
});

const dictionaries = text({
  ...marks,
  agent: { cliPaths: { claude: 'a', codex: 'b' }, launchOptions: { claude: { one: true, two: false } } },
  backlog: { labelColors: { red: '#f00', blue: '#00f' } },
  terminal: { colors: { red: '#f00' } },
  collapsedColumnsByProject: { one: ['a', 'b'], two: ['c'] },
  monitorWorkspace: { windows: [{ id: 1 }], tileTree: { a: 1 } },
  popOutBounds: { monitor: { x: 1 } },
  contextBar: { showCost: false },
  theme: 'forest',
});

// Maps with something to take out: a shortcut that is set back, a server that is removed, and windows side by side.
const removable = text({
  ...marks,
  hotkeyOverrides: { one: 'Ctrl+1', two: 'Ctrl+2' },
  agent: { executionServers: { opencode: { url: 'http://127.0.0.1:1', username: 'dev' }, later: { url: 'http://127.0.0.1:2' } } },
  workspaceByProject: { one: { windows: [{ id: 'a' }, { id: 'b' }], tileTree: { type: 'split', axis: 'row', ratio: 0.5, first: { type: 'leaf', windowId: 'a' }, second: { type: 'leaf', windowId: 'b' } } } },
  monitorWorkspace: { windows: [{ id: 'a' }, { id: 'b' }], tileTree: { type: 'split', axis: 'row', ratio: 0.5, first: { type: 'leaf', windowId: 'a' }, second: { type: 'leaf', windowId: 'b' } } },
});

// The prompts a project kept before they moved to its board files. Read, and cleaned, until a prompt changes.
const olderPrompts = { order: ['two', 'gone', 'one'], custom: [{ id: 'one', name: ' One ', body: 'First', extra: 1 }, { id: 'two', name: 'Two', body: 'Second', icon: 'rocket' }, 5], builtIn: { name: 'Plan work', other: true } };

const projectSettings = [
  null,
  '',
  '{ "theme": "emb',
  '5',
  '"text"',
  '[1,2]',
  'null',
  'true',
  '{}',
  '\uFEFF{"theme":"ember"}',
  text({ theme: 'ember', git: { copyFiles: ['.env'], fromLater: 1 }, fromLater: { a: 1 } }),
  text({ agent: { maxConcurrentSessions: 2, maxConcurrentSessionsEnabled: false, permissionMode: 'plan', idleTimeoutMinutes: 0 } }),
  text({ agent: { maxConcurrentSessionsEnabled: false } }),
  text({ agent: 'text', theme: null }),
  text({ agent: { cliPaths: { claude: null } }, backlog: { labelColors: { red: '#0f0' } } }),
  text({ boardPrompts: olderPrompts, theme: 'ember' }),
  text({ boardPrompts: null }),
  // The name of a mode in older versions stays as it is here.
  text({ agent: { permissionMode: 'bypass-permissions' } }),
];

export default {
  'settings-load-windows': loadOn('win32'),
  'settings-load-macos': loadOn('darwin'),
  'settings-load-linux': loadOn('linux'),

  'settings-save': {
    platform: 'linux' as const,
    call: (_file: string | null, changes: Partial<AppConfig>[]) => {
      const settings = manager();
      return [changes.map((change) => settings.save(change)), settings.load()];
    },
    files: (file: string | null) => present({ [GLOBAL]: file }),
    inputs: [
      [null, [{ theme: 'ember' }]],
      ['broken', [{ theme: 'ember' }]],
      [small, [{}]],
      [small, [{ agent: { idleTimeoutMinutes: 10 } }, { sidebar: { width: 300 } }]],
      [small, [{ boardPrompts: { actions: [] }, theme: 'sky' }]],
      [dictionaries, [{ agent: { cliPaths: { codex: 'c' }, launchOptions: { claude: { two: true } } } }]],
      [dictionaries, [{ backlog: { labelColors: {} }, terminal: { colors: { blue: '#00f' } } }]],
      [dictionaries, [{ collapsedColumnsByProject: { one: ['a'] }, monitorWorkspace: null, popOutBounds: {} }]],
      [dictionaries, [{ contextBar: { showModel: false } }, { git: { copyFiles: [] } }]],
      [removable, [{ hotkeyOverrides: { two: 'Ctrl+2' } }, { hotkeyOverrides: {} }]],
      [removable, [{ agent: { executionServers: { later: { url: 'http://127.0.0.1:2' } } } }, { agent: { executionServers: {} } }]],
      [removable, [{ monitorWorkspace: { windows: [{ id: 'b' }], tileTree: { type: 'leaf', windowId: 'b' } } }, { workspaceByProject: { one: { windows: [{ id: 'b' }], tileTree: { type: 'leaf', windowId: 'b' } } } }] as never],
      // Two keys that nothing reads any more.
      [text({ ...marks, boardLayout: 'vertical', terminal: { showPreview: true } }), [{ theme: 'ember' }]],
      [small, [{ stopLeftoverProcesses: false }, { agent: { autoResumeSessionsOnRestart: false } }]],
    ],
  },

  'project-settings': {
    platform: 'linux' as const,
    call: (_global: string, _project: string | null) => {
      const settings = manager();
      return [settings.loadProjectOverrides(PROJECT), settings.getEffectiveConfig(PROJECT), settings.getProjectOverridableDefaults()];
    },
    files: (global: string, project: string | null) => present({ [GLOBAL]: global, [PROJECT_FILE]: project }),
    inputs: projectSettings.map((project) => [dictionaries, project]),
  },

  // Git settings that somebody broke by hand: what each switch counts as. The last three are on for `true` alone.
  'broken-git-settings': {
    platform: 'linux' as const,
    call: (_global: string, _project: string | null) => {
      const { git } = manager().getEffectiveConfig(PROJECT);
      return {
        worktreesEnabled: Boolean(git.worktreesEnabled),
        autoCleanup: Boolean(git.autoCleanup),
        autoFetch: git.autoFetch === true,
        prAutoRefresh: git.prAutoRefresh === true,
        prBypassCountsAsReady: git.prBypassCountsAsReady === true,
        defaultBaseBranch: git.defaultBaseBranch || 'main',
        copyFiles: git.copyFiles ?? [],
      };
    },
    files: (global: string, project: string | null) => present({ [GLOBAL]: global, [PROJECT_FILE]: project }),
    inputs: [
      [text(marks), null],
      [text({ ...marks, git: 5 }), null],
      [text({ ...marks, git: 'text' }), null],
      [text({ ...marks, git: true }), null],
      [text({ ...marks, git: ['a'] }), null],
      [text(marks), text({ git: 5 })],
      [text({ ...marks, git: 5 }), text({ git: { autoFetch: true, copyFiles: ['.env'] } })],
      [text({ ...marks, git: 5 }), text({ git: { worktreesEnabled: true, defaultBaseBranch: 'next' } })],
      // A switch that is there, and is no switch.
      [text({ ...marks, git: { worktreesEnabled: 0, autoCleanup: '' } }), null],
      [text({ ...marks, git: { worktreesEnabled: 'no', autoCleanup: 1, autoFetch: 1, prAutoRefresh: 'yes', prBypassCountsAsReady: {} } }), null],
      [text(marks), text({ git: { worktreesEnabled: null, autoCleanup: null, prAutoRefresh: true } })],
    ],
  },

  'project-settings-save': {
    platform: 'linux' as const,
    call: (_global: string, _project: string | null, saved: Partial<AppConfig>) => {
      const settings = manager();
      settings.getEffectiveConfig(PROJECT);
      return [settings.saveProjectOverrides(PROJECT, saved), settings.getEffectiveConfig(PROJECT), settings.loadProjectOverrides(PROJECT)];
    },
    files: (global: string, project: string | null) => present({ [GLOBAL]: global, [PROJECT_FILE]: project }),
    inputs: [
      [dictionaries, null, { theme: 'ember' }],
      [dictionaries, text({ theme: 'sky', git: { autoFetch: false } }), { git: { copyFiles: ['.env'] }, fromLater: 1 }],
      [dictionaries, 'broken', {}],
      [dictionaries, text({ boardPrompts: olderPrompts }), { boardPrompts: olderPrompts, theme: 'sky' }],
      [dictionaries, text({ boardPrompts: olderPrompts }), { theme: 'sky' }],
    ],
  },

  'overridable-subset': {
    call: pickOverridableSubset,
    inputs: [
      [{}],
      [DEFAULT_CONFIG],
      [{ git: {}, agent: {} }],
      [{ git: { stopScript: 'x', initScript: null }, agent: { permissionMode: 'plan', idleTimeoutMinutes: 1 }, sidebar: { width: 1 } }],
      [{ themeDark: 'a', themeLight: 'b', themeFollowsSystem: false, theme: 'c', git: { prBypassCountsAsReady: true, worktreesEnabled: false } }],
      [{ theme: 'ember', browser: { defaultUrl: 'http://127.0.0.1:3000' }, importSources: [{ id: 'one', source: 'trello' }], agent: { permissionMode: 'plan', execution: { opencode: { workingDirectory: '/home/dev/app' } } } }],
    ],
  },

  'shipped-design-guides': { call: () => SHIPPED_DESIGN_GUIDES, inputs: [[]] },
};

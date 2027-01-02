// The messages about the computer and the app itself: settings, agents, shells, files, dialogs, windows, notices and the
// clipboard. What they ask of the rest of the app is made up.
import { EventEmitter } from 'node:events';
import { noteAccountsConfigChanged, noteInstalledAgentsChanged } from '../../../../../../src/main/accounts/accounts-config-changed';
import { listAgents, listAgentsOnHost, invalidateAgentListCache, nameLearnedModels, setAgentListHooks } from '../../../../../../src/main/agent/agent-list';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { setFirstLiveDetectionListener } from '../../../../../../src/main/agent/shared/agent-detector';
import { resetSummarizeRateLimit } from '../../../../../../src/main/agent/shared/summarize-rate-limit';
import { resolveAutomationAgent, runNamingCall } from '../../../../../../src/main/automations/automation-agent';
import { applyRuntimeConfig } from '../../../../../../src/main/config/apply-runtime-config';
import { projectDbs } from '../../../../../../src/main/db/database';
import { resolveRefForDisplay } from '../../../../../../src/main/git/base-ref';
import { isGitRepo, isProjectGitRepo } from '../../../../../../src/main/git/git-checks';
import { GitCommandError } from '../../../../../../src/main/git/git-command-error';
import { gitFetchScheduler } from '../../../../../../src/main/git/git-fetch-scheduler';
import { remoteGitRunnerFor } from '../../../../../../src/main/git/remote-git';
import { WorktreeManager } from '../../../../../../src/main/git/worktree-manager';
import { syncProjectMcpConfig } from '../../../../../../src/main/ipc/handlers/projects';
import { registerSystemHandlers } from '../../../../../../src/main/ipc/handlers/system';
import { automationAgentDeps } from '../../../../../../src/main/ipc/helpers/automation-agent-deps';
import { pastedImageTempDir } from '../../../../../../src/main/ipc/helpers/clipboard-image';
import { pickCustomSound, readCustomSound } from '../../../../../../src/main/notifications/custom-sound';
import { refreshPlanApprovals } from '../../../../../../src/main/plan-approval/plan-approval-writer';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { prRefreshScheduler } from '../../../../../../src/main/pr/pr-refresh-scheduler';
import { retrievalService } from '../../../../../../src/main/retrieval/retrieval-service';
import { spawnOffMain } from '../../../../../../src/main/utility-process/off-main-spawn';
import { deepMergeConfig } from '../../../../../../src/shared/config/object-utils';
import { DEFAULT_CONFIG, type AppConfig, type NotificationInput, type Project } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { row, session as sessionRow, task } from '../../../../db/repositories/fixtures/record/harness';
import { Messages, provideElectron } from '../../../task-handlers/fixtures/record/messages';

interface SystemWorld extends World {
  files?: Record<string, string>;
  /** Whether the app can have projects on a host. */
  hosting?: boolean;
}

type Values = Record<string, unknown>;

function app(world: SystemWorld, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const memory = globalThis as { portRecordFiles?: unknown };
  const filesBefore = memory.portRecordFiles;
  const files = new Map(Object.entries(world.files ?? {}).map(([path, text]) => [path, Buffer.from(text)]));
  memory.portRecordFiles = { files, folders: new Set() };

  const settings = (changes: unknown) => deepMergeConfig(structuredClone(DEFAULT_CONFIG), (changes ?? {}) as Partial<AppConfig>);
  const events: Record<string, unknown> = {
    configManager: {
      load: () => settings(fake.quiet('config')),
      getEffectiveConfig: (path?: string) => settings(fake.quiet('effective', path ?? 'none') ?? fake.quiet('config')),
      save: (changes: unknown) => fake.ask('save', changes) ?? true,
      loadProjectOverrides: (path: string) => fake.quiet('overrides', path) ?? null,
      saveProjectOverrides: (path: string, values: unknown) => { fake.ask('save-overrides', path, values); },
      projectOverridesWritten: async (path: string) => (await fake.later('overrides-written', path)) ?? true,
    },
    boardConfigManager: {
      getDefaultBaseBranch: () => fake.quiet('board-branch', 'open') ?? undefined,
      getDefaultBaseBranchForPath: (path: string) => fake.quiet('board-branch', path) ?? undefined,
      getStopScriptForPath: (path: string) => fake.quiet('stop-script', path) ?? null,
    },
    mobileBridgeService: { reconcile: (wanted: object) => { fake.ask('reconcile-bridge', wanted); } },
    appBadge: { refresh: () => { fake.ask('refresh-badge'); } },
    shellResolver: { getAvailableShells: () => fake.later('shells'), getDefaultShell: () => fake.later('default-shell') },
    gitDetector: { invalidateCache: () => { fake.ask('forget-git'); }, detect: () => fake.later('detect-git') },
  };
  if (world.hosting) {
    events.remoteHosting = {
      remoteOfProjectPath: (path: string) => { const hostId = fake.quiet('host-of', path); return hostId ? { hostId, path } : null; },
      probeAgent: (hostId: string, cliName: string) => { log(['probe-agent', hostId, cliName]); },
    };
  }
  const context = contextOf(fake, {}, events);
  const byId = context.projectRepo.getById;
  const full = (project: { id: string; path: string }) => project as Project;
  Object.assign(context.projectRepo, { list: () => (world.projects ?? []).map(full), getById: byId });

  // Windows, by their pages. The third page has none.
  const windowOf = (name: string) => {
    const waits: Array<() => void> = [];
    const tell = (event: string) => (...values: unknown[]) => { fake.ask(event, name, ...values); };
    return {
      minimize: tell('minimize'), maximize: tell('maximize'), unmaximize: tell('unmaximize'), close: tell('close'), flashFrame: tell('flash'), restore: tell('restore'), show: tell('show'), focus: tell('focus'),
      isMaximized: () => fake.quiet('maximized', name) ?? false, isFocused: () => fake.quiet('focused', name) ?? false, isMinimized: () => fake.quiet('minimized', name) ?? false,
      once: (_event: string, then: () => void) => { waits.push(then); }, waits,
    };
  };
  const windows = { main: windowOf('main'), second: windowOf('second') };
  Object.assign(context.mainWindow, windows.main);

  let isLocked = false;
  let hooks: Parameters<typeof setAgentListHooks>[0] | undefined;
  const failure = (error: unknown) => {
    const text = error instanceof Error ? error.message : '';
    return /^(?:fatal: |You have not |xcrun: |error launching )/.test(text) ? new GitCommandError({ stdout: '', stderr: text, exitCode: 128, args: ['branch'] }) : text.startsWith('EACCES') ? Object.assign(new Error(text), { code: 'EACCES' }) : error;
  };
  const restore = replace({
    noteAccountsConfigChanged: () => { fake.ask('accounts-changed'); },
    noteInstalledAgentsChanged: () => { fake.ask('installed-agents-changed'); },
    listAgents: (paths: object, force: boolean) => fake.later('list-agents', paths, force),
    listAgentsOnHost: (hostId: string, probe: (cliName: string) => unknown, force: boolean) => { const listed = fake.later('list-on-host', hostId, force); probe('claude'); return listed; },
    invalidateAgentListCache: () => { fake.ask('forget-agent-list'); },
    nameLearnedModels: (agents: object[], learned: unknown) => { log(['name-models', agents, learned ?? null]); return agents.map((agent) => ({ ...agent, displayName: 'With its models' })); },
    setAgentListHooks: (given: typeof hooks) => { hooks = given; },
    setFirstLiveDetectionListener: () => {},
    automationAgentDeps: (_context: unknown, path: string | null) => path,
    resolveAutomationAgent: (path: string | null, job: string) => fake.later('resolve-agent', path, job),
    runNamingCall: async (_agent: unknown, prompt: string, _sink: unknown, call: object) => {
      try { return await fake.later('name-call', prompt, call); } catch (error) { throw failure(error); }
    },
    // It takes an empty path for none.
    applyRuntimeConfig: (_sessions: unknown, _settings: unknown, path: string | null) => { fake.ask('apply-runtime', path || null); },
    refreshPlanApprovals: () => { fake.ask('refresh-plan-approvals'); },
    syncProjectMcpConfig: (_context: unknown, id: string, path: string) => { fake.ask('sync-mcp', id, path); },
    broadcast: (_window: unknown, channel: string) => { fake.ask('broadcast', channel); },
    isGitRepo: (path: string) => fake.quiet('is-repo', path) ?? true,
    isProjectGitRepo: (path: string) => fake.quiet('is-project-repo', path) ?? true,
    remoteGitRunnerFor: (path: string) => (fake.quiet('is-remote', path) ? {} : null),
    resolveRefForDisplay: (path: string, ref: string, options?: { fetchTag?: boolean }) => fake.later(isLocked && options?.fetchTag ? 'resolve-ref-with-tag' : 'resolve-ref', path, ref),
    pickCustomSound: (_window: unknown, event: string) => fake.later('pick-sound', event),
    readCustomSound: (event: string) => fake.later('read-sound', event),
    pastedImageTempDir: () => '/tmp/kangentic-clipboard',
    spawnOffMain: (file: string, args: string[], { cwd, shell, detached, stdio, windowsHide, outlivesApp, userCommand }: Values) => {
      const pid = fake.ask('spawn', file, args, { cwd, shell, detached, stdio, windowsHide, outlivesApp, userCommand });
      const child = Object.assign(new EventEmitter(), { pid: pid ?? undefined });
      setImmediate(() => { if (pid) child.emit('spawn'); else child.emit('error', new Error('spawn ENOENT')); });
      return { child };
    },
  }, () => ({
    noteAccountsConfigChanged, noteInstalledAgentsChanged, listAgents, listAgentsOnHost, invalidateAgentListCache, nameLearnedModels, setAgentListHooks, setFirstLiveDetectionListener, automationAgentDeps,
    resolveAutomationAgent, runNamingCall, applyRuntimeConfig, refreshPlanApprovals, syncProjectMcpConfig, broadcast, isGitRepo, isProjectGitRepo, remoteGitRunnerFor, resolveRefForDisplay, pickCustomSound,
    readCustomSound, pastedImageTempDir, spawnOffMain,
  }));
  Object.assign(WorktreeManager.prototype, {
    listBranchChoices: async function (this: { projectPath: string }) { try { return await fake.later('branches', this.projectPath); } catch (error) { throw failure(error); } },
  });
  Object.assign(WorktreeManager, { withGitLock: async (_path: string, work: () => Promise<unknown>) => { isLocked = true; try { return await work(); } finally { isLocked = false; } } });
  Object.assign(prRefreshScheduler, { startForProject: (_context: unknown, project: Project) => { fake.ask('start-pull-requests', project.id); } });
  Object.assign(gitFetchScheduler, { startForProject: (_context: unknown, project: Project) => { fake.ask('start-fetch', project.id); } });
  Object.assign(retrievalService, { startForProject: (_context: unknown, project: Project) => { fake.ask('start-index', project.id); }, reconcileEmbedWorker: () => { fake.ask('reconcile-embed'); } });
  const { list, get, getOrThrow } = agentRegistry;
  Object.assign(agentRegistry, {
    list: () => ['claude'],
    getOrThrow: () => ({ invalidateDetectionCache: () => { fake.ask('forget-detected'); } }),
    get: (name: string) => (name === 'remote' ? { remoteExecution: { probeServer: (server: object) => fake.later('probe-server', server) } } : name === 'claude' ? {} : undefined),
  });

  const messages = new Messages(() => registerSystemHandlers(context));
  const picture = (bytes: Buffer) => ({ isEmpty: () => bytes.length === 0 || bytes[0] === 0, getSize: () => ({ width: 10, height: 10 }), toPNG: () => bytes });
  const notices: EventEmitter[] = [];
  class Notification extends EventEmitter {
    static isSupported() { return fake.quiet('supported') ?? true; }

    constructor(private readonly options: object) { super(); notices.push(this); }

    show() { fake.ask('notify', this.options); }
  }
  provideElectron({
    app: { getVersion: () => '0.74.0', getPath: () => '/home/dev' },
    BrowserWindow: { fromWebContents: ({ id }: { id: number }) => ({ 1: windows.main, 2: windows.second })[id] ?? null },
    Notification,
    dialog: { showOpenDialog: async (_window: unknown, options: object) => (await fake.later('dialog', options)) ?? { canceled: true, filePaths: [] } },
    shell: {
      openPath: async (path: string) => (await fake.later('open-path', path)) ?? '',
      openExternal: async (url: string) => { await fake.later('open-external', url); },
      showItemInFolder: (path: string) => { fake.ask('show-item', path); },
    },
    globalShortcut: {
      isRegistered: (keys: string) => fake.quiet('is-registered', keys) ?? false,
      register: (keys: string) => fake.ask('register', keys) ?? true,
      unregister: (keys: string) => { fake.ask('unregister', keys); },
    },
    clipboard: {
      read: async () => ((await fake.later('clipboard')) as Array<Record<string, number[]>>).map((item) => ({
        types: Object.keys(item), getType: async (type: string) => ({ arrayBuffer: async () => new Uint8Array(item[type]).buffer }),
      })),
      writeText: async (text: string) => { await fake.later('write-text', text); },
    },
    nativeImage: { createFromBuffer: picture },
  });
  for (const id of [1, 2, 3]) {
    Object.assign(messages.page(id), {
      getZoomFactor: () => fake.quiet('zoom', String(id)) ?? 1,
      capturePage: async (place: object) => { const bytes = await fake.later('capture', id, place) as number[] | null; return { isEmpty: () => !bytes, toJPEG: (quality: number) => { log(['to-jpeg', quality]); return Buffer.from(bytes!); } }; },
    });
  }
  const { log: say, warn, error } = console;
  Object.assign(console, { log: () => {}, warn: () => {}, error: () => {} });
  return {
    end: () => {
      restore();
      resetSummarizeRateLimit();
      Object.assign(agentRegistry, { list, get, getOrThrow });
      Object.assign(console, { log: say, warn, error });
      memory.portRecordFiles = filesBefore;
      projectDbs.clear();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    send: (channel: string, ...values: unknown[]) => messages.send({ id: 1 }, channel, ...values),
    /** `send` for a message that the original answers with a `TypeError`, which the steps take for a mistake of the recorder. */
    'send-wrong': async (channel: string, ...values: unknown[]) => { try { return await messages.send({ id: 1 }, channel, ...values); } catch (error) { throw new Error((error as Error).message); } },
    from: (id: number, channel: string, ...values: unknown[]) => messages.send({ id }, channel, ...values),
    // The main process answers this one while the page waits.
    'save-now': (changes: object) => { const event = { returnValue: undefined }; (messages as unknown as { listeners: Map<string, (...values: unknown[]) => void> }).listeners.get('config:setSync')!(event, changes); return event.returnValue; },
    'agents-changed': () => { hooks!.onChanged!(); },
    'save-picture': (bytes: number[]) => messages.send({ id: 1 }, 'clipboard:saveImage', new Uint8Array(bytes)),
    // What happens to a notice, by its number.
    notice: (number: number, event: string, ...values: unknown[]) => { notices[number].emit(event, {}, ...values); },
    'window-focused': () => { for (const then of windows.main.waits.splice(0)) then(); },
    files: () => [...files.keys()].sort(),
  };
}

const failed = (message: string) => ({ $throws: message });
const later = (milliseconds: number, value: unknown) => ({ $after: milliseconds, $value: value });
const OPEN = { open: { id: 'p', path: '/p' }, projects: [{ id: 'p', path: '/p' }, { id: 'q', path: '/q' }] };
const send = (channel: string, ...values: unknown[]): Call => ['send', channel, ...values];

const CHANGES: Call[] = [
  send('config:set', { theme: 'dark' }), send('config:set', { agent: {} }), send('config:set', { agent: { accounts: {} } }), send('config:set', { agent: { accounts: null }, notifications: {} }), send('config:set', { mcpServer: {} }),
  send('config:set', { knowledgeGraph: { enabled: false } }), send('config:set', { mobileBridge: { enabled: true } }), send('config:set', { notifications: { muted: true } }), send('config:set', {}),
  send('config:set', { notifications: { muted: true }, mobileBridge: {}, knowledgeGraph: {}, mcpServer: {}, agent: { accounts: {} } }), ['save-now', { theme: 'light' }],
];
const OVERRIDES: Call[] = [
  send('config:getProject'), send('config:setProject', { git: {} }), send('config:setProject', { agent: {} }), send('config:getProjectByPath', '/q'), send('config:getProjectByPath', '/other'), send('config:setProjectByPath', '/q', { agent: {} }),
  send('config:setProjectByPath', '/q', {}), send('config:setProjectByPath', '/p', { git: {} }), send('config:setProjectByPath', '/p', { agent: {} }), send('config:setProjectByPath', '/other', {}),
  send('config:syncDefaultToProjects', { agent: { cliPaths: { codex: '/bin/codex' } } }),
];
const SETTINGS: Array<[SystemWorld, Call[]]> = [
  // What the open project, another one and none see.
  [{ ...OPEN, answers: {
    config: { theme: 'dark' }, effective: { $by: { '/p': { git: { defaultBaseBranch: 'trunk' } }, none: { theme: 'light' } } }, 'board-branch': { $by: { open: 'shared', '/q': '' } }, 'stop-script': { $by: { '/q': 'stop q' } },
  } }, [send('config:get'), send('config:get', 'p'), send('config:get', null), send('config:get', ''), send('config:get', 'q'), send('config:get', 'gone'), send('config:get', 'broken'), send('config:getGlobal')]],
  [{ ...OPEN, answers: { effective: { git: { defaultBaseBranch: 'trunk' } }, 'stop-script': { $by: { '/p': 'stop p' } } } }, [send('config:get'), send('config:get', 'q')]],
  [{ projects: OPEN.projects, answers: { config: { theme: 'dark' }, 'stop-script': 'stop' } }, [send('config:get'), send('config:get', 'q')]],
  [{ projects: OPEN.projects, answers: { config: { theme: 'dark' }, 'board-branch': 'shared' } }, [send('config:get')]],
  [{ ...OPEN, answers: { effective: { mobileBridge: { enabled: true, relayMode: 'custom', relayUrl: 'wss://relay.example.com' } } } }, CHANGES],
  [{ answers: { save: false } }, CHANGES],
  [{ open: { id: 'p', path: null } }, [send('config:set', { mcpServer: {} })]],
  [{ open: { id: 'p', path: '' } }, [send('config:set', {})]],
  // Settings of git that are null keep only what the project's own files say.
  [{ ...OPEN, answers: { effective: { git: null }, 'board-branch': 'shared', 'stop-script': 'stop' } }, [send('config:get')]],
  [{ ...OPEN, answers: { effective: { git: null }, 'stop-script': 'stop' } }, [['send-wrong', 'config:get']]],
  [{ ...OPEN, answers: { effective: { git: null } } }, [send('config:get')]],
  [{ ...OPEN, answers: { effective: { git: 5 }, 'board-branch': 'shared', 'stop-script': 'stop' } }, [send('config:get')]],
  [{}, [send('config:syncDefaultToProjects', { agent: { cliPaths: { codex: '/bin/codex' } } })]],
  [{ ...OPEN, answers: { overrides: { $by: { '/p': { git: { autoFetch: true }, agent: { cliPaths: { claude: '/bin/claude' } } } } }, 'overrides-written': { $by: { '/q': false } } } }, OVERRIDES],
  // The folder of the open project takes no file.
  [{ ...OPEN, answers: { 'overrides-written': false } }, [send('config:setProject', { git: {} })]],
  [{ projects: OPEN.projects, answers: { 'overrides-written': later(5, true) } }, [...OVERRIDES, ['tick', 5]]],
  // Keys that may be anybody's on this computer.
  [{ answers: { 'is-registered': { $by: { 'CommandOrControl+Shift+P': true } }, register: { $by: { 'CommandOrControl+K': false, 'CommandOrControl+J': failed('No such key') } } } }, [
    send('keybindings:probeGlobal', []), send('keybindings:probeGlobal', ['Mod+Shift+P', 'Mod+K', 'Mod+J', 'Mod+L', '', 'nonsense', 'Mod+L']),
  ]],
];

const found = { name: 'claude', displayName: 'Claude Code', found: true, path: '/bin/claude', version: '1.0', permissions: [], defaultPermission: 'default' };
const list = (force?: unknown, path?: unknown): Call => send('agent:list', force, path);
const asks = (input: unknown): Call => send('agent:summarize', input);
const SERVER = { url: 'http://box.example.com:4096', auth: { kind: 'none' } };
const agent = { ok: true, agentName: 'claude' };
const AGENTS: Array<[SystemWorld, Call[]]> = [
  [{ ...OPEN, answers: { config: { agent: { cliPaths: { claude: '/a' } }, discoveredModelsByAgent: { claude: ['one'] } }, effective: { $by: { '/q': { agent: { cliPaths: { claude: '/q/claude' } } } } }, 'list-agents': [found] } }, [
    list(), list(true), list(false, '/q'), list(true, null), ['agents-changed'],
  ]],
  [{ hosting: true, answers: { config: { agent: { cliPaths: { claude: '/a' } } }, 'list-agents': { $each: [[found], failed('No answer')] } } }, [list(), list(), list(true, '')]],
  [{ ...OPEN, hosting: true, answers: { 'host-of': { $by: { '/q': 'h' } }, 'list-agents': [], 'list-on-host': [found] } }, [list(), list(true, '/q'), list(null, '/q')]],
  // An empty folder is none, also when the open project is on a host.
  [{ ...OPEN, hosting: true, answers: { 'host-of': 'h', 'list-agents': [], 'list-on-host': [found] } }, [list(null, '')]],
  // A host with no agent has none, whatever this computer has.
  [{ ...OPEN, hosting: true, answers: { 'host-of': 'h', 'list-agents': [found], 'list-on-host': [] } }, [list(null, '')]],
  [{ answers: { config: { agent: { executionServers: { remote: SERVER } } }, 'probe-server': { $each: [{ reachable: true, version: '1' }, failed('No route')] } } }, [
    ...['remote', 'remote', 'claude', 'nobody'].map((name) => send('agent:probeExecutionServer', name)),
  ]],
  [{}, [send('agent:probeExecutionServer', 'remote')]],
  // A name for a task.
  [{ ...OPEN, answers: { 'resolve-agent': agent, 'name-call': { $each: ['A title', '', failed('It ended'), failed('EACCES: refused'), 'Two'] } } }, [
    asks({ prompt: ' Fix it \n' }), asks({ prompt: 'Fix' }), asks({ prompt: 'Fix' }), asks({ prompt: 'Fix' }), asks({ prompt: 'Fix', projectId: 'q', taskId: 't' }), asks({ prompt: 'Fix', projectId: 'gone' }), asks({ prompt: 'Fix', projectId: null, taskId: null }),
    asks({ prompt: 'Fix', projectId: 'broken' }), asks({ prompt: ' \n' }), asks({ prompt: '' }), asks({ prompt: 'Fix', projectId: '' }),
  ]],
  [{ answers: { config: { autoNameRateLimitPerHour: 2 }, 'resolve-agent': agent, 'name-call': 'A title' } }, [asks({ prompt: 'a' }), asks({ prompt: 'b' }), asks({ prompt: 'c' }), ['tick', 3_600_000], asks({ prompt: 'd' }), ['tick', 1], asks({ prompt: 'e' })]],
  [{ answers: { config: { autoNameRateLimitPerHour: 0 }, 'resolve-agent': { $each: [agent, { ok: false, reason: 'No agent', cause: 'unavailable' }] }, 'name-call': 'A title' } }, [asks({ prompt: 'a' }), asks({ prompt: 'b' })]],
  // A refusal takes no place in the hour.
  [{ answers: { config: { autoNameRateLimitPerHour: 1 }, 'resolve-agent': { $each: [{ ok: false, reason: 'No agent', cause: 'unavailable' }, agent, agent] }, 'name-call': 'A title' } }, [asks({ prompt: 'a' }), asks({ prompt: 'b' }), asks({ prompt: 'c' })]],
];

const about = (...lines: string[]) => ['---', ...lines, '---', '', '# Title', '', 'The text.'].join('\n');
const commandFiles = (root: string, home: string) => ({
  [`${root}/.claude/commands/ship.md`]: about('description: "Ships it"', "argument-hint: '[version]'"), [`${root}/.claude/commands/git/undo.md`]: 'Undo it', [`${root}/.claude/commands/git/deep/more.md`]: about('description:   \'half'),
  [`${root}/.claude/commands/notes.txt`]: 'x', [`${root}/.claude/commands/.md`]: 'x', [`${root}/.claude/commands/open.md`]: '---\ndescription: never ends', [`${root}/.claude/commands/Zebra.md`]: '', [`${root}/.claude/commands/apple.md`]: ' ---\ndescription: a\n---',
  [`${root}/sub/.claude/commands/ship.md`]: about('description: The nearer one'), [`${root}/sub/.claude/commands/windows.md`]: '---\r\ndescription: With returns\r\n---\r\n',
  [`${root}/.claude/skills/review/SKILL.md`]: about('name: review', 'description: Reviews', 'argument-hint: <pr>'), [`${root}/.claude/skills/plain/SKILL.md`]: 'Before.\n\n# Plain\n## More\n\n  First line.  \nSecond.',
  [`${root}/.claude/skills/bare/SKILL.md`]: 'No heading here', [`${root}/.claude/skills/empty/other.md`]: 'x', [`${root}/.claude/skills/file.md`]: 'x', [`${root}/.claude/skills/ship/SKILL.md`]: about('description: A skill of the same name'),
  [`${root}/.claude/skills/hinted/SKILL.md`]: '---\ndescription: \'\'\nargument-hint: x\n---\n#Hinted\n---\n',
  // The last folder of all is not looked through.
  [`${root.slice(0, root.indexOf('/'))}/.claude/commands/top.md`]: 'x',
  [`${home}/.claude/commands/ship.md`]: about('description: The one at home'), [`${home}/.claude/commands/home.md`]: about('description: a "quoted" word"'), [`${home}/.claude/skills/review/SKILL.md`]: about('description: At home'),
});
const commandWorlds = (root: string, home: string): Array<[SystemWorld, Call[]]> => [
  [{ open: { id: 'p', path: root }, files: commandFiles(root, home) }, [undefined, '', `${root}/sub`, `${root}/sub/deeper/..`, '/', home].map((folder) => send('agent:listCommands', ...(folder === undefined ? [] : [folder])))],
  [{ files: commandFiles(root, home) }, [send('agent:listCommands', root)]],
  [{ open: { id: 'p', path: root } }, [send('agent:listCommands')]],
];

const run = (command: string, cwd: string): Call => send('shell:exec', command, cwd);
const SHELL: Array<[SystemWorld, Call[]]> = [
  [{ files: { '/p/a': 'a' }, answers: { shells: [{ name: 'bash', path: '/bin/bash' }], 'default-shell': '/bin/bash', 'open-path': { $each: ['', 'No program', failed('Refused')] }, spawn: { $each: [4242, null] } } }, [
    send('app:getVersion'), send('shell:getAvailable'), send('shell:getDefault'), send('shell:openPath', '/p//x/../a'), send('shell:openPath', '/p/b'), send('shell:openPath', ''), send('shell:showItemInFolder', '/p/./a'),
    run('npm run "x"', '/p'), run('no-such', '/p/a'), run('', '/p'), run(' \n', '/p'), run('npm', ''), run('npm', '/gone'),
  ]],
  [{ answers: { 'open-path': later(6000, 'Too late'), 'open-external': { $each: [null, failed('No browser')] } } }, [
    send('shell:openPath', '/p'), ['tick', 5000], ['tick', 1000], ...['https://example.com/a?b#c', 'http://example.com', 'mailto:dev@example.com', 'file:///etc/passwd', 'javascript:alert(1)', 'nonsense', ''].map((url) => send('shell:openExternal', url)),
  ]],
];

/** Folders of Windows, with blanks and letters of other alphabets in their names. */
const SHELL_WINDOWS: Array<[SystemWorld, Call[]]> = [
  [{ answers: { 'open-path': '' } }, [
    ...['C:/work/my app/x/../ünï', 'C:\\work\\my app\\.kangentic\\worktrees\\日本 12', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\my app'].map((path) => send('shell:openPath', path)), send('shell:showItemInFolder', 'C:/work/./my app/ünï.txt'),
  ]],
];

const refs = (...values: unknown[]): Call => send('git:resolveRef', ...values);
const GIT: Array<[SystemWorld, Call[]]> = [
  [{ ...OPEN, files: { '/p/a': 'a' }, answers: { 'detect-git': { found: true, path: '/bin/git', version: '2.50.0', meetsMinimum: true }, branches: [{ name: 'main', local: true }], 'is-repo': { $by: { '/q': false } }, 'is-project-repo': { $by: { '/q': false } }, 'resolve-ref': { ok: true, kind: 'branch', sha: 'a' }, 'resolve-ref-with-tag': { ok: true, kind: 'tag', sha: 'b' } } }, [
    send('git:detect'), send('git:detect', true), send('git:detect', false), ...[[], ['p'], ['q'], ['gone'], ['broken'], [null], ['']].map((values) => send('git:listBranches', ...values)),
    refs('main'), refs(' main '), refs(''), refs(' \n'), refs(null), refs(5), refs('a'.repeat(1024)), refs('a'.repeat(1025)), refs('é'.repeat(1024)), refs('main', 'q'), refs('main', 'gone'), refs('main', 5),
    refs('v1', 'p', { fetchTag: true }), refs('v1', null, { fetchTag: false }), refs('v1', null, { fetchTag: 1 }), refs('v1', null, null), refs('v1', null, 'x'),
  ]],
  [{}, [send('git:listBranches'), refs('main'), refs('')]],
  // Branches ask whether the project is a repository, and a reference whether its folder is in one.
  ...['is-repo', 'is-project-repo'].map((name): [SystemWorld, Call[]] => [{ ...OPEN, files: { '/p/a': 'a' }, answers: { [name]: false, branches: [], 'resolve-ref': { ok: true, kind: 'branch', sha: 'a' } } }, [send('git:listBranches'), refs('main')]]),
];
/** Git failed, or something else did. */
const LISTS_THAT_FAIL: Array<[SystemWorld, Call[]]> = [
  ...[true, false].flatMap((isRemote) => ['fatal: not a git repository (or any of the parent directories): .git', "fatal: detected dubious ownership in repository at '/p'\n", "fatal: Zweifelhafte Eigentumsverhältnisse im Repository unter '/p' erkannt\n", 'It ended', "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license'.\n", 'xcrun: something else\n', 'error launching git: The system cannot find the path specified.\r\n'].map((why): [SystemWorld, Call[]] => (
    [{ ...OPEN, files: { '/p/a': 'a' }, answers: { 'is-remote': isRemote, branches: failed(why) } }, [send('git:listBranches')]]
  ))),
];

const chosen = (...filePaths: string[]) => ({ canceled: false, filePaths });
const WINDOWS: Array<[SystemWorld, Call[]]> = [
  [{ files: { '/work/a/x': 'x' }, answers: { dialog: { $each: [chosen('/work/a'), chosen('/work/b/c'), { canceled: true, filePaths: ['/x'] }, chosen(), chosen('/one', '/two'), chosen('/three')] } } }, [
    send('dialog:selectFolder'), send('dialog:selectFolder', { title: 'Pick', buttonLabel: 'Use', message: 'Which', defaultPath: '/work' }), send('dialog:selectFolder', {}), send('dialog:selectFolder'), send('dialog:selectFolder'), send('dialog:selectFolder'),
  ]],
  [{ files: { '/work/a/x': 'x' }, answers: { dialog: { $each: [chosen('/work/a/x'), { canceled: true, filePaths: [] }, failed('No dialog')] } } }, [
    send('dialog:selectFile'), send('dialog:selectFile', { title: 'Pick', buttonLabel: 'Use', defaultPath: '/work/a' }), send('dialog:selectFile', { defaultPath: '/gone/b' }), send('dialog:selectFolder'),
  ]],
  [{ answers: { maximized: { $by: { second: true } }, focused: { $by: { second: true } } } }, [1, 2, 3].flatMap((id): Call[] => [
    ...['minimize', 'maximize', 'close'].map((event): Call => ['from', id, `window:${event}`]), ['from', id, 'window:flashFrame', true], ['from', id, 'window:flashFrame', false], ['from', id, 'window:isFocused'],
  ])],
  [{ answers: { zoom: { $by: { 2: 1.25 } }, capture: { $each: [[1, 2, 3], [255], null, failed('It is gone')] } } }, [
    ['from', 1, 'window:captureRegion', { x: 1, y: 2.5, width: 3.4, height: 4 }], ['from', 2, 'window:captureRegion', { x: -2, y: 10, width: 101, height: 0.4 }], ['from', 2, 'window:captureRegion', { x: 0, y: 0, width: 1, height: 1 }],
    ['from', 2, 'window:captureRegion', { x: 0, y: 0, width: 1, height: 1 }],
    ...[null, 'x', {}, { x: 1, y: 2, width: 0, height: 1 }, { x: 1, y: 2, width: 1, height: -1 }, { x: '1', y: 2, width: 1, height: 1 }, { x: 1, y: 2, width: 1 }].map((place): Call => ['from', 1, 'window:captureRegion', place]),
  ]],
];

const input = (changes: Partial<NotificationInput> = {}) => ({ title: 'Done', body: 'The task', projectId: 'p', taskId: 't', ...changes });
const show = (changes: object = {}): Call => send('notification:show', input(changes));
const sounds = (sound: string, more: object = {}) => ({ config: { notifications: { sounds: { onAgentIdle: sound }, ...more } } });
const NOTICES: Array<[SystemWorld, Call[]]> = [
  [{ answers: { minimized: true } }, [show(), show({ taskId: '__command_terminal__' }), ['notice', 0, 'click'], ['window-focused'], ['notice', 1, 'click'], ['notice', 1, 'click'], ['window-focused'], ['notice', 1, 'close'], ['notice', 0, 'failed', 'No room']]],
  [{ answers: { focused: true } }, [show(), ['notice', 0, 'click'], ['window-focused']]],
  [{ windowGone: true, answers: sounds('chime') }, [show({ event: 'onAgentIdle' }), ['notice', 0, 'click']]],
  [{ answers: { config: { notifications: { muted: true } } } }, [show({ event: 'onAgentIdle' })]],
  [{ answers: { supported: false } }, [show()]],
  ...['off', 'system', 'chime', 'custom'].map((sound): [SystemWorld, Call[]] => [{ answers: sounds(sound) }, [show({ event: 'onAgentIdle' }), show({ event: 'onAgentCrash' }), show({ event: 'nobody' as never }), show()]]),
  [{ answers: sounds('custom', { customSounds: { onAgentIdle: 'a.wav' } }) }, [show({ event: 'onAgentIdle' })]],
  [{ answers: { 'pick-sound': failed('No dialog') } }, [send('notification:pickSound', 'onAgentIdle')]],
  [{ answers: { 'pick-sound': { status: 'picked', fileName: 'a.wav' }, 'read-sound': { $each: [null, failed('Unknown notification event')] } } }, [
    send('notification:pickSound', 'onAgentIdle'), send('notification:readSound', 'onAgentIdle'), send('notification:readSound', 'nobody'),
  ]],
];

const PASTED = '/tmp/kangentic-clipboard/pasted-image-1-0.png';
const CLIPBOARD: Array<[SystemWorld, Call[]]> = [
  [{ files: { [PASTED]: 'old', '/tmp/kangentic-clipboard/other.png': 'x' }, answers: { clipboard: { $each: [[], [{ 'image/png': [80, 81] }], [{ 'image/png': [0] }], failed('It is held')] } } }, [
    send('clipboard:readImage'), send('clipboard:readImage'), ['files'], send('clipboard:readImage'), send('clipboard:readImage'),
    ...[[82], [], [0, 1]].map((bytes): Call => ['save-picture', bytes]), send('clipboard:saveImage', 'text'), send('clipboard:saveImage', null), ['files'],
    ...[PASTED, '/tmp/kangentic-clipboard/pasted-image-1798016887654-1.png', '/tmp/kangentic-clipboard/other.png', '/tmp/kangentic-clipboard/pasted-image-9-9.png', '/etc/passwd', null, 5].map((path) => send('clipboard:readSavedImage', path)),
  ]],
  [{ answers: { 'write-text': { $each: [null, failed('It is held')] } } }, ['text', 'more', '', null, 5].map((text) => send('clipboard:writeText', text))],
];

const HANDOFFS: Array<[SystemWorld, Call[]]> = [
  [{ ...OPEN, sql: { p: [
    task('t'), task('u'), sessionRow('s1', 't'), sessionRow('s2', 't'),
    ...['h1', 'h2'].map((id, index) => row('handoffs', { id, task_id: 't', from_session_id: 's1', to_session_id: index ? 's2' : null, from_agent: 'claude', to_agent: 'codex', trigger: 'column_transition', session_history_path: index ? '/a.jsonl' : null, created_at: `2026-12-0${index + 1}T00:00:00.000Z` })),
  ] } }, [send('handoff:list', 't'), send('handoff:list', 'u')]],
  [{}, [send('handoff:list', 't')]],
  [{ open: { id: 'nowhere', path: '/p' } }, [send('handoff:list', 't')]],
];

const onLinux = (worlds: Array<[SystemWorld, Call[]]>) => ({ ...scenarios(app, worlds), platform: 'linux' });

export const failedLists = { 'git-branch-lists': onLinux(LISTS_THAT_FAIL) };

export default {
  'system-settings': onLinux(SETTINGS),
  'system-agents': onLinux(AGENTS),
  'system-commands-linux': onLinux(commandWorlds('/work/app', '/home/dev')),
  'system-commands-windows': { ...scenarios(app, commandWorlds('C:/work/app', '/home/dev')), platform: 'win32' },
  'system-shell': onLinux(SHELL),
  'system-shell-windows': { ...scenarios(app, SHELL_WINDOWS), platform: 'win32' },
  'system-git': onLinux(GIT),
  'system-windows': onLinux(WINDOWS),
  'system-notices': onLinux(NOTICES),
  'system-clipboard': onLinux(CLIPBOARD),
  'system-handoffs': onLinux(HANDOFFS),
};

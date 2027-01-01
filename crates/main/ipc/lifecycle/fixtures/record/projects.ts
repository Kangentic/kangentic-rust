// A project: how it is made, what its folder holds, and how that folder goes.
import { EventEmitter } from 'node:events';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { wasSentToErrorReporting } from '../../../../../../src/main/analytics/handled-report';
import { trackMilestone } from '../../../../../../src/main/analytics/usage';
import { chooseFirstDesignAgent } from '../../../../../../src/main/artifacts/first-design-agent';
import { removeFolderWithinBudget } from '../../../../../../src/main/git/remove-folder-within-budget';
import { deleteRemovedWorktreesNow } from '../../../../../../src/main/git/removed-worktrees';
import { clearWorktreeLinks } from '../../../../../../src/main/git/worktree-links';
import { holderTreeOf } from '../../../../../../src/main/git/worktree-manager';
import { describeWorktreeHolders } from '../../../../../../src/main/git/zombie-reaper';
import * as create from '../../../../../../src/main/ipc/helpers/project-create';
import { clearProjectEntrySearchCache, searchProjectEntries } from '../../../../../../src/main/ipc/helpers/project-entry-search';
import * as removal from '../../../../../../src/main/ipc/helpers/project-folder-removal';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { spawnOffMain } from '../../../../../../src/main/utility-process/off-main-spawn';
import type { Project, ProjectCreateInput, ProjectOpenByPathOverrides } from '../../../../../../src/shared/types';
import { scenarios, type Call, type Log, type Methods } from '../../../../automations/fixtures/record/steps';
import { contextOf, Fake, openDatabases, replace, type World } from './world';

interface ProjectWorld extends World {
  files?: Record<string, string>;
}

/** What a git run answers. */
interface GitRun {
  code?: number | null;
  out?: string;
  /** This many files, each with a name of 40 letters. */
  many?: number;
  /** This many bytes of output. */
  bytes?: number;
  after?: number;
  error?: string;
  /** It never ends by itself. */
  silent?: boolean;
}

const manyFiles = (count: number) => Array.from({ length: count }, (_, index) => `H ${String(index).padStart(40, 'f')}\0`).join('');

function app(world: ProjectWorld, log: Log): Methods {
  const fake = new Fake(world, log);
  openDatabases(world);
  // In the order the app has them, with what a list of projects shows of each.
  const projects = () => (world.projects ?? []).map((project) => ({
    name: 'Project', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't', ...project,
  })) as Project[];
  const hosting = () => {
    const admin = fake.quiet('no-admin') ? null : {
      prepareRemoteProject: (requested: ProjectCreateInput) => fake.later('prepare-remote', requested),
      removeShellFolder: (folder: string) => fake.later('remove-shell-folder', folder),
    };
    return fake.quiet('no-hosting') ? null : { admin, probeAgent: async (hostId: string) => { probed = hostId; return { status: 'found' }; } };
  };
  let probed: string | null = null;
  const configManager = {
    load: () => { fake.ask('global-config'); return { agent: { cliPaths: fake.quiet('cli-paths') ?? {} } }; },
    getEffectiveConfig: (path: string) => {
      fake.ask('effective-config', path);
      return { mcpServer: { enabled: fake.quiet('mcp-enabled') ?? true } };
    },
    loadProjectOverrides: (path: string) => fake.ask('load-overrides', path) ?? null,
    saveProjectOverrides: (path: string, settings: object) => { fake.ask('save-overrides', path, settings); return true; },
    getProjectOverridableDefaults: () => fake.quiet('override-defaults') ?? { theme: 'moon' },
  };
  const projectRepo = {
    list: projects,
    listHidden: () => ((fake.quiet('hidden') ?? []) as string[]).map((path) => ({ id: path, path })),
    create: (input: ProjectCreateInput) => {
      fake.ask('create', input);
      return { ...input, id: 'nowhere' } as unknown as Project;
    },
  };
  const url = fake.quiet('tools') as string | undefined;
  const context = contextOf(fake, {}, {
    configManager, projectRepo, remoteHosting: hosting(),
    mcpServerHandle: url ? { urlForProject: (id: string) => `${url}/${id}`, token: 'secret' } : null,
  });
  const agents = () => (fake.quiet('agent-names') ?? []) as string[];
  Object.assign(agentRegistry, { list: agents, getOrThrow: () => ({ detect: (path: string | null) => fake.later('detect', path) }) });
  const runGit = (command: string, args: string[], { cwd }: { cwd: string }) => {
    const child = Object.assign(new EventEmitter(), { stdout: new EventEmitter(), stderr: { resume: () => undefined }, stdin: {} });
    let stdin: string | null = null;
    const answer = (fake.quiet(command, args[0]) ?? {}) as GitRun;
    const emit = () => {
      if (answer.error) child.emit('error', new Error(answer.error));
      if (answer.bytes) child.stdout.emit('data', Buffer.alloc(answer.bytes));
      const out = answer.many ? manyFiles(answer.many) : answer.out;
      if (out) child.stdout.emit('data', Buffer.from(out));
      if (!answer.silent) child.emit('close', answer.code === undefined ? 0 : answer.code);
    };
    child.stdin = {
      write: (text: string) => { stdin = text; },
      end: () => {
        log(['git', args, cwd, stdin && stdin.length > 200 ? stdin.length : stdin]);
        if (answer.after) setTimeout(emit, answer.after);
        else queueMicrotask(emit);
      },
    };
    return { child, hosted: true, stop: (mode = 'tree') => { log(['stop', mode]); } };
  };
  const restore = replace({
    chooseFirstDesignAgent: async (_context: unknown, installedOnHost?: (name: string) => Promise<boolean>) => {
      probed = null;
      if (installedOnHost && !(await installedOnHost('claude'))) throw new TypeError('The host has it');
      await fake.later('first-design-agent', probed);
    },
    trackEvent: (name: string) => { fake.ask('track-event', name); },
    trackMilestone: (step: string) => { fake.ask('track-milestone', step); },
    deleteRemovedWorktreesNow: (path: string) => fake.later('delete-removed', path),
    clearWorktreeLinks: async (path: string, options: { removeOptions: { delays: number[]; innerMaxRetries: number } }) =>
      (await fake.later('clear-links', path, options.removeOptions.delays, options.removeOptions.innerMaxRetries)) ?? true,
    removeFolderWithinBudget: async (folder: string, signal?: AbortSignal) => {
      const removing = fake.later('remove-folder', folder);
      try {
        await removing;
      } finally {
        log(['over', signal ? signal.aborted : null]);
      }
    },
    describeWorktreeHolders: (folder: string) => fake.later('holders', folder),
    holderTreeOf: (holders: string) => holders,
    wasSentToErrorReporting: () => fake.quiet('was-sent') ?? false,
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    spawnOffMain: runGit,
  }, () => ({
    chooseFirstDesignAgent, trackEvent, trackMilestone, deleteRemovedWorktreesNow, clearWorktreeLinks, removeFolderWithinBudget, describeWorktreeHolders, holderTreeOf,
    wasSentToErrorReporting, isShuttingDown, spawnOffMain,
  }));
  type Removal = Parameters<typeof removal.removeProjectFolder>[0];
  return {
    end: () => {
      restore();
      clearProjectEntrySearchCache();
      for (const name of ['list', 'getOrThrow']) Reflect.deleteProperty(agentRegistry, name);
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    files: () => {
      const { files } = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles;
      return Object.fromEntries([...files].map(([file, bytes]) => [file, bytes.toString('utf8')]));
    },
    register: (path: string, overrides: ProjectOpenByPathOverrides | null) => create.registerLocalProject(context, path, overrides ?? undefined).then((project) => project.path),
    create: (input: ProjectCreateInput) => create.createProjectFromInput(context, input).then((project) => project.path),
    'sync-tools': (id: string, path: string) => { create.syncProjectMcpConfig(context, id, path); },
    overrides: (exclude: string | null) => create.getLastProjectOverrides(projectRepo as never, configManager as never, exclude ?? undefined),
    defaults: (exclude: string | null) => create.getLastProjectAgentDefaults(projectRepo as never, exclude ?? undefined),
    'default-agent': () => create.resolveDefaultAgent(configManager as never),
    'at-path': (path: string) => create.findProjectAtPath(projects(), path)?.id ?? null,
    remove: (given: Removal) => removal.removeProjectFolder(given),
    delete: (path: string, given: Removal) => removal.trackProjectDeletion(path, (signal) => removal.removeProjectFolder(given, signal)),
    settle: (path: string) => removal.settleProjectDeletion(path),
    search: (cwd: string, query: string, limit: number) => searchProjectEntries({ cwd, query, limit }),
    clear: (cwd: string | null) => { clearProjectEntrySearchCache(cwd ?? undefined); },
  } as Methods;
}

const projectScenarios = (inputs: Array<[ProjectWorld, Call[]]>) => ({ ...scenarios(app, inputs), files: (world: ProjectWorld) => world.files ?? {}, platform: 'linux' });

const now = (name: string, answer: unknown): Call => ['now', name, answer];
const theme = { theme: 'night', agent: { cliPaths: {} } };
const known = [
  { id: 'old', path: '/old', last_opened: '2026-12-01T00:00:00.000Z', default_model: 'opus' },
  { id: 'new', path: '/new', last_opened: '2026-12-03T00:00:00.000Z', default_model: '', default_effort: '' },
  { id: 'mid', path: '/mid', last_opened: '2026-12-02T00:00:00.000Z', default_effort: 'high' },
  { id: 'never', path: '/never', last_opened: '' },
];
const byPath = (answers: Record<string, unknown>) => ({ 'load-overrides': { $by: answers } });
const app1 = { '/app/README.md': 'x' };
const remote = { hostId: 'host-1', path: '/home/dev/app' };
const wanted = { name: 'App', path: '/home/dev/app', remote };
const prepared = { name: 'App', path: '/shells/app', remote };
const MAKING: Array<[ProjectWorld, Call[]]> = [
  // The first project of all.
  [{ files: app1, answers: { 'agent-names': ['claude', 'codex', 'gemini'], 'cli-paths': { codex: '/chosen/codex' }, detect: { $each: [{ $throws: 'No CLI' }, { found: true }] } } }, [['register', '/app', null], ['files']]],
  [{ files: app1, answers: { 'agent-names': ['claude', 'codex'], detect: { found: false } } }, [['register', '/x/../app/', { name: '  Mine ' }], ['default-agent'], ['register', '/app', { name: ' ', defaultAgent: 'kimi' }], ['register', '/app', { defaultAgent: '' }]]],
  // What it takes from the others.
  [{ files: app1, projects: known, answers: byPath({ '/new': {}, '/mid': { agent: { cliPaths: {} } }, '/old': theme }) }, [
    ['register', '/app', { defaultAgent: 'codex' }], ['overrides', null], ['overrides', '/old'], ['defaults', null], ['defaults', '/mid'], ['defaults', '/old'],
    ['at-path', '/mid'], ['at-path', '/mid/'], ['at-path', '/MID'], ['at-path', '/nobody'],
  ]],
  [{ projects: known.slice(3), answers: byPath({}) }, [['overrides', null], ['defaults', null], ['at-path', '/never']]],
  // Folders it refuses.
  [{ files: { ...app1, '/held/.kangentic': 'a file' }, answers: { hidden: ['/app'] } }, [['register', '/app', null], ['register', '/gone', null], ['register', '/held', null], ['files']]],
  [{ files: app1, answers: { create: { $throws: 'The database is locked' } } }, [['register', '/app', { defaultAgent: 'codex' }], ['create', { name: 'App', path: '/app' }]]],
  [{ files: app1, answers: { 'first-design-agent': { $throws: 'The projects cannot be read' } } }, [['register', '/app', { defaultAgent: 'codex' }], ['create', { name: 'App', path: '/app' }]]],
  // The dialog's.
  [{ projects: known }, [
    ['create', { name: 'App', path: '/app' }], ['create', { name: 'App', path: '/app', github_url: 'https://example.com/a', default_agent: 'codex', default_model: null, default_effort: 'low' }], ['create', { name: 'App', path: '/app', remote: null, default_model: 'haiku' }],
  ]],
  [{ projects: known, answers: { 'prepare-remote': prepared } }, [
    ['create', wanted], now('create', { $throws: 'The database is locked' }), ['create', wanted], now('remove-shell-folder', { $throws: 'The folder is held' }), ['create', wanted],
    now('prepare-remote', { $throws: 'The host has no such folder' }), ['create', wanted],
  ]],
  [{ answers: { 'no-admin': true } }, [['create', wanted]]],
  [{ answers: { 'no-hosting': true } }, [['create', wanted]]],
  // A deletion of the same folder is called off first.
  [{ files: app1, answers: { 'delete-removed': false, 'remove-folder': { $after: 1000 } } }, [
    ['delete', '/app', { projectPath: '/x', worktreePaths: [], worktreePathsListed: true, reapLeftRunning: false }], ['create', { name: 'App', path: '/app' }], ['register', '/app', { defaultAgent: 'codex' }],
  ]],
  ...([['create', { name: 'App', path: '/app' }], ['register', '/app', { defaultAgent: 'codex' }]] as Call[]).map((making): [ProjectWorld, Call[]] => [{ files: { ...app1, '/app/.kangentic/x': '' }, answers: { 'delete-removed': false, 'remove-folder': { $after: 1000 } } }, [
    ['delete', '/app', { projectPath: '/app', worktreePaths: [], worktreePathsListed: true, reapLeftRunning: false }], making, ['tick', 1000],
  ]]),
];

const TOOLS: Array<[ProjectWorld, Call[]]> = [
  [{ files: app1, answers: { tools: 'http://127.0.0.1:4000/mcp' } }, [['sync-tools', 'p', '/app'], ['files'], now('mcp-enabled', false), ['sync-tools', 'p', '/app'], ['files'], ['sync-tools', 'p', '/app']]],
  [{ files: { '/app/.kangentic/mcp-config.json': '{}' } }, [['sync-tools', 'p', '/app'], ['files']]],
  [{ files: { '/held/.kangentic': 'a file' }, answers: { tools: 'http://127.0.0.1:4000/mcp' } }, [['sync-tools', 'p', '/held'], ['files']]],
];

const given = (changes: object = {}) => ({ projectPath: '/app', worktreePaths: ['/app/.kangentic/worktrees/one', '/app/.kangentic/worktrees/two'], worktreePathsListed: true, reapLeftRunning: false, ...changes });
const own = { '/app/.kangentic/config.json': '{}' };
const failing = { 'remove-folder': { $throws: 'EBUSY: the folder is held' }, holders: 'own_tree' };
const REMOVALS: Array<[ProjectWorld, Call[]]> = [
  [{ files: own, answers: { 'delete-removed': false } }, [['remove', given()], ['remove', given({ worktreePaths: [] })], ['delete', '/app', given()]]],
  [{ files: own, answers: { 'delete-removed': true } }, [['remove', given()]]],
  [{ files: own, answers: { 'clear-links': { $by: { '/app/.kangentic/worktrees/one': false } } } }, [['remove', given()]]],
  [{ files: own }, [['remove', given({ worktreePathsListed: false })]]],
  [{ files: app1, answers: { 'delete-removed': true } }, [['remove', given()]]],
  [{ files: own, answers: failing }, [['remove', given()], now('was-sent', true), ['remove', given({ reapLeftRunning: true })], now('shutting-down', true), ['remove', given()]]],
  ...[999, 5000, 30_000, 120_000].map((after): [ProjectWorld, Call[]] => [
    { files: own, answers: { ...failing, 'remove-folder': { $after: after, $value: failing['remove-folder'] } } }, [['remove', given()], ['tick', after]],
  ]),
  [{ files: own, answers: { ...failing, 'remove-folder': { $after: 1000, $value: failing['remove-folder'] } } }, [
    ['delete', '/app', given()], ['tick', 10], ['delete', '/app/', given()], ['tick', 10], ['delete', '/other', given()], ['settle', '/none'], ['settle', '/app'], ['settle', '/app'], ['tick', 980], ['tick', 10], ['tick', 10], ['settle', '/app'],
  ]],
];

const TREE = [
  'README.md', 'src/main/index.ts', 'src/main/ipc/index.ts', 'src/renderer/index.tsx', 'src/main/ipc/helpers/project-create.ts', 'docs/index.md', 'docs/Main page.md', 'zeta/alpha.txt', 'Zebra.txt', 'apple.txt', 'Äpfel.txt', '.github/workflows/ci.yml',
  'packages/dist/out.js', 'node_modules/a/index.js', 'dist/index.js', 'src/dist/kept.ts', '.kangentic/config.json', 'x', 'i/n/d/e/x.md', 'src/\u{1F680}rocket.ts', 'İstanbul.md',
];
const onDisk = Object.fromEntries(TREE.map((file) => [`/app/${file}`, '']));
const listed = (files: string[], tag = 'H') => files.map((file) => `${tag} ${file}\0`).join('');
const inRepository = (changes: Record<string, GitRun> = {}) => ({ git: { $by: { 'rev-parse': { out: 'true\n' }, 'ls-files': { out: listed(TREE) }, 'check-ignore': { code: 1 }, ...changes } } });
const outside = { git: { $by: { 'rev-parse': { code: 128 } } } };
const QUERIES = ['', 'index', 'INDEX.TS', ' @src/main', './docs', '../..//readme', 'main', 'src/main/index.ts', 'idx', 'smi', 'zz', 'a', 'x', 'i\u0307stanbul', '\u{1F680}', 'ä', 'nd', 'pc.ts', 'index.md', '@', 'dist'];
const look = (query = '', limit = 50): Call => ['search', '/app', query, limit];
const SEARCHES: Array<[ProjectWorld, Call[]]> = [
  [{ files: onDisk, answers: inRepository() }, [...QUERIES.map((query) => look(query)), ...[0, -1, 1, 2.9, 3, 21].map((limit) => look('i', limit))]],
  [{ files: onDisk, answers: outside }, QUERIES.map((query) => look(query))],
  // What git ignores, and what is listed twice.
  [{ answers: inRepository({ 'check-ignore': { out: 'docs/index.md\0Zebra.txt\0nobody\0' } }) }, [look()]],
  [{ answers: inRepository({ 'ls-files': { out: `${listed(['a.txt', 'a.txt', 'b\\c.txt', 'd/e.txt'])}H \0\0?` } }) }, [look()]],
  [{ answers: inRepository({ 'ls-files': { out: '' } }) }, [look()]],
  // A sparse checkout leaves some of its files out.
  [{ files: { '/app/here.txt': '', '/app/twice.txt': '' }, answers: inRepository({ 'ls-files': { out: listed(['here.txt', 'gone.txt', 'deep/gone.txt', 'both.txt'], 'S') + listed(['both.txt', 'unsure.txt']) } }) }, [look()]],
  // Git fails in each of its three runs.
  ...([{ code: 128 }, { code: null }, { error: 'spawn git ENOENT' }, { error: 'spawn git ENOENT', silent: true }, { out: 'false\n' }] as GitRun[]).map((run): [ProjectWorld, Call[]] => [{ files: app1, answers: inRepository({ 'rev-parse': run }) }, [look()]]),
  ...([{ code: 128 }, { error: 'spawn git ENOENT' }] as GitRun[]).map((run): [ProjectWorld, Call[]] => [{ files: onDisk, answers: inRepository({ 'ls-files': run, 'check-ignore': { out: 'docs\0README.md\0' } }) }, [look()]]),
  ...([{ code: 128 }, { code: null }, { error: 'spawn git ENOENT' }] as GitRun[]).map((run): [ProjectWorld, Call[]] => [{ answers: inRepository({ 'check-ignore': run }) }, [look('', 3)]]),
  [{ files: app1, answers: inRepository({ 'rev-parse': { silent: true } }) }, [look(), ['tick', 19_999], ['tick', 1], ['tick', 20_000]]],
  [{ files: app1, answers: inRepository({ 'ls-files': { bytes: 64 * 1024 * 1024 + 1, silent: true } }) }, [look()]],
  // More files than the index holds, in more than one question about what is ignored.
  [{ answers: inRepository({ 'ls-files': { many: 25_001 } }) }, [look('', 1), look('25000', 5), look('24999', 5)]],
  [{ answers: inRepository({ 'ls-files': { many: 25_000 }, 'check-ignore': { code: 128 } }) }, [look('', 1), look('24999', 25_000)]],
  // The folder is read again after a while, or once it is forgotten.
  [{ files: app1, answers: outside }, [
    look(), ['tick', 14_999], look(), ['tick', 1], look(), ['search', '/', '', 5], ['search', '/app/', '', 5], ['clear', '/app/'], look(), ['clear', '/other'], look(), ['clear', null], look(), ['clear', ''], look(),
    ...['/b', '/c', '/d', '/e'].map((folder): Call => ['search', folder, '', 5]),
  ]],
  [{ files: { '/a/1': '', '/b/1': '', '/c/1': '', '/d/1': '', '/e/1': '' }, answers: outside }, [...['/a', '/b', '/c', '/d', '/a', '/e', '/a', '/b', '/e', '/d'].map((folder): Call => ['search', folder, '', 5])]],
  // Two who ask at once share one look, unless it is forgotten meanwhile.
  [{ files: app1, answers: { git: { code: 128, after: 100 } } }, [look(), look('read'), ['tick', 100], ['tick', 100], look(), ['tick', 15_000], look(), ['tick', 100], ['clear', '/app'], look(), ['tick', 100], look(), ['tick', 100], look()]],
  [{ files: app1, answers: { git: { code: 128, after: 100 } } }, [['search', '/none', '', 5], ['search', '/none', '', 5], ['tick', 100], ['tick', 100], ['search', '/none', '', 5]]],
];

export default {
  'projects-made': projectScenarios(MAKING),
  'project-tools': projectScenarios(TOOLS),
  'project-folders-removed': projectScenarios(REMOVALS),
  'project-entries': projectScenarios(SEARCHES),
};

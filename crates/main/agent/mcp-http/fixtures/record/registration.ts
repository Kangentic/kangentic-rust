// The projects an agent sees, and the ones it adds.
import fs from 'node:fs';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { registerProjectTools } from '../../../../../../src/main/agent/mcp-http/project-tools';
import type { RegisterProjectInput } from '../../../../../../src/main/agent/mcp-http/register-project';
import { setRemoteGitResolver } from '../../../../../../src/main/git/remote-git';
import type { Project, ProjectCreateInput } from '../../../../../../src/shared/types';
import { callTool, collect, open, openDatabase, OWN, plain, projectRow, type World } from './world';

type Applied = { applied: boolean; warnings: string[]; defaultBaseBranch?: string } | { throws: string };
interface Setup extends World {
  /** Projects of a removed host. */
  hidden?: Partial<Project>[];
  /** What `kangentic.json` gives. */
  board?: Applied;
  overrides?: Record<string, unknown>;
  overridesFail?: boolean;
  /** What git prints for each of its commands. `null` is a failure. */
  git?: Record<string, string | null>;
  /** Without it the app has no remote projects. */
  hosts?: { id: string; name: string }[];
  probe?: { exists: boolean; path: string; isGitRepo: boolean };
  hostFile?: { exists: boolean; content?: string; truncated?: boolean } | { throws: string };
  writeFails?: boolean;
}

const gives = <Value>(answer: Value | { throws: string }): Value => {
  if (typeof answer === 'object' && answer !== null && 'throws' in answer) throw new Error(answer.throws);
  return answer as Value;
};
const NEW = 'cccccccc-0000-4000-8000-000000000003';

/** Asks for the projects, adds one for each input at the same time, and asks again. */
async function register(setup: Setup, requests: RegisterProjectInput[], _files: Record<string, string>): Promise<unknown> {
  const { resolver, ipcContext, projects, log } = open(setup);
  const hidden = (setup.hidden ?? []).map(projectRow);
  agentRegistry.list = () => [];
  const loose = ipcContext as unknown as Record<string, Record<string, unknown>>;
  Object.assign(loose.projectRepo, {
    listHidden: () => hidden,
    listIncludingHidden: () => [...projects, ...hidden],
    listOnHost: (hostId: string) => [...projects, ...hidden].filter((project) => project.remote?.hostId === hostId),
    create: ({ name, path, remote }: ProjectCreateInput) => {
      log.push({ create: name, path, remote: remote ?? null });
      const project = projectRow({ id: NEW, name, path, ...(remote ? { remote } : {}) });
      openDatabase(setup, NEW);
      projects.push(project);
      return project;
    },
  });
  const isSeed = (overrides: object): boolean => Object.keys(overrides).length === 0;
  Object.assign(loose.configManager, {
    load: () => ({ agent: { cliPaths: {} }, ...setup.config }),
    getProjectOverridableDefaults: () => ({}),
    loadProjectOverrides: (folder: string) => (projects.some((project) => project.id === NEW && project.path === folder) ? setup.overrides : undefined),
    saveProjectOverrides: (folder: string, overrides: object) => { if (!isSeed(overrides)) log.push({ save: plain(overrides), folder }); },
    projectOverridesWritten: async () => !setup.overridesFail,
  });
  const applied = setup.board ?? { applied: true, warnings: [] };
  Object.assign(loose.boardConfigManager, {
    getDefaultBaseBranchForPath: () => setup.baseBranch ?? undefined,
    applyConfig: (projectId: string, folder: string) => { log.push({ apply: projectId, folder }); return gives(applied); },
    applyConfigFromContent: (projectId: string, content: string) => { log.push({ apply: projectId, content }); return gives(applied); },
    rememberHostTeamFile: (folder: string, content: string | null) => { log.push({ remember: content, folder }); },
  });
  const files = setup.hosts && {
    admin: {
      probeRemoteFolder: async (hostId: string, folder: string) => { log.push({ probe: folder, hostId }); return setup.probe; },
      prepareRemoteProject: async (input: ProjectCreateInput) => ({ ...input, path: '/shell/app' }),
    },
    hosts: { list: () => setup.hosts, getById: (id: string) => setup.hosts?.find((host) => host.id === id) },
    hostService: {
      readFile: async (hostId: string, file: string, most: number) => { log.push({ readFile: file, hostId, most }); return gives(setup.hostFile ?? { exists: false }); },
    },
  };
  Object.assign(ipcContext, {
    remoteHosting: files,
    mainWindow: { isDestroyed: () => false, webContents: { send: () => { log.push({ listChanged: true }); } } },
    mcpServerHandle: { token: 't', urlForProject: (projectId: string) => { log.push({ sync: projectId }); return 'http://127.0.0.1:1'; } },
  });
  setRemoteGitResolver((folder) => ({
    run: async (args: readonly string[], options?: { timeoutMs?: number }) => {
      log.push({ git: args, folder, timeoutMs: options?.timeoutMs });
      const printed = setup.git?.[args[0]] ?? null;
      return { code: printed === null ? 1 : 0, stdout: Buffer.from(printed ?? ''), stderr: '' };
    },
  }) as unknown as ReturnType<Parameters<typeof setRemoteGitResolver>[0] & object>);
  if (setup.writeFails) {
    // The recorder's disk in memory, on which nothing else can refuse a write.
    const disk = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;
    const set = disk.set.bind(disk);
    disk.set = (file, content) => {
      if (file.includes('.tmp.')) throw Object.assign(new Error('EPERM: operation not permitted'), { code: 'EPERM' });
      return set(file, content);
    };
  }
  try {
    const tools = collect((server) => registerProjectTools(server, resolver));
    const before = await callTool(tools, 'kangentic_list_projects', {});
    const results = await Promise.all(requests.map((request) => callTool(tools, 'kangentic_register_project', request as unknown as Record<string, unknown>)));
    const after = await callTool(tools, 'kangentic_list_projects', {});
    const local = projects.map(({ path }) => `${path}/kangentic.local.json`).find((file) => fs.existsSync(file) && fs.statSync(file).isFile());
    return { before, results, after, log: log.filter((entry) => !('read' in entry)), local: local ? fs.readFileSync(local, 'utf-8') : null };
  } finally {
    setRemoteGitResolver(null);
  }
}

type Case = [Setup, RegisterProjectInput[], Record<string, string>];
const GIT = { 'symbolic-ref': 'trunk\n', 'for-each-ref': 'refs/heads/trunk\n' };
const REPO = { '/repos/app/.git/HEAD': 'x' };
const TEAM = { ...REPO, '/repos/app/kangentic.json': '{}' };
const app = (more: Partial<RegisterProjectInput> = {}): RegisterProjectInput[] => [{ path: '/repos/app', ...more }];
const HOSTS = [{ id: 'h1', name: 'Build Box' }, { id: 'h2', name: 'build box' }, { id: 'h3', name: 'H1' }];
const there = { exists: true, path: '/srv/app', isGitRepo: true };
const remote = (id: string, hostId: string, path: string): Partial<Project> => ({ id, name: `Remote ${id}`, path: `/shell/${id}`, remote: { hostId, path } });
const onHost = (setup: Setup, more: Partial<RegisterProjectInput> = {}): Case => [{ git: GIT, hosts: HOSTS, probe: there, ...setup }, [{ path: '~/app', host: 'build box', ...more }], { '/shell/app/note.txt': '' }];
const local = (text: string): Record<string, string> => ({ ...TEAM, '/repos/app/kangentic.local.json': text });
const OTHER_BRANCH: Setup = { git: GIT, baseBranch: 'develop' };

const HERE: Case[] = [
  [{ git: GIT }, app(), REPO], [{ git: GIT }, app({ name: '  My App ', baseBranch: ' trunk ' }), REPO], [{}, app(), REPO],
  [{ git: { 'symbolic-ref': ' \n', 'for-each-ref': '' } }, app(), REPO], [{ git: GIT, overrides: { theme: 'dark', git: { copyFiles: ['a'], defaultBaseBranch: 'old' } }, overridesFail: true }, app(), REPO],
  [{ git: GIT, baseBranch: '' }, app(), REPO], [{ git: GIT, board: { applied: false, warnings: ['A warning.'] }, overridesFail: true }, app(), TEAM],
  [OTHER_BRANCH, app(), TEAM], [OTHER_BRANCH, app({ baseBranch: 'develop' }), TEAM], [OTHER_BRANCH, app({ baseBranch: 'release/2' }), TEAM],
  ...['{"a":1,"defaultBaseBranch":"x","b":"\u00e9"}', '\uFEFF{"a":1}', '  \n', '[1]', 'null', '{', '{"2":1,"b":2,"1":3}'].map((text): Case => [OTHER_BRANCH, app({ baseBranch: 'next' }), local(text)]),
  [OTHER_BRANCH, app({ baseBranch: 'next' }), { ...TEAM, '/repos/app/kangentic.local.json/x': '' }],
  [{ ...OTHER_BRANCH, writeFails: true }, app({ baseBranch: 'next' }), TEAM],
  [{ git: GIT, board: { applied: false, warnings: ['A warning.', 'Another.'] } }, app(), TEAM], [{ git: GIT, board: { throws: 'database is locked' } }, app(), TEAM],
  [{ git: GIT, sql: { [NEW]: ["UPDATE swimlanes SET is_ghost = 1 WHERE position = 1"] } }, app(), REPO],
  [{ git: GIT }, [...app(), ...app()], REPO], [{ git: GIT }, app({ name: ' ' }), REPO], [{ git: GIT }, app({ name: 'WEBSITE' }), REPO],
  [{ git: GIT, hidden: [{ id: 'z', name: 'Old App' }] }, app({ name: 'old app' }), REPO],
  ...['', ' ', '-x', 'a..b', 'a b', 'a~b', 'a^', 'a:b', 'a?', 'a*', 'a[', 'a\\b', 'a\u00a0b'].map((baseBranch): Case => [{ git: GIT }, app({ baseBranch }), REPO]),
  [{ git: GIT }, [{ path: 'repos/app' }], REPO], [{ git: GIT }, [{ path: '/repos/app/../app/' }], REPO], [{ git: GIT }, [{ path: '/repos/nope' }], REPO], [{ git: GIT }, [{ path: '/repos/app/.git/HEAD' }], REPO],
  [{ git: GIT }, app(), { '/repos/app/a': '' }], [{ git: GIT }, [{ path: '/repos/kangentic/' }], {}], [{ git: GIT }, [{ path: '/' }], { '/.git/HEAD': '' }], [{ git: GIT }, [{ path: '/', name: 'Root' }], { '/.git/HEAD': '' }],
  [{ git: GIT }, [{ path: '/repos/app/.kangentic/worktrees/4' }], { '/repos/app/.kangentic/worktrees/4/.git': 'x' }],
  [{ git: GIT, projects: [] }, app(), REPO], [{ git: GIT }, app({ host: ' ' }), REPO], [{ git: GIT }, app({ host: 'nope' }), REPO], [{ git: GIT, hosts: HOSTS }, app({ host: ' nope ' }), REPO],
];
const ON_HOST: Case[] = [
  onHost({}), onHost({}, { host: 'h1' }), onHost({}, { host: 'H1' }), onHost({}, { host: ' BUILD BOX ', name: 'Mine', baseBranch: 'trunk' }),
  onHost({ hostFile: { exists: true, content: '{"a":1}' }, board: { applied: true, warnings: ['W.'], defaultBaseBranch: 'develop' }, baseBranch: 'develop' }),
  onHost({ hostFile: { exists: true, content: '{"a":1}' }, board: { applied: true, warnings: [], defaultBaseBranch: 'develop' }, baseBranch: 'next' }, { baseBranch: 'next' }),
  onHost({ hostFile: { exists: true, content: '{' }, board: { applied: false, warnings: ['Not JSON.'] } }),
  onHost({ hostFile: { exists: true, content: 'x', truncated: true } }), onHost({ hostFile: { throws: 'The host is not connected.' } }), onHost({ hostFile: { exists: true, content: '' } }),
  onHost({ hostFile: { exists: true, content: '{}' }, board: { throws: 'database is locked' } }),
  onHost({ probe: { ...there, exists: false } }), onHost({ probe: { ...there, isGitRepo: false } }), onHost({ probe: { ...there, path: '/srv/app/.kangentic/worktrees/4' } }),
  onHost({ probe: { ...there, path: '/' } }), onHost({ probe: { ...there, path: '/srv/website' } }), onHost({ hidden: [remote('r1', 'h1', '/srv/app')] }), onHost({ hidden: [remote('r1', 'h2', '/srv/app')] }), onHost({ hidden: [remote('r1', 'h1', '/srv/app')], probe: { ...there, exists: false } }),
  onHost({ projects: [{ ...remote('r', 'h2', '/srv/r'), id: OWN }] }, { host: undefined }), onHost({ projects: [{ ...remote('r', 'gone', '/srv/r'), id: OWN }] }, { host: undefined }),
  onHost({ projects: [{ ...remote('r', 'h2', '/srv/r'), id: OWN }], hosts: undefined }, { host: undefined }),
];
const drive = (files: Record<string, string>): Record<string, string> => Object.fromEntries(Object.entries(files).map(([file, text]) => [`C:${file}`, text]));
const WINDOWS_PROJECTS: Partial<Project>[] = [{ id: OWN, name: 'Kangentic', path: 'C:\\repos\\kangentic' }];
const WINDOWS: Case[] = [
  ['C:\\repos\\app', REPO], ['c:/repos/app/', REPO], ['\\repos\\app', REPO], ['/repos/app', REPO], ['\\\\server\\share\\app', REPO], ['C:repos', REPO], ['c:\\REPOS\\Kangentic\\', {}], ['C:\\', { '/.git/HEAD': '' }],
].map(([path, files]): Case => [{ git: GIT, projects: WINDOWS_PROJECTS }, [{ path: path as string }], drive(files as Record<string, string>)]);
WINDOWS.push([{ ...OTHER_BRANCH, projects: WINDOWS_PROJECTS }, [{ path: 'C:\\repos\\app', baseBranch: 'next' }], drive(TEAM)]);
WINDOWS.push(onHost({ projects: WINDOWS_PROJECTS }));

const files = (_setup: Setup, _requests: RegisterProjectInput[], given: Record<string, string>): Record<string, string> => given;
export default {
  registrations: { call: register, files, platform: 'linux', inputs: [...HERE, ...ON_HOST] },
  'registrations-windows': { call: register, files, platform: 'win32', inputs: WINDOWS },
  'listed-projects': {
    call: async (world: World) => { const { resolver } = open(world); return callTool(collect((server) => registerProjectTools(server, resolver)), 'kangentic_list_projects', {}); },
    inputs: [[{}], [{ projects: [] }], [{ projectsFail: 'disk I/O error' }], [{ projects: [{ ...remote('r', 'h1', '/srv/r'), id: OWN }, { id: 'n', name: 'N' }] }]],
  },
};

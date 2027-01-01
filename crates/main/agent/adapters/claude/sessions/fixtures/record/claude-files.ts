import { TURN_SCAN_HEAD_BYTES } from '../../../../../../../../src/main/agent/adapters/claude/background-sessions';
import { claudeRunningHomeMayHold, proveClaudeConversationGone, proveClaudeConversationGoneOnHost } from '../../../../../../../../src/main/agent/adapters/claude/conversation-gone';
import { migrateClaudeProjectData } from '../../../../../../../../src/main/agent/adapters/claude/project-relocation';
import { ensureRemoteClaudeSpawnConfig, remoteClaudeSpawnPatch } from '../../../../../../../../src/main/agent/adapters/claude/remote-trust';
import { describeClaudeResumeTranscript } from '../../../../../../../../src/main/agent/adapters/claude/resume-transcript';
import { claudeProjectSlug } from '../../../../../../../../src/main/agent/adapters/claude/transcript-parser';
import { declineExternalClaudeMdImports, ensureClaudeSpawnConfig, ensureMcpServerTrust, ensureWorktreeTrust, removeWorktreeEntry, sweepRemovedFolderEntries } from '../../../../../../../../src/main/agent/adapters/claude/trust-manager';
import type { CliPlace, SshCliPlace } from '../../../../../../../../src/main/agent/shared/cli-target';
import { each, onDisk, put, withLast } from '../../../adapter/fixtures/record/disk';

type Files = Record<string, string>;
const json = (value: unknown) => JSON.stringify(value);

/** `kind` on the value itself is what the Rust side reads a place from. */
const placeOf = (kind: string | undefined): CliPlace | null => (kind === 'wsl' ? { kind: 'wsl', distro: 'Ubuntu', facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' } } : null);
const withHome = async <Result>(configDir: string | undefined, call: () => Promise<Result>): Promise<Result> => {
  if (configDir !== undefined) process.env.CLAUDE_CONFIG_DIR = configDir;
  try { return await call(); } finally { delete process.env.CLAUDE_CONFIG_DIR; }
};

// ---- trust-manager

type Trust = { files?: Files; call: string; path?: string; place?: string; configDir?: string };
const trust = onDisk(({ call, path = '', place, configDir }: Trust) => withHome(configDir, async () => {
  const at = placeOf(place);
  switch (call) {
    case 'worktree': return ensureWorktreeTrust(path, at);
    case 'server': return ensureMcpServerTrust(path);
    case 'imports': return declineExternalClaudeMdImports(path);
    case 'spawn': return ensureClaudeSpawnConfig(path, at);
    case 'remove': return removeWorktreeEntry(path, at);
    default: return sweepRemovedFolderEntries();
  }
}));

const trustCases = (home: string, root: string, separator: string): Trust[] => {
  const at = (...parts: string[]) => [root, ...parts].join(separator);
  const key = (...parts: string[]) => at(...parts).replaceAll('\\', '/');
  const file = `${home.replaceAll('\\', '/')}/.claude.json`;
  const state = (projects: unknown, more: object = {}) => ({ [file]: json({ oauthAccount: { é: '🚀' }, projects, ...more }) });
  const repo = at('repo');
  const worktree = at('repo', '.kangentic', 'worktrees', 'task-1');
  const preview = at('checkout', '.kangentic', 'data', 'preview-projects', 'project-1');
  const previewTask = [preview, '.kangentic', 'worktrees', 'task-2'].join(separator);
  const own = { hasTrustDialogAccepted: false, allowedTools: ['Bash(npm test)'], note: 1 };
  const repository = { [`${key('repo')}/.git/HEAD`]: 'ref: refs/heads/main\n' };
  const linked = { ...repository, [`${key('repo')}/.git/worktrees/task-1/commondir`]: '../..\n', [`${worktree.replaceAll('\\', '/')}/.git`]: `gitdir: ${at('repo', '.git', 'worktrees', 'task-1')}\n` };
  const all = { [key('repo')]: { enabledMcpjsonServers: ['github'] }, [key('repo', '.kangentic', 'worktrees', 'task-1')]: { a: 1 }, [key('REPO', '.kangentic', 'worktrees', 'TASK-1')]: { b: 1 }, [key('gone', '.kangentic', 'worktrees', 'x')]: {}, [key('user')]: {} };
  const broken = ['', 'not json', '[]', 'null', '5', '{"projects":', '\ufeff{}'];
  return [
    ...['worktree', 'server', 'imports', 'spawn'].flatMap((call): Trust[] => [
      { call, path: repo }, { call, path: `${worktree}${separator}` }, ...broken.map((text) => ({ call, path: repo, files: { [file]: text } })),
      ...[undefined, null, 'x', 7, {}, [], ['a'], { [key('repo')]: null }, { [key('repo')]: own }, ...['', 0, false, 'xy', 7, true, ['a']].map((entry) => ({ [key('repo')]: entry }))].map((projects) => ({ call, path: repo, files: state(projects) })),
    ]),
    { call: 'worktree', path: worktree, files: state({ [key('repo')]: { enabledMcpjsonServers: ['github', 7] } }) }, { call: 'worktree', path: worktree, files: state({ [key('repo')]: { enabledMcpjsonServers: 'github' } }) }, { call: 'worktree', path: worktree, files: state({ [key('repo')]: { enabledMcpjsonServers: ['github'] }, [key('repo', '.kangentic', 'worktrees', 'task-1')]: { enabledMcpjsonServers: ['own'] } }) },
    { call: 'worktree', path: repo, files: state({ [key('repo')]: { hasTrustDialogAccepted: true } }) }, { call: 'worktree', path: repo, files: state({ [key('repo')]: { hasTrustDialogAccepted: 'true' } }) },
    { call: 'server', path: repo, files: state({ [key('repo')]: { enabledMcpjsonServers: ['a', 'kangentic'] } }) }, { call: 'server', path: repo, files: state({ [key('repo')]: { enabledMcpjsonServers: ['a'], z: 1 } }) }, { call: 'server', path: repo, files: state({ [key('repo')]: { enabledMcpjsonServers: 'kangentic' } }) },
    ...[{ hasClaudeMdExternalIncludesApproved: true }, { hasClaudeMdExternalIncludesApproved: 'yes', b: 1 }, { hasClaudeMdExternalIncludesWarningShown: true }, { hasClaudeMdExternalIncludesWarningShown: false }].map((entry) => ({ call: 'imports', path: preview, files: state({ [preview.replaceAll('\\', '/')]: entry }) })),
    { call: 'spawn', path: worktree, files: { ...linked, ...state({ [key('repo')]: { enabledMcpjsonServers: ['github'] } }) } }, { call: 'spawn', path: repo, files: repository }, { call: 'spawn', path: at('repo', 'packages', 'web'), files: repository }, { call: 'spawn', path: preview }, { call: 'spawn', path: previewTask }, { call: 'spawn', path: [home, 'api'].join(separator), files: { [`${home.replaceAll('\\', '/')}/.git/HEAD`]: '' } },
    { call: 'spawn', path: repo, files: state({ [key('repo')]: { hasTrustDialogAccepted: true, enabledMcpjsonServers: ['kangentic'] } }, { diffSidebarOpen: false }) }, { call: 'spawn', path: repo, files: state({ [key('repo')]: { hasTrustDialogAccepted: true, enabledMcpjsonServers: ['kangentic'] } }, { diffSidebarOpen: true }) },
    { call: 'spawn', path: repo, configDir: at('account') , files: { [`${key('account')}/x`]: '' } },
    ...[worktree, repo, at('user'), preview].map((path) => ({ call: 'remove', path, files: state(all) })), { call: 'remove', path: worktree, files: state([1]) }, { call: 'remove', path: worktree, files: state(null) }, { call: 'remove', path: worktree },
    { call: 'sweep' }, { call: 'sweep', files: { [file]: 'x' } }, { call: 'sweep', files: state([1]) }, { call: 'sweep', files: state(all) }, { call: 'sweep', files: { ...state(all), [`${key('repo')}/a`]: '' } }, { call: 'sweep', files: { ...state({ ...all, [preview.replaceAll('\\', '/')]: {} }), [`${key('repo')}/.kangentic/worktrees/task-1/a`]: '', [`${key('checkout')}/a`]: '', [`${key('gone')}/a`]: '' } },
  ];
};
const distro = { '//wsl.localhost/Ubuntu/home/dev/x': '' };
const distroCases: Trust[] = [
  ...['worktree', 'spawn'].flatMap((call) => ['C:\\p\\repo', 'C:\\p\\repo\\.kangentic\\worktrees\\task-1', '\\\\wsl.localhost\\Ubuntu\\home\\dev\\repo', 'C:\\c\\.kangentic\\data\\preview-projects\\project-1'].map((path) => ({ call, path, place: 'wsl', files: { ...distro, 'C:/p/repo/.git/HEAD': '', '//wsl.localhost/Ubuntu/home/dev/.git/HEAD': '' } }))),
  { call: 'remove', path: 'C:\\p\\repo\\.kangentic\\worktrees\\task-1', place: 'wsl', files: { '//wsl.localhost/Ubuntu/home/dev/.claude.json': json({ projects: { '/mnt/c/p/repo/.kangentic/worktrees/task-1': {}, '/mnt/c/p/repo': {} } }), 'C:/Users/dev/.claude.json': json({ projects: { 'C:/p/repo/.kangentic/worktrees/task-1': {} } }) } },
];

// ---- project-relocation

type Move = { files: Files; from: string; to: string; configDir?: string };
const relocate = onDisk(({ from, to, configDir }: Move) => withHome(configDir, () => migrateClaudeProjectData(from, to)));
const moves = (home: string, old: string, next: string, separator: string): Move[] => {
  const slash = (path: string) => path.replaceAll('\\', '/');
  const under = (path: string, name: string) => [path, '.kangentic', 'worktrees', name].join(separator);
  const folder = (path: string, at = `${slash(home)}/.claude`) => `${at}/projects/${claudeProjectSlug(path)}`;
  const file = `${slash(home)}/.claude.json`;
  /** Conversations in the old folder. The recorder cannot rename a folder, so each new one is there already. */
  const conversations = (from: string, to: string, at?: string): Files => ({ [`${folder(from, at)}/c-1.jsonl`]: 'one', [`${folder(from, at)}/same.jsonl`]: 'old', [`${folder(to, at)}/same.jsonl`]: 'new', [`${folder(to, at)}/kept.jsonl`]: 'kept' });
  const projects = { [slash(old)]: { a: 1, é: '🚀' }, '/unrelated': { b: 2 }, [slash(under(old, 'gone'))]: { c: 3 }, [`${slash(old)}-more`]: { d: 4 } };
  const state = (entries: unknown) => ({ [file]: json({ first: 1, projects: entries, last: 2 }) });
  const move = (files: Files, more: Partial<Move> = {}): Move => ({ files, from: old, to: next, ...more });
  const long = 'x'.repeat(220);
  return [
    move({}), move(state(projects)), move({ ...conversations(old, next), ...conversations(under(old, 'task-1'), under(next, 'task-1')), [`${slash(under(next, 'task-1'))}/a`]: '' }), move({ ...state(projects), ...conversations(under(old, 'gone'), under(next, 'gone')) }),
    move(state({ [slash(next)]: { fresh: 1 }, ...projects })), move(state({ ...projects, [slash(next)]: { fresh: 1 } })), move(state({ [old]: { native: 1 }, [slash(old)]: { slash: 1 } })), move(state({ '/unrelated': {} })), move(state([slash(old)])), move(state(null)), move(state('x')), move({ [file]: '{"projects":' }), move({ [file]: '[]' }), move({ [file]: '{}' }),
    move(state(projects), { from: `${old}${separator}`, to: `${next}${separator}` }), move({ ...state({ [slash(`${old}${separator}${long}`)]: {} }), ...conversations(`${old}${separator}${long}`, `${next}${separator}${long}`) }, { from: `${old}${separator}${long}`, to: `${next}${separator}${long}` }),
    move({ ...conversations(old, next), ...conversations(old, next, '/account'), ...state(projects), '/account/.claude.json': json({ projects }) }, { configDir: '/account' }),
  ];
};

// ---- conversation-gone and resume-transcript

type Gone = { files: Files; paths?: string[]; configDir?: string; place?: string };
const ID = '2451ea6b-0035-47a3-bf0c-d2371074312c';
const gone = onDisk(({ paths, configDir, place }: Gone) => withHome(configDir, async () => [
  await proveClaudeConversationGone({ agentSessionId: ID, reportedPaths: paths ?? [`/home/dev/.claude/projects/-repo/${ID}.jsonl`], cwd: '/repo/sub', place: placeOf(place) }),
  await claudeRunningHomeMayHold(ID, placeOf(place)),
]));
const HOME_PROJECTS = '/home/dev/.claude/projects';
const holds = (root: string, name: string) => ({ [`${root}/${name}/${ID}.jsonl`]: '' });
const sibling = { [`${HOME_PROJECTS}/-other/x.jsonl`]: '' };
const goneCases: Gone[] = [
  { files: {} }, { files: sibling }, { files: { ...sibling, [`${HOME_PROJECTS}/stray.txt`]: '' } }, { files: sibling, paths: [] }, { files: holds(HOME_PROJECTS, '-repo') }, { files: holds(HOME_PROJECTS, '-repo-sub') }, { files: holds(HOME_PROJECTS, '-unrelated') },
  ...[[`c/${ID}.jsonl`], ['/c/other.jsonl'], ['/c/other.jsonl', `${HOME_PROJECTS}/-repo/${ID}.jsonl`], [`c/${ID}.jsonl`, `${HOME_PROJECTS}/-other/x.jsonl`], [`C:\\c\\${ID}.jsonl`]].map((paths) => ({ files: sibling, paths })),
  ...[{}, sibling, { ...sibling, ...holds('/account/projects', '-renamed') }, { ...sibling, '/account/projects/-repo/x': '' }, { '/account/projects/-repo/x': '' }, { ...sibling, '/account/x': '' }].map((files) => ({ files, paths: [`/account/projects/-repo/${ID}.jsonl`] })),
  ...[holds('/inherited/projects', '-a'), { '/inherited/projects/-a/x': '' }, { '/inherited/projects/-a/x': '', ...holds(HOME_PROJECTS, '-b') }, sibling, { '/inherited/projects': 'a file' }].map((files) => ({ files, configDir: '/inherited' })),
];
const windowsGone: Gone[] = [
  { files: {}, paths: [`/home/dev/.claude/projects/-repo/${ID}.jsonl`] }, { files: { 'C:/Users/dev/.claude/projects/-x/a': '' }, paths: [`C:\\Users\\dev\\.claude\\projects\\-repo\\${ID}.jsonl`] }, { files: { 'C:/Users/dev/.claude/projects/-x/a': '' }, paths: [`c:/users/dev/.claude/projects/-repo/${ID}.jsonl`] },
  ...[{}, { '//wsl.localhost/Ubuntu/home/dev/.claude/projects/-x/a': '' }, holds('//wsl.localhost/Ubuntu/home/dev/.claude/projects', '-x')].map((files) => ({ files, place: 'wsl' })),
];

const HEAD = TURN_SCAN_HEAD_BYTES;
const message = json({ type: 'user', message: { role: 'user', content: 'hi' } });
const resumeFiles: Files = { [`${HOME_PROJECTS}/-repo-sub/yes.jsonl`]: `${message}\n`, [`${HOME_PROJECTS}/-REPO-sub/no.jsonl`]: '{"type":"summary"}\n', [`${HOME_PROJECTS}/-other/empty.jsonl`]: '', '/s/elsewhere/yes.jsonl': message, '/account/projects/-repo-sub/yes.jsonl': message };
const resumePaths = [...Object.keys(resumeFiles), `${HOME_PROJECTS}/-repo-sub/missing.jsonl`, `${HOME_PROJECTS}/-repo-sub`];
const resume = onDisk((transcriptPath: string, place: string | undefined, cwd = '/repo/sub') => describeClaudeResumeTranscript({ transcriptPath, cwd, place: placeOf(place) }));
const WINDOWS_PROJECTS = 'C:/Users/dev/.claude/projects';
const windowsResumeFiles: Files = { [`${WINDOWS_PROJECTS}/C--repo-sub/yes.jsonl`]: `${message}\n`, [`${WINDOWS_PROJECTS}/c--REPO-sub/no.jsonl`]: '{"type":"summary"}\n', [`${WINDOWS_PROJECTS}/C--other/yes.jsonl`]: message, '//wsl.localhost/Ubuntu/home/dev/.claude/projects/-mnt-c-repo-sub/yes.jsonl': message };
const windowsResumePaths = [...Object.keys(windowsResumeFiles), `${WINDOWS_PROJECTS}/C--repo-sub/missing.jsonl`].flatMap((file) => [file, file.replaceAll('/', '\\')]);
const longResume = onDisk((length: number, tail: string) => {
  put('/s/long.jsonl', `${' '.repeat(length)}${tail}`);
  return describeClaudeResumeTranscript({ transcriptPath: '/s/long.jsonl', cwd: '/repo', place: null });
});

// ---- the host

type Host = { files: Files; path: string; result?: object; failure?: string; withoutConnection?: boolean };
const mirrored = (path: string) => (process.platform === 'win32' ? `C:${path.replaceAll('/', '\\')}` : path);
const host = (): SshCliPlace => ({ kind: 'ssh', hostId: 'host-a', home: '/home/dev', shellName: 'sh', localHome: mirrored('/mirror/home'), roots: [{ local: mirrored('/mirror/api'), host: '/srv/api' }] });
const remote = onDisk(async ({ path, result = { applied: true, changed: true }, failure, withoutConnection, files }: Host) => {
  const requests: unknown[] = [];
  const place = host();
  if (!withoutConnection) {
    place.files = {
      readFile: async (hostPath: string) => { requests.push(hostPath); const content = files[`/host${hostPath}`]; return { exists: content !== undefined, content: content ?? null }; },
      jsonPatch: async (request: object) => { requests.push(withLast(request, 'lockDirectory')); if (failure) throw new Error(failure); return result; },
    } as unknown as SshCliPlace['files'];
  }
  const error = await ensureRemoteClaudeSpawnConfig(path, place).then(() => null, (thrown: Error) => thrown.message);
  return { requests, error };
});
const hostSettings = { '/host/home/dev/.claude/settings.json': '{"u":1}', '/host/srv/api/.claude/settings.json': '{"é":"🚀"}', '/host/srv/api/.claude/settings.local.json': '{"l":1}', '/host/srv/api/.kangentic/worktrees/t/.claude/settings.local.json': '{"t":1}' };
const oldCopies = { '/mirror/home/.claude/settings.json': '{"u":1}', '/mirror/api/.claude/settings.json': 'old', '/mirror/api/.claude/settings.local.json': 'old' };
const hostCases: Host[] = [
  { files: {}, path: '/mirror/api' }, { files: { ...hostSettings, ...oldCopies }, path: '/mirror/api' }, { files: oldCopies, path: '/mirror/api/' }, { files: hostSettings, path: '/mirror/api', result: { applied: false, changed: false, reason: 'locked' } },
  { files: {}, path: '/mirror/api', result: { applied: false, changed: false, reason: 'bad-patch' } }, { files: {}, path: '/mirror/api', failure: 'The host dropped' }, { files: {}, path: '/mirror/api', withoutConnection: true },
];
/** A worktree, whose own settings.json the newer app copies too. Recorded in `newer/`. */
const TREE = '/mirror/api/.kangentic/worktrees/t';
const treeCases: Host[] = [
  { files: hostSettings, path: TREE },
  { files: { ...hostSettings, '/host/srv/api/.kangentic/worktrees/t/.claude/settings.json': '{"w":1}' }, path: TREE },
  // The branch dropped the file, so the copy of it goes too.
  { files: { ...hostSettings, [`${TREE}/.claude/settings.json`]: 'old', [`${TREE}/.claude/settings.local.json`]: 'old' }, path: TREE },
];
const onWindows = (files: Files): Files => Object.fromEntries(Object.entries(files).map(([file, text]) => [file.startsWith('/mirror/') ? `C:${file}` : file, text]));
const inWindows = (input: Host): Host => ({ ...input, files: onWindows(input.files), path: `C:${input.path.replaceAll('/', '\\')}` });
export const treesOnHost = {
  'claude-host-tree': { platform: 'linux', files: (input: Host) => input.files, call: remote, inputs: each(treeCases) },
  'claude-host-tree-windows': { platform: 'win32', files: (input: Host) => input.files, call: remote, inputs: each(treeCases.map(inWindows)) },
};
const answerOnHost = async (id: string, reportedHostPaths: string[], answer: object | null) => {
  const requests: unknown[] = [];
  const place = host();
  place.files = { runCommand: async (request: unknown) => { requests.push(request); if (!answer) throw new Error('dropped'); return answer; } } as unknown as SshCliPlace['files'];
  return { gone: await proveClaudeConversationGoneOnHost({ agentSessionId: id, reportedHostPaths, place }), requests };
};
const ran = (more: object = {}) => ({ code: 0, stdout: 'KG:absent\n', stderr: '', timedOut: false, ...more });
const HOST_PATH = `/srv/claude/projects/-api/${ID}.jsonl`;

export default {
  'claude-trust-linux': { platform: 'linux', files: (input: Trust) => input.files ?? {}, call: trust, inputs: each(trustCases('/home/dev', '/p', '/').map((input) => ({ ...input, files: { '/home/dev/x': '', ...input.files } }))) },
  'claude-trust-windows': { platform: 'win32', files: (input: Trust) => input.files ?? {}, call: trust, inputs: each([...trustCases('C:\\Users\\dev', 'C:\\p', '\\'), ...distroCases].map((input) => ({ ...input, files: { 'C:/Users/dev/x': '', ...input.files } }))) },
  'claude-relocation-linux': { platform: 'linux', files: (input: Move) => input.files, call: relocate, inputs: each(moves('/home/dev', '/p/old-app', '/q/new-app', '/').map((input) => ({ ...input, files: { '/home/dev/x': '', '/account/x': '', ...input.files } }))) },
  'claude-relocation-windows': { platform: 'win32', files: (input: Move) => input.files, call: relocate, inputs: each(moves('C:\\Users\\dev', 'C:\\p\\old-app', 'D:\\q\\new-app', '\\').slice(0, -1).concat(moves('C:\\Users\\dev', 'C:\\p\\old-app', 'C:\\p\\Old-App', '\\').slice(1, 6)).map((input) => ({ ...input, files: { 'C:/Users/dev/x': '', ...input.files } }))) },
  'claude-gone-linux': { platform: 'linux', files: (input: Gone) => input.files, call: gone, inputs: each(goneCases) },
  'claude-gone-windows': { platform: 'win32', files: (input: Gone) => input.files, call: gone, inputs: each(windowsGone) },
  ...Object.fromEntries((['linux', 'darwin'] as const).map((platform) => [`claude-resume-facts-${platform}`, { platform, files: resumeFiles, call: resume, inputs: resumePaths.flatMap((path) => [[path, null], [path, 'wsl']]) as [string, string | undefined][] }])),
  'claude-resume-facts-windows': { platform: 'win32', files: windowsResumeFiles, call: resume, inputs: windowsResumePaths.flatMap((path) => [[path, null, 'C:\\repo\\sub'], [path, 'wsl', 'C:\\repo\\sub']]) as [string, string | undefined, string][] },
  'claude-resume-long': { platform: 'linux', files: { '/s/x': '' }, call: longResume, inputs: [[HEAD - 1, ''], [HEAD, ''], [HEAD + 1, ''], [HEAD - message.length, message], [HEAD - message.length + 1, message]] as [number, string][] },
  'claude-host-patch': { call: remoteClaudeSpawnPatch, inputs: [['/srv/api', '/home/dev'], ['/home/dev', '/home/dev'], ...['/srv/api', '/home/dev', '/home', '', '/home/de', '/home/dev2'].flatMap((root) => ['/home/dev', '/home/dev//'].map((home) => [`${root}/.kangentic/worktrees/fix`, home])), ['/a/.kangentic/worktrees/b/.kangentic/worktrees/c', ''], ['/.kangentic/worktrees/c', '/']] as [string, string][] },
  'claude-host-config': { platform: 'linux', files: (input: Host) => input.files, call: remote, inputs: each(hostCases) },
  'claude-host-config-windows': { platform: 'win32', files: (input: Host) => input.files, call: remote, inputs: each(hostCases.slice(0, 4).map(inWindows)) },
  'claude-host-gone': {
    call: answerOnHost,
    inputs: [
      ...[ran(), ran({ stdout: 'KG:present' }), ran({ stdout: 'x KG:absent' }), ran({ code: 1 }), ran({ code: null }), ran({ timedOut: true }), ran({ error: 'ENOENT' }), ran({ error: '' }), null].map((answer) => [ID, [HOST_PATH], answer]),
      ...[[], [`srv/projects/a/${ID}.jsonl`], ['/srv/projects/a/other.jsonl'], [`/srv/../projects/a/${ID}.jsonl`], [`/srv/./projects/a/${ID}.jsonl`], [`/srv/sessions/a/${ID}.jsonl`], [`/${ID}.jsonl`], [`/projects/a/${ID}.jsonl`], ['/x.jsonl', HOST_PATH]].map((paths) => [ID, paths, ran()]),
      ...['', '../a', 'a/b', 'a b', '$(x)'].map((id) => [id, [`/srv/projects/a/${id}.jsonl`], ran()]),
    ] as [string, string[], object | null][],
  },
};

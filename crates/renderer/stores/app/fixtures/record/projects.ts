/** Scenarios for the projects and the hosts they can be on. */
import type { Data, Part, Scenario, Step } from './stage';
import { main } from './window';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { registerSessionLifecycleHooks } from '../../../../../../src/renderer/stores/session-lifecycle-hooks';
import { useSshStore } from '../../../../../../src/renderer/stores/ssh-store';

export const projectStores: Record<string, Part> = {
  projects: {
    store: useProjectStore,
    rows: { projects: 'id', groups: 'id' },
    ordered: ['pausedTasksByProject', 'boardsByProject'],
    reset: () => registerSessionLifecycleHooks({
      killTransientSessionForProject: async (projectId) => { main.note('end terminals', projectId); },
    }),
  },
  ssh: { store: useSshStore },
};

const project = (id: string, more: Data = {}): Data => ({
  id, name: id, path: `C:\\work\\${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: '2026-04-01T00:00:00.000Z', created_at: '2026-01-01T00:00:00.000Z', ...more,
});
const alpha = project('alpha', { group_id: 'group-1' });
const beta = project('beta', { last_opened: '2026-04-03T00:00:00.000Z', position: 1 });
const gamma = project('gamma', { last_opened: '2026-04-02T00:00:00.000Z', position: 2, group_id: 'group-1' });
const all = [alpha, beta, gamma];
const group = (id: string, more: Data = {}): Data => ({ id, name: id, position: 0, is_collapsed: false, ...more });
const groups = [group('group-1'), group('group-2', { position: 1, is_collapsed: true })];

const listed = (projects: unknown[]): Step => ({ answer: 'projects.list', value: projects });
const current = (value: unknown): Step => ({ answer: 'projects.getCurrent', value });
/** The app with these projects, one of them open. */
export const opened = (projects: unknown[] = all, open: unknown = alpha): Step[] => [
  { do: 'projects.loadProjects' }, listed(projects),
  { do: 'projects.loadCurrent' }, current(open),
  { do: 'projects.loadGroups' }, { answer: 'projectGroups.list', value: groups },
];
const open = (id: string): Step => ({ do: 'projects.openProject', with: [id] });
const openFails = (message?: string): Step => ({ fail: 'projects.open', message });

const projects: Scenario[] = [
  {
    // First, because the original remembers for as long as the window lives that both were read.
    about: 'the list and the open project are read, or not',
    steps: [
      { do: 'projects.loadProjects' },
      listed(all),
      { do: 'projects.loadCurrent' },
      current(null),
      { do: 'projects.loadProjects' },
      { fail: 'projects.list' },
      { do: 'projects.loadCurrent' },
      { fail: 'projects.getCurrent' },
      { do: 'projects.loadProjects' },
      { fail: 'projects.list', message: 'database is locked' },
    ],
  },
  {
    about: 'a project opens',
    before: opened(),
    steps: [
      open('beta'),
      { answer: 'projects.open' },
      open('beta'),
      { answer: 'projects.open' },
      open('new'),
      { answer: 'projects.open' },
      current(project('new')),
      open('newer'),
      { answer: 'projects.open' },
      current(null),
      open('newest'),
      { answer: 'projects.open' },
      { fail: 'projects.getCurrent', message: 'closed' },
      open('beta'),
      openFails('Error: git is not installed'),
    ],
  },
  {
    about: 'a project whose folder is gone',
    before: opened([alpha, beta]),
    steps: [
      open('beta'),
      openFails('Error: PROJECT_PATH_MISSING:C:\\work\\beta'),
      { do: 'projects.setMissingPathProject', with: [null] },
      open('gamma'),
      openFails('Error: PROJECT_PATH_MISSING:C:\\work\\gamma'),
      listed(all),
      open('missing'),
      openFails('Error: PROJECT_PATH_MISSING:C:\\work\\missing'),
      listed(all),
    ],
  },
  {
    about: 'a project main does not know',
    before: opened(),
    steps: [
      open('beta'),
      openFails('Error: PROJECT_NOT_FOUND:beta'),
      listed(all),
      current(alpha),
      open('beta'),
      openFails('Error: PROJECT_NOT_FOUND:beta'),
      listed([alpha]),
      current(alpha),
    ],
  },
  {
    about: 'a folder opens',
    before: opened(),
    steps: [
      { do: 'projects.openProjectByPath', with: ['C:/work/beta'] },
      { answer: 'projects.open' },
      { do: 'projects.openProjectByPath', with: ['C:\\work\\gamma'] },
      openFails('Error: no'),
      { do: 'projects.openProjectByPath', with: ['C:\\work\\Gamma', { name: 'Gamma', defaultAgent: 'codex' }] },
      { answer: 'projects.openByPath', value: project('delta') },
      listed([project('delta'), ...all]),
      current(project('delta')),
      { do: 'projects.openProjectByPath', with: ['/other'] },
      { fail: 'projects.openByPath', message: 'Error: not a folder' },
      { do: 'projects.probePath', with: ['/other'] },
      { answer: 'projects.probePath', value: { exists: true, isDirectory: true, isGitRepo: false, isInsideWorktree: false, hasCommits: false, currentBranch: null, suggestedName: 'other', alreadyRegisteredProjectId: null } },
      { do: 'projects.ensureGit', with: ['/other'] },
      { answer: 'projects.ensureGit', value: { ok: true, created: true, error: null } },
      { do: 'projects.createProject', with: [{ name: 'epsilon', path: '/epsilon' }] },
      { answer: 'projects.create', value: project('epsilon') },
      { do: 'projects.createProject', with: [{ name: 'epsilon', path: '/epsilon' }] },
      { fail: 'projects.create', message: 'Error: exists' },
    ],
  },
  {
    about: 'the open project is deleted, and the last opened of the rest takes its place',
    settings: { lastActiveTaskByProject: { alpha: 'task-1', beta: 'task-2' }, collapsedColumnsByProject: { alpha: ['lane-1'], beta: ['lane-2'] } },
    before: opened(),
    steps: [
      { do: 'projects.deleteProject', with: ['alpha'] },
      { do: 'projects.loadProjects' },
      listed(all),
      { do: 'projects.loadCurrent' },
      current(alpha),
      { answer: 'projects.open' },
      { answer: 'projects.delete', value: { folderLeft: { path: 'C:\\work\\alpha\\.kangentic', reported: true } } },
      { do: 'projects.loadProjects' },
      listed(all),
      { do: 'projects.deleteProject', with: ['gamma'] },
      { answer: 'projects.delete', value: { folderLeft: null } },
    ],
  },
  {
    about: 'a delete fails',
    before: opened([alpha, beta], beta),
    steps: [
      { do: 'projects.deleteProject', with: ['alpha'] },
      { fail: 'projects.delete', message: 'Error: database is locked' },
      listed([alpha, beta]),
      { do: 'projects.deleteProject', with: ['beta'] },
      { fail: 'projects.delete', message: 'Error: database is locked' },
      openFails('Error: no'),
      current(beta),
      listed([alpha, beta]),
    ],
  },
  {
    about: 'the open project is no longer listed',
    before: opened([alpha], alpha),
    steps: [
      { do: 'projects.settleOpenProject' },
      { do: 'projects.loadProjects' },
      listed([]),
      { do: 'projects.settleOpenProject' },
      current(null),
      { do: 'projects.settleOpenProject' },
    ],
  },
  {
    about: 'projects are put in order, renamed and grouped',
    before: opened(),
    steps: [
      { do: 'projects.reorderProjects', with: [['gamma', 'missing', 'alpha']] },
      { answer: 'projects.reorder' },
      { do: 'projects.reorderProjects', with: [['alpha']] },
      { fail: 'projects.reorder', message: 'Error: busy' },
      listed(all),
      { do: 'projects.renameProject', with: ['alpha', 'First'] },
      { answer: 'projects.rename', value: { ...alpha, name: 'First' } },
      { do: 'projects.renameProject', with: ['beta', 'Second'] },
      { fail: 'projects.rename', message: 'Error: busy' },
      listed(all),
      { do: 'projects.renameProject', with: ['missing', 'x'] },
      { do: 'projects.setProjectGroup', with: ['alpha', null] },
      { answer: 'projects.setGroup' },
      { do: 'projects.setProjectGroup', with: ['alpha', 'group-2'] },
      { fail: 'projects.setGroup', message: 'Error: busy' },
      listed(all),
    ],
  },
  {
    about: 'a project moves to another folder',
    before: opened(),
    steps: [
      { do: 'config.openProjectSettings', with: ['C:\\work\\beta', 'beta', 'agent'] },
      { do: 'projects.relocateProject', with: ['beta', '/new/beta', { mode: 'move' }] },
      { answer: 'projects.relocate', value: { project: { ...beta, path: '/new/beta', name: 'Beta' }, warnings: ['source-delete-failed'] } },
      open('beta'),
      openFails('Error: PROJECT_PATH_MISSING:/new/beta'),
      { do: 'projects.relocateProject', with: ['alpha', '/new/alpha'] },
      { answer: 'projects.relocate', value: { project: { ...alpha, path: '/new/alpha' }, warnings: [] } },
      { answer: 'projects.open' },
      { do: 'projects.relocateProject', with: ['beta', '/newer/beta'] },
      { answer: 'projects.relocate', value: { project: { ...beta, path: '/newer/beta' }, warnings: [] } },
      { do: 'projects.relocateProject', with: ['ghost', '/ghost'] },
      { answer: 'projects.relocate', value: { project: project('ghost'), warnings: [] } },
      { do: 'projects.relocateProject', with: ['beta', '/x'] },
      { fail: 'projects.relocate', message: 'Error: not empty' },
    ],
  },
  {
    about: 'a project gets its defaults',
    before: opened(),
    steps: [
      { do: 'projects.setDefaultModel', with: ['alpha', 'opus'] },
      { answer: 'projects.setDefaultModel', value: { ...alpha, default_model: 'opus' } },
      { do: 'projects.setDefaultEffort', with: ['beta', null] },
      { answer: 'projects.setDefaultEffort', value: beta },
      { do: 'projects.setDefaultAgent', with: ['missing', 'codex'] },
      { answer: 'projects.setDefaultAgent', value: project('missing') },
      { do: 'projects.setDefaultAgent', with: ['missing', 'codex'] },
      { answer: 'projects.setDefaultAgent' },
      { do: 'projects.setDefaultAgent', with: ['alpha', 'codex'] },
      { fail: 'projects.setDefaultAgent', message: 'Error: busy' },
    ],
  },
  {
    about: 'the paused tasks of every project',
    before: opened(),
    steps: [
      { do: 'projects.loadPausedTasks' },
      { answer: 'projects.pausedTasks', value: { beta: [{ taskId: 't1', displayId: 1, title: 'One', columnName: 'Planning', suspendedBy: 'user' }], alpha: [] } },
      { do: 'projects.applyPausedTasks', with: [{ alpha: [], beta: [{ taskId: 't1', displayId: 1, title: 'One', columnName: 'Planning', suspendedBy: 'user' }] }] },
      { do: 'projects.applyPausedTasks', with: [{ alpha: [], beta: [{ taskId: 't1', displayId: 1, title: 'One', columnName: 'Planning', suspendedBy: null }] }] },
      { do: 'projects.applyPausedTasks', with: [{ alpha: [], gamma: [] }] },
      { do: 'projects.loadPausedTasks' },
      { fail: 'projects.pausedTasks' },
      { do: 'projects.applyPausedTasks', with: [{ alpha: [] }] },
    ],
  },
  {
    about: 'groups come, change and go',
    before: opened(),
    steps: [
      { do: 'projects.createGroup', with: [{ name: 'group-3' }] },
      { answer: 'projectGroups.create', value: group('group-3', { position: 2 }) },
      { do: 'projects.createGroup', with: [{ name: '' }] },
      { fail: 'projectGroups.create', message: 'Error: no name' },
      { do: 'projects.updateGroup', with: ['group-3', 'Third'] },
      { answer: 'projectGroups.update', value: group('group-3', { name: 'Third', position: 2 }) },
      { do: 'projects.updateGroup', with: ['group-3', 'x'] },
      { fail: 'projectGroups.update', message: 'Error: busy' },
      { do: 'projects.reorderGroups', with: [['group-3', 'missing', 'group-1', 'group-2']] },
      { answer: 'projectGroups.reorder' },
      { do: 'projects.reorderGroups', with: [['group-2']] },
      { fail: 'projectGroups.reorder', message: 'Error: busy' },
      { answer: 'projectGroups.list', value: groups },
      { do: 'projects.toggleGroupCollapsed', with: ['missing'] },
      { do: 'projects.toggleGroupCollapsed', with: ['group-1'] },
      { answer: 'projectGroups.setCollapsed' },
      { do: 'projects.toggleGroupCollapsed', with: ['group-2'] },
      { fail: 'projectGroups.setCollapsed', message: 'Error: busy' },
      { fail: 'projectGroups.list' },
      { do: 'projects.deleteGroup', with: ['group-1'] },
      { answer: 'projectGroups.delete' },
      { do: 'projects.deleteGroup', with: ['group-2'] },
      { fail: 'projectGroups.delete', message: 'Error: busy' },
    ],
  },
];

const host = (id: string, more: Data = {}) => ({
  host: { id, name: id, destination: `dev@${id}`, key_path: null, key_created: false, created_at: '2026-01-01T00:00:00.000Z', removed_at: null, reveal_pending: false },
  state: 'connected', detail: null, since: null, projectCount: 1, ...more,
});
const hosts = (...list: unknown[]): Step => ({ answer: 'ssh.listHosts', value: list });
const key = { hostname: 'one', port: 22, keyType: 'ed25519', fingerprint: 'SHA256:abc' };
const newHost = { name: 'one', destination: 'dev@one', signIn: { method: 'config' }, expectedFingerprint: 'SHA256:abc' };
const ssh: Scenario[] = [
  {
    about: 'the hosts are read, and the newest call counts',
    steps: [
      { do: 'ssh.loadHosts' },
      { fail: 'ssh.listHosts', message: 'Error: no database' },
      { do: 'ssh.loadHosts' },
      { do: 'ssh.loadHosts' },
      { answer: 'ssh.listHosts', value: [host('one')], nth: 1 },
      { answer: 'ssh.listHosts', value: [] },
      { do: 'ssh.loadHosts' },
      { do: 'ssh.loadHosts' },
      { fail: 'ssh.listHosts', message: 'Error: old' },
      hosts(host('one'), host('two')),
    ],
  },
  {
    about: 'the ssh program, and the dialog that adds a project',
    steps: [
      { do: 'ssh.loadClient' },
      { answer: 'ssh.detectClient', value: { found: true, version: 'OpenSSH_9.5p1', error: null } },
      { do: 'ssh.loadClient', with: [{ refresh: true }] },
      { fail: 'ssh.detectClient', message: 'Error: spawn ENOENT' },
      { do: 'ssh.openAddProjectChooser' },
      { do: 'ssh.openAddRemoteProject', with: ['one'] },
      { do: 'ssh.closeAddProjectDialog' },
    ],
  },
  {
    about: 'a host is added, and its projects come with it',
    before: opened([alpha], alpha),
    steps: [
      { do: 'ssh.addHost', with: [newHost] },
      { answer: 'ssh.addHost', value: host('one') },
      hosts(host('one')),
      listed([alpha, beta]),
      { do: 'ssh.addHost', with: [newHost] },
      { fail: 'ssh.addHost', message: 'Error: refused' },
    ],
  },
  {
    about: 'a host goes away, and the open project with it',
    before: opened(),
    steps: [
      { do: 'ssh.removeHost', with: ['one'] },
      { answer: 'ssh.removeHost' },
      listed([beta, gamma]),
      { fail: 'ssh.listHosts', message: 'Error: gone' },
      { answer: 'projects.open' },
      { do: 'ssh.clearHostData', with: ['two'] },
      { answer: 'ssh.clearHostData', value: { foldersLeft: [{ path: '/left', reported: false }] } },
      hosts(),
      listed([]),
      current(null),
      { do: 'ssh.removeHost', with: ['one'] },
      { fail: 'ssh.removeHost', message: 'Error: no' },
      { do: 'ssh.clearHostData', with: ['one'] },
      { fail: 'ssh.clearHostData', message: 'Error: no' },
    ],
  },
  {
    about: 'a host changes and connects again',
    steps: [
      { do: 'ssh.updateHost', with: ['one', { name: 'One', destination: 'dev@one' }] },
      { answer: 'ssh.updateHost', value: host('one') },
      hosts(host('one')),
      { do: 'ssh.updateHost', with: ['one', { name: 'One', destination: 'dev@one', signIn: { method: 'key-file', keyFilePath: '/key' } }] },
      { fail: 'ssh.updateHost', message: 'Error: no' },
      { do: 'ssh.reconnectHost', with: ['one'] },
      { answer: 'ssh.reconnectHost', value: host('one') },
      hosts(),
      { do: 'ssh.reconnectHost', with: ['one'] },
      { fail: 'ssh.reconnectHost', message: 'Error: no' },
      { do: 'ssh.trustNewKey', with: ['one', 'SHA256:abc'] },
      { answer: 'ssh.trustNewKey', value: host('one') },
      hosts(host('one')),
      { do: 'ssh.trustNewKey', with: ['one', 'SHA256:abc'] },
      { fail: 'ssh.trustNewKey', message: 'Error: no' },
    ],
  },
  {
    about: 'questions go straight to the main process',
    steps: [
      { do: 'ssh.probeHostKey', with: ['dev@one'] },
      { answer: 'ssh.probeHostKey', value: key },
      { do: 'ssh.listConfigHosts' },
      { answer: 'ssh.listConfigHosts', value: [{ alias: 'one', hostName: null, user: 'dev' }] },
      { do: 'ssh.checkKeyFile', with: ['/key'] },
      { fail: 'ssh.checkKeyFile', message: 'Error: it has a passphrase' },
      { do: 'ssh.probeChangedKey', with: ['one'] },
      { answer: 'ssh.probeChangedKey', value: { ...key, previousFingerprint: null } },
      { do: 'ssh.hostProgram', with: ['one'] },
      { answer: 'ssh.hostProgram', value: { version: '1', appVersion: null, startedAt: '2026-01-01T00:00:00.000Z', liveSessions: 2, installedVersions: ['1'] } },
      { do: 'ssh.probeRemoteFolder', with: ['one', '~/work'] },
      { answer: 'ssh.probeRemoteFolder', value: { exists: true, path: '/home/dev/work', isGitRepo: true } },
      { do: 'ssh.listDirectories', with: ['one', '~/'] },
      { answer: 'ssh.listDirectories', value: { path: '/home/dev', insideHome: true, exists: true, entries: [], truncated: false } },
    ],
  },
];

export const projectScenarios = { projects, ssh };

// The repositories of the global database.
import { AgentAccountRepository } from '../../../../../../src/main/db/repositories/agent-account-repository';
import { DevPortRepository, devPortRepository } from '../../../../../../src/main/db/repositories/dev-port-repository';
import { ProjectGroupRepository } from '../../../../../../src/main/db/repositories/project-group-repository';
import { ProjectRepository } from '../../../../../../src/main/db/repositories/project-repository';
import { SshHostRepository } from '../../../../../../src/main/db/repositories/ssh-host-repository';
import { knownProjectRoots } from '../../../../../../src/main/shared/project-roots';
import { globalCalls, id, noteReports, row } from './harness';

const project = (projectId: string, position: number, values: object = {}) =>
  row('projects', { id: projectId, name: projectId, path: `/repo/${projectId}`, last_opened: `2026-12-0${position + 1}`, created_at: 't', position, ...values });
const host = (hostId: string, values: object = {}) => row('ssh_hosts', { id: hostId, name: hostId, destination: `dev@${hostId}`, created_at: hostId, ...values });
const port = (number: number, projectId: string, taskId: string) => row('dev_ports', { port: number, project_id: projectId, task_id: taskId, allocated_at: 't' });
const group = (groupId: string, position: number) => row('project_groups', { id: groupId, name: groupId, position });

const account = (accountId: string, position: number, values: object = {}) =>
  row('agent_accounts', { id: accountId, agent: 'claude', kind: 'folder', position, created_at: 't', ...values });
const usageWindow = (windowId: string, values: object = {}) => ({ id: windowId, label: 'Session é🚀', iconKind: 'session', usedPercentage: 12.5, resetsAt: 1_766_480_000, ...values });

/** What the dev port listeners were told, for the length of one list of calls. */
let stopListening = () => {};
function listen(asked: unknown[]) {
  stopListening();
  stopListening = devPortRepository.onChange(() => asked.push('ports changed'));
}

const roots = (asked: unknown[]) => {
  const seen = new Set(knownProjectRoots());
  return () => {
    for (const root of knownProjectRoots()) if (!seen.has(root)) asked.push(['root', root]);
    for (const root of knownProjectRoots()) seen.add(root);
  };
};

/** The project repository, noting the folders each call adds to the ledger of roots. */
function projects(asked: unknown[]) {
  listen(asked);
  noteReports(asked);
  const repository = new ProjectRepository() as unknown as Record<string, (...values: unknown[]) => unknown>;
  const note = roots(asked);
  return new Proxy({}, {
    get: (_, method: string) => (...values: unknown[]) => {
      try { return repository[method](...values); } finally { note(); }
    },
  });
}

const threeProjects = ['sql', project('p-1', 0, { group_id: 'g-1' }), project('p-2', 1, { remote_host_id: 'h-1', remote_path: '/home/dev/two' }), project('p-3', 2, { remote_host_id: 'h-2', remote_path: '/home/dev/three' }),
  host('h-1'), host('h-2', { removed_at: '2026-12-10' })] as [string, ...unknown[]];

export default {
  'agent-accounts': globalCalls(() => new AgentAccountRepository(), [
    [
      ['sql', 'DELETE FROM agent_accounts'],
      ['list'], ['getById', 'gone'], ['pickedFor', 'claude'], ['usageSourceOf', 'gone'], ['insert', { agent: 'claude', kind: 'default' }], ['at', '2026-12-24T00:00:00.000Z'],
      ['insert', { agent: 'claude', kind: 'folder', folderPath: 'C:\\accounts\\1', email: 'dev@example.com', orgId: 'org', plan: 'max', status: 'signed-out' }],
      ['insert', { agent: 'codex', kind: 'key-file', keyFilePath: '/keys/é', keyNames: ['A', 'B'], folderPath: null, email: null, orgId: null, plan: null }], ['insert', { agent: 'claude', kind: 'folder' }],
      ['list'], ['listForAgent', 'claude'], ['listForAgent', 'gone'], ['updateIdentity', id(2), { email: null, orgId: null, plan: 'pro', status: 'ok' }], ['updateIdentity', 'gone', { email: null, orgId: null, plan: null, status: 'ok' }],
      ['setFolderPath', id(1), '/x'], ['setFolderPath', id(2), '/x'], ['updateStatus', id(2), 'signed-out'], ['setHistoryPrivate', id(2), true], ['getById', id(2)], ['setHistoryPrivate', id(2), false],
      ['updateStatus', id(2), 'ok'], ['setRefusal', id(2), 'r-1', null], ['getById', id(2)], ['setRefusal', id(2), 'r-2', 'No plan'], ['setRefusal', id(2), 'r-3', null], ['updateStatus', id(2), 'signed-out'], ['getById', id(2)], ['clearRefusal', id(2)],
      ['clearPick', 'claude'], ['clearAllPicks'], ['setPick', 'claude', id(1)], ['pickedFor', 'claude'], ['setPick', 'claude', id(2)], ['pickedFor', 'claude'], ['pickedFor', 'codex'], ['setPick', 'claude', id(3)], ['pickedFor', 'claude'], ['setPick', 'codex', id(3)], ['clearPick', 'codex'], ['setPick', 'claude', id(1)], ['clearAllPicks'],
      ['reorder', 'claude', [id(4), 'gone', id(3), id(4), id(2)]], ['reorder', 'claude', []], ['reorder', 'gone', [id(1)]], ['delete', id(4)], ['delete', 'gone'], ['delete', id(3)], ['removedNames'],
    ],
    [
      ['sql', 'DELETE FROM agent_accounts', account('a-1', 1)], ['updateUsage', 'a-1', [usageWindow('five')]], ['usageSourceOf', 'a-1'], ['updateUsage', 'a-1', [], ['seven'], 'live'], ['usageSourceOf', 'a-1'], ['clearUsage', 'a-1'],
      ['updateUsage', 'a-1', [usageWindow('five', { agent: 'claude', accountId: 'a-1', windowDurationSeconds: 18000, generation: 2 })], undefined, 'live'], ['usageSourceOf', 'a-1'], ['updateUsage', 'a-1', [], [], 'idle'], ['usageSourceOf', 'a-1'], ['updateUsage', 'a-1', [], ['x'], 'live'], ['getById', 'a-1'], ['updateUsage', 'gone', []],
    ],
    // The agent's own sign-in is hidden, never deleted, and keeps its name.
    [
      ['sql', 'DELETE FROM agent_accounts', account('own', 1, { kind: 'default', email: 'dev@example.com', picked_at: 'x' }), account('folder', 2, { email: 'two@example.com', folder_path: '/a' }), account('key', 3, { kind: 'key-file', key_file_path: '/keys/work.env' }), account('bare', 4)],
      ['hide', 'folder'], ['hide', 'gone'], ['reveal', 'own'], ['reveal', 'gone'], ['hide', 'own'], ['hide', 'own'], ['getById', 'own'], ['removedNames'], ['reveal', 'own'], ['removedNames'], ['delete', 'folder'], ['delete', 'key'], ['delete', 'bare'], ['removedNames'],
    ],
    // A removal whose second write fails leaves the account and keeps no name of it.
    [
      ['sql', 'DELETE FROM agent_accounts', account('folder', 2, { email: 'two@example.com', folder_path: '/a' }), "CREATE TRIGGER no_delete BEFORE DELETE ON agent_accounts BEGIN SELECT RAISE(ABORT, 'no'); END"], ['delete', 'folder'], ['removedNames'], ['list'],
      ['sql', 'DROP TRIGGER no_delete', "CREATE TRIGGER no_name BEFORE INSERT ON removed_agent_accounts BEGIN SELECT RAISE(ABORT, 'no'); END"], ['delete', 'folder'], ['removedNames'], ['list'], ['sql', 'DROP TRIGGER no_name'], ['delete', 'folder'], ['removedNames'], ['list'],
    ],
    // What an earlier or a later version stored.
    [
      ['sql', 'DELETE FROM agent_accounts', account('a-1', 1, { key_names: 'broken', last_usage_json: '{}', absent_windows_json: '["a",5,null]', refused_at: '', usage_source: 'later', history_private: 2 }), account('a-2', 2, { key_names: '', last_usage_json: '', absent_windows_json: '{}', status: 'later', refused_at: 'x' })],
      ['list'], ['usageSourceOf', 'a-1'],
      ['sql', 'DELETE FROM agent_accounts', account('a-3', 1, { key_names: JSON.stringify(['cut \ud83d', 'KEY']) })], ['getById', 'a-3'],
    ],
  ]),

  'project-groups': globalCalls(() => new ProjectGroupRepository(), [
    [
      ['list'], ['create', { name: 'Work é' }], ['create', { name: '' }], ['create', { name: 'Third' }], ['list'],
      ['update', id(2), 'Second'], ['update', 'gone', 'x'], ['setCollapsed', id(1), true], ['setCollapsed', id(1), false], ['setCollapsed', id(3), true], ['setCollapsed', 'gone', true],
      ['reorder', [id(3), 'gone', id(1)]], ['list'], ['reorder', []],
    ],
    [
      ['sql', group('g-1', 3), group('g-2', 7), group('g-3', 9), project('p-1', 0, { group_id: 'g-1' }), project('p-2', 1, { group_id: 'g-2' }), 'UPDATE project_groups SET is_collapsed = 2'],
      ['list'], ['delete', 'g-1'], ['delete', 'gone'], ['create', { name: 'Next' }],
    ],
  ]),

  projects: globalCalls((_, asked) => projects(asked), [
    [
      ['list'], ['getLastOpened'], ['rememberRegisteredRoots'],
      ['create', { name: 'One', path: 'C:\\Users\\dev\\one' }],
      ['at', '2026-12-24T00:00:00.000Z'],
      ['create', { name: 'Two', path: '/home/dev/two', github_url: 'https://github.com/dev/two', default_agent: 'codex', default_model: 'gpt', default_effort: 'high', remote: { hostId: 'h-1', path: '/srv/two' } }],
      ['create', { name: '', path: '/home/dev/three', github_url: '', default_agent: '', default_model: '', default_effort: null, remote: null }],
      ['list'], ['getLastOpened'], ['getById', id(1)], ['getById', 'gone'],
      ['at', '2026-12-25T00:00:00.000Z'], ['updateLastOpened', id(1)], ['updateLastOpened', 'gone'], ['getLastOpened'],
    ],
    [
      threeProjects, ['list'], ['listIncludingHidden'], ['listHidden'], ['listOnHost', 'h-1'], ['listOnHost', 'h-2'], ['listOnHost', 'gone'],
      ['getById', 'p-2'], ['getById', 'p-3'], ['isHidden', 'p-1'], ['isHidden', 'p-3'], ['isHidden', 'gone'], ['getLastOpened'],
      ['rename', 'p-3', 'Three'], ['rename', 'p-1', 'Pr\u00fcfung "\u65e5\u672c" \u{1F680}'], ['rename', 'gone', 'x'], ['updatePath', 'p-1', '/moved/one'], ['updatePath', 'gone', '/moved/gone'],
      ['setRemote', 'p-1', { hostId: 'h-1', path: '/srv' }], ['setRemote', 'p-1', { hostId: 'h-1', path: '' }], ['setRemote', 'p-1', null], ['setRemote', 'gone', null],
      ['setDefaultAgent', 'p-1', 'gemini'], ['setDefaultModel', 'p-1', 'opus'], ['setDefaultModel', 'p-1', null], ['setDefaultEffort', 'p-1', 'low'], ['setDefaultEffort', 'p-1', null],
      ['setGroup', 'p-1', null], ['setGroup', 'p-1', 'g-2'], ['reorder', ['p-3', 'gone', 'p-1']], ['rememberRegisteredRoots'],
    ],
    [threeProjects, ['sql', port(5173, 'p-1', 'task-1'), port(5174, 'p-2', 'task-2')], ['delete', 'p-1'], ['delete', 'gone'], ['listIncludingHidden']],
    // Every column of a stored project can be empty text.
    [['sql', project('p-1', 0, { remote_host_id: '', remote_path: '/x' }), project('p-2', 1, { remote_host_id: 'h', remote_path: null })], ['list']],
    [['sql', 'DROP TABLE projects'], ['rememberRegisteredRoots'], ['list']],
  ]),

  'ssh-hosts': globalCalls((_, asked) => { listen(asked); return new SshHostRepository(); }, [
    [
      ['list'], ['create', { name: 'Box', destination: 'dev@box' }], ['at', '2026-12-20T00:00:00.000Z'],
      ['create', { name: 'Key', destination: 'ssh://key:2222', key_path: 'C:\\keys\\id', key_created: true }], ['create', { name: 'Null', destination: 'n', key_path: null, key_created: false }],
      ['list'], ['listRemoved'], ['getById', id(1)], ['getById', 'gone'],
      ['setKey', id(1), '/keys/id', true], ['setKey', id(1), null, false], ['setKey', 'gone', null, false],
      ['rename', id(1), 'Box 2'], ['rename', 'gone', 'x'], ['setDestination', id(1), 'dev@other'], ['setDestination', 'gone', 'x'],
      ['markRemoved', id(2)], ['markRemoved', 'gone'], ['list'], ['listRemoved'], ['getById', id(2)],
      ['restore', id(2), 'Key again'], ['restore', 'gone', 'x'], ['clearRevealPending', id(2)], ['clearRevealPending', 'gone'],
      ['restore', id(2), 'Key'], ['markRemoved', id(2)],
    ],
    // Only 1 is true, and a delete that fails keeps the ports and the projects.
    [
      threeProjects, ['sql', host('odd', { key_created: 2, reveal_pending: 2 }), port(5173, 'p-1', 'task-1'), port(5174, 'p-2', 'task-2'), "CREATE TRIGGER no_delete BEFORE DELETE ON ssh_hosts BEGIN SELECT RAISE(ABORT, 'no'); END"],
      ['list'], ['delete', 'h-1'],
    ],
    [threeProjects, ['sql', port(5173, 'p-1', 'task-1'), port(5174, 'p-2', 'task-2')], ['delete', 'h-1'], ['delete', 'gone'], ['listRemoved']],
  ]),

  'dev-ports': globalCalls((db, asked) => {
    listen(asked);
    noteReports(asked);
    const listeners: Record<string, () => void> = {};
    const more = {
      addFailingListener: (name: string) => { listeners[name] = devPortRepository.onChange(() => { asked.push(name); throw new Error(`${name} failed`); }); },
      removeListener: (name: string) => { listeners[name](); delete listeners[name]; },
    };
    return new Proxy(devPortRepository, {
      get: (repository, method: string) => (method in more ? more[method as keyof typeof more] : (repository[method as keyof DevPortRepository] as (...values: unknown[]) => unknown).bind(repository)),
    });
  }, [
    [
      ['listAll'], ['getByPort', 5173], ['getByTaskId', 'task-1'],
      ['claim', 5174, 'p-1', 'task-1'], ['claim', 5173, 'p-1', 'task-1'], ['claim', 5173, 'p-2', 'task-2'], ['claim', 80, 'p-2', 'task-2'],
      ['listAll'], ['listForTask', 'task-1'], ['listForTask', 'gone'], ['getByTaskId', 'task-1'], ['getByPort', 80],
      ['addFailingListener', 'first'], ['addFailingListener', 'second'], ['claim', 81, 'p-2', 'task-2'], ['removeListener', 'first'],
      ['releaseByTaskId', 'task-1'], ['removeListener', 'second'], ['releaseByTaskId', 'task-1'], ['listAll'],
    ],
    // A ledger that cannot be read or written answers as if it were empty.
    [
      ['sql', 'DROP TABLE dev_ports'], ['listAll'], ['listForTask', 'task-1'], ['getByTaskId', 'task-1'], ['getByPort', 1], ['claim', 1, 'p', 't'], ['releaseByTaskId', 't'],
    ],
  ]),
};

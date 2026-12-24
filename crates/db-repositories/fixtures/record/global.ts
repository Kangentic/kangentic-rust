// The repositories of the global database.
import { dbReporter } from '../../../../src/main/db/db-report';
import { DevPortRepository, devPortRepository } from '../../../../src/main/db/repositories/dev-port-repository';
import { ProjectGroupRepository } from '../../../../src/main/db/repositories/project-group-repository';
import { ProjectRepository } from '../../../../src/main/db/repositories/project-repository';
import { SshHostRepository } from '../../../../src/main/db/repositories/ssh-host-repository';
import { knownProjectRoots } from '../../../../src/main/shared/project-roots';
import { globalCalls, id, row } from './harness';

const project = (projectId: string, position: number, values: object = {}) =>
  row('projects', { id: projectId, name: projectId, path: `/repo/${projectId}`, last_opened: `2026-12-0${position + 1}`, created_at: 't', position, ...values });
const host = (hostId: string, values: object = {}) => row('ssh_hosts', { id: hostId, name: hostId, destination: `dev@${hostId}`, created_at: hostId, ...values });
const port = (number: number, projectId: string, taskId: string) => row('dev_ports', { port: number, project_id: projectId, task_id: taskId, allocated_at: 't' });
const group = (groupId: string, position: number) => row('project_groups', { id: groupId, name: groupId, position });

/** What the dev port listeners were told, for the length of one list of calls. */
let stopListening = () => {};
function listen(asked: unknown[]) {
  stopListening();
  stopListening = devPortRepository.onChange(() => asked.push('ports changed'));
}

/** A failure the original reports. Its own reporter would send it. */
function noteReports(asked: unknown[]) {
  Object.assign(dbReporter, {
    report: (error: Error, options: { tags: { stage: string } }) => asked.push(['reported', options.tags.stage, error.message]),
  });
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
      ['rename', 'p-3', 'Three'], ['rename', 'gone', 'x'], ['updatePath', 'p-1', '/moved/one'], ['updatePath', 'gone', '/moved/gone'],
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

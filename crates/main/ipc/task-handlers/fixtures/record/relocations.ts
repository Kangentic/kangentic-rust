// A project's folder gets another place.
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { endDesignAgentsOfProject } from '../../../../../../src/main/artifacts/design-agent';
import { moveDirectory, removeDirectoryTree } from '../../../../../../src/main/fs/directory-move';
import { isGitRepo } from '../../../../../../src/main/git/git-checks';
import { runGitWithTimeout } from '../../../../../../src/main/git/git-spawn';
import originalFs from '../../../../../../src/main/git/original-fs';
import { stopRemovedWorktreeDeletion } from '../../../../../../src/main/git/removed-worktrees';
import { WorktreeManager } from '../../../../../../src/main/git/worktree-manager';
import { relocateProject } from '../../../../../../src/main/ipc/handlers/project-relocate';
import { applySuspendDbWrites, reconcileTaskSessionRef } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import { registerResumeController, releaseResumeController } from '../../../../../../src/main/ipc/handlers/session-resume-controllers';
import { settleProjectDeletion } from '../../../../../../src/main/ipc/helpers/project-folder-removal';
import { discardProjectSpares } from '../../../../../../src/main/ipc/helpers/spare-worktrees';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import type { Project } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { row, session as record, task } from '../../../../db/repositories/fixtures/record/harness';
import { live, rowsOf, Signals, taskSessions } from './sessions';

const projectOf = (project: object): Project => ({
  name: 'Project', github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: 't', created_at: 't', ...project,
}) as unknown as Project;

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const projects = (world.projects ?? []).map(projectOf);
  const signals = new Signals();
  const context = contextOf(fake, {
    kill: (id: string) => { fake.ask('kill', id); },
    awaitExit: (id: string) => fake.later('exit', id),
    suspend: (id: string, options?: { suspendedBy?: string }) => fake.later('suspend', id, options?.suspendedBy ?? null),
  }, {
    projectRepo: {
      getById: (id: string) => projects.find((project) => project.id === id),
      list: () => projects,
      updatePath: (id: string, path: string) => { fake.ask('update-path', id, path); return { ...projects.find((project) => project.id === id), path }; },
    },
    boardConfigManager: { detach: () => { fake.ask('detach-board-config'); } },
    diffWatcher: { releaseUnder: (path: string) => { fake.ask('release-diffs', path); } },
    spareWorktrees: { stop: (path: string) => fake.later('stop-spares', path) },
    recoveredProjects: { delete: (id: string) => { fake.ask('forget-recovery', id); } },
  });
  const at = (path: string) => fake.quiet('at', path) ?? null;
  const [registryBefore, clearQueue] = [{ list: agentRegistry.list, get: agentRegistry.get }, WorktreeManager.clearQueue];
  const agents = () => (fake.quiet('agent-names') ?? []) as string[];
  Object.assign(agentRegistry, {
    list: agents,
    get: (name: string) => (name === 'plain' ? {} : { onProjectRelocated: (from: string, to: string) => fake.later('tell-agent', name, from, to) }),
  });
  Object.assign(WorktreeManager, { clearQueue: (path: string) => { fake.ask('clear-queue', path); } });
  const restore = replace({
    ...taskSessions(fake, signals),
    // The name that the bundle gives to what the file exports.
    original_fs_default: { existsSync: (path: string) => at(path) !== null, statSync: (path: string) => ({ isDirectory: () => at(path) === 'folder' }) },
    settleProjectDeletion: (path: string) => fake.later('settle-deletion', path),
    endDesignAgentsOfProject: (_context: unknown, id: string) => fake.later('end-design-agents', id),
    stopRemovedWorktreeDeletion: (path: string) => fake.later('stop-deletion', path),
    moveDirectory: async (from: string, to: string, { onCopyProgress }: { onCopyProgress: (progress: object) => void }) => {
      const copied = (await fake.later('move-folder', from, to)) as number | null;
      if (copied) onCopyProgress({ copiedEntries: 1, totalEntries: copied });
      return { strategy: copied ? 'copy' : 'rename' };
    },
    removeDirectoryTree: (path: string) => fake.later('remove-folder', path),
    isGitRepo: () => fake.quiet('is-git') ?? false,
    runGitWithTimeout: (path: string, args: string[], options: object) => fake.later('git', path, args, options),
    discardProjectSpares: (_context: unknown, path: string) => fake.later('discard-spares', path),
    trackEvent: (name: string, more: object) => { fake.ask('track-event', name, more); },
  }, () => ({
    withTaskLock, reconcileTaskSessionRef, applySuspendDbWrites, settleProjectDeletion, endDesignAgentsOfProject, stopRemovedWorktreeDeletion, moveDirectory, removeDirectoryTree, isGitRepo,
    runGitWithTimeout, discardProjectSpares, trackEvent, original_fs_default: originalFs,
  }));
  return {
    end: () => {
      for (const [name, controller] of signals.byName) releaseResumeController(name, controller);
      Object.assign(agentRegistry, registryBefore);
      Object.assign(WorktreeManager, { clearQueue });
      restore();
    },
    resume: (taskId: string) => { registerResumeController(taskId, signals.start(taskId)); },
    relocate: async (id: string, path: string, options?: object) => {
      const answer = await relocateProject(context, id, path, options);
      return [answer, context.currentProjectPath];
    },
    rows: rowsOf,
  };
}

const attachment = (id: string, path: string) => row('task_attachments', { id, task_id: 't', filename: 'a.png', file_path: path, media_type: 'image/png', size_bytes: 1, created_at: 't' });
const placed = (root: string, separator = '/') => {
  const inRoot = (...parts: string[]) => [root, '.kangentic', ...parts].join(separator);
  return [
    task('t', { display_id: 1, worktree_path: inRoot('worktrees', '1') }), task('u', { display_id: 2, worktree_path: `${root}-other${separator}2` }), task('v', { display_id: 3, worktree_path: inRoot('worktrees', '3'), archived_at: 't' }),
    task('x', { display_id: 4 }), task('y', { display_id: 5, worktree_path: '' }),
    record('s', 't', { cwd: inRoot('worktrees', '1') }), record('at-root', 't', { cwd: root }), record('elsewhere', 't', { cwd: '/other' }), record('no-folder', 't', { cwd: '' }),
    attachment('f', inRoot('tasks', 'a.png')), attachment('g', '/other/a.png'),
    row('backlog_tasks', { id: 'b', title: 'b', position: 0, created_at: 't', updated_at: 't' }),
    row('backlog_attachments', { id: 'h', backlog_task_id: 'b', filename: 'a.png', file_path: inRoot('backlog', 'a.png'), media_type: 'image/png', size_bytes: 1, created_at: 't' }),
  ];
};
const LEFT: Call[] = [
  ['rows', 'p', 'SELECT id, worktree_path AS path FROM tasks ORDER BY id'], ['rows', 'p', 'SELECT id, cwd AS path FROM sessions ORDER BY id'],
  ['rows', 'p', 'SELECT id, file_path AS path FROM task_attachments UNION ALL SELECT id, file_path FROM backlog_attachments ORDER BY id'],
];
const projects = [{ id: 'p', path: '/p' }, { id: 'q', name: 'Other', path: '/taken/' }];
const sessions = [
  live('s'), live('terminal', { taskId: '', transient: true }), live('u-agent', { taskId: 'u', status: 'queued' }), live('designer', { taskId: 't', transient: true, designAgentFor: 't' }), live('over', { taskId: 'v', status: 'exited' }),
  live('of-other', { projectId: 'q' }), live('bare', { taskId: '' }),
];
const there = { $by: { '/p': 'folder', '/new': 'folder', '/new/.kangentic/worktrees/1': 'folder', '/taken': 'folder', '/file': 'file' } };
const world = (answers: object, more: object = {}): World => ({ open: { id: 'p', path: '/p' }, projects, sql: { p: placed('/p') }, ...more, answers: { at: there, ...answers } });
const toMove = { $by: { '/p': 'folder', '/': 'folder', '/file': 'file', '/taken': 'folder' } };
const MOVE = { mode: 'move' };
const fails = (why: string) => ({ $throws: why });
const RELOCATED: Array<[World, Call[]]> = [
  [world({ sessions, 'is-git': true, 'agent-names': ['claude', 'plain', 'codex'] }), [['resume', 't'], ['resume', 'v'], ['relocate', 'p', '/new'], ...LEFT]],
  [world({}, { open: { id: 'q', path: '/taken' } }), [['relocate', 'p', '/new/', { mode: 'repoint' }]]],
  [world({}), [['relocate', 'gone', '/new'], ['relocate', 'p', '/x/../p/'], ['relocate', 'p', '/nowhere'], ['relocate', 'p', '/file'], ['relocate', 'p', '/taken']]],
  [world({ at: toMove }), [
    ['relocate', 'p', '/taken', MOVE], ['relocate', 'p', '/p/in/it', MOVE], ['relocate', 'p', '/no/parent', MOVE], ['relocate', 'p', '/file/in', MOVE], ['relocate', 'p', '/p2', MOVE], ...LEFT,
  ]],
  [world({ at: { $by: { '/': 'folder', '/p': 'file' } } }), [['relocate', 'p', '/p2', MOVE], ['relocate', 'q', '/p2', MOVE]]],
  [world({ at: toMove, 'move-folder': 7, 'agent-names': ['claude'] }), [['relocate', 'p', '/p2', MOVE]]],
  [world({ at: toMove, 'move-folder': 7, 'remove-folder': { $throws: 'A file is held' } }, { windowGone: true }), [['relocate', 'p', '/p2', MOVE]]],
  [world({ at: toMove, 'move-folder': { $throws: 'EPERM' } }), [['relocate', 'p', '/p2', MOVE], LEFT[0]]],
  [world({ sessions, 'is-git': true, git: { $throws: 'git gave up' }, kill: { $by: { terminal: { $throws: 'No such terminal' } } }, 'agent-names': ['claude', 'codex'], 'tell-agent': { $by: { claude: { $throws: 'The file is held' } } } }), [['relocate', 'p', '/new']]],
  [world({ sessions, 'end-design-agents': { $after: 100 }, exit: { $after: 200 } }), [['relocate', 'p', '/new'], ['tick', 100], ['tick', 100]]],
  [world({ sessions, 'end-design-agents': { $throws: 'The host is gone' } }), [['relocate', 'p', '/new'], LEFT[0]]],
  [world({ sessions, suspend: { $throws: 'The host is gone' } }), [['relocate', 'p', '/new'], LEFT[0]]],
  // One end fails, and the others go on.
  [world({ sessions, 'end-design-agents': fails('The host is gone'), exit: { $after: 50 } }), [['relocate', 'p', '/new'], ['tick', 50], LEFT[0]]],
  [world({ sessions, 'end-design-agents': { $after: 50 }, exit: { $by: { terminal: fails('The host is gone'), bare: { $after: 100 } } } }), [['relocate', 'p', '/new'], ['tick', 50], ['tick', 50], LEFT[0]]],
  // The folder has moved, and the project cannot be written.
  [world({ at: toMove, 'update-path': fails('SQLITE_BUSY: database is locked') }), [['relocate', 'p', '/p2', MOVE], ...LEFT]],
  // One of its rows cannot be written.
  [world({}, { sql: { p: [...placed('/p'), 'ALTER TABLE backlog_attachments RENAME TO moved'] } }), [['relocate', 'p', '/new'], LEFT[0], LEFT[1]]],
  [world({ at: toMove }, { open: { id: 'q', path: '/taken' } }), [['relocate', 'p', '/p2', MOVE], ...LEFT]],
  [world({ 'is-git': true, 'discard-spares': { $throws: 'The folder is held' } }), [['relocate', 'p', '/new']]],
];

/** Git runs nothing until the license of Xcode is accepted, and any other end of it is reported. */
const REFUSED: Array<[World, Call[]]> = [
  "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license'.\n",
  'xcode-select: something else\n',
].map((words) => [world({ 'is-git': true, git: fails(`git worktree repair /new/.kangentic/worktrees/1 exited with code 69: ${words}`) }), [['relocate', 'p', '/new'], LEFT[0]]]);

const onWindows = (answers: object): World & { windows: boolean } => ({
  windows: true, open: { id: 'p', path: 'C:\\Users\\dev\\p' }, projects: [{ id: 'p', path: 'C:\\Users\\dev\\p' }, { id: 'q', name: 'Other', path: 'D:/Taken' }], sql: { p: placed('c:\\users\\DEV\\p', '\\') },
  answers: { at: { $by: { 'D:\\new': 'folder', 'd:\\taken': 'folder', 'C:\\Users\\dev\\p': 'folder', 'D:\\': 'folder' } }, ...answers },
});
const ON_WINDOWS: Array<[World, Call[]]> = [
  [onWindows({}), [['relocate', 'p', 'c:/users/dev/P'], ['relocate', 'p', 'd:\\taken'], ['relocate', 'p', 'D:/new'], ...LEFT]],
  [onWindows({ at: { $by: { 'C:\\Users\\dev\\p': 'folder', 'D:\\': 'folder' } } }), [['relocate', 'p', 'c:\\users\\dev\\p\\in', MOVE], ['relocate', 'p', 'D:\\p2', MOVE]]],
];

export const refusedRepairs = { 'relocations-refused': { ...scenarios(app, REFUSED), platform: 'linux' } };

export default {
  'relocations': { ...scenarios(app, RELOCATED), platform: 'linux' },
  'relocations-windows': { ...scenarios(app, ON_WINDOWS), platform: 'win32' },
};

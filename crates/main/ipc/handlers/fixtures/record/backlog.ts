// The messages about the backlog, the way between it and the board, and the import of issues.
import { isDeepStrictEqual } from 'node:util';
import { trackFeatureUsed } from '../../../../../../src/main/analytics/usage';
import { removeTaskArtifacts } from '../../../../../../src/main/artifacts/local/local-artifact-service';
import { supersedeMessageDeliveries } from '../../../../../../src/main/automations/turn-end/turn-end-passes';
import { boardRegistry } from '../../../../../../src/main/boards';
import type { BoardAdapter } from '../../../../../../src/main/boards/shared';
import { recordPush } from '../../../../../../src/main/diagnostics/ipc-recorder';
import { registerBacklogHandlers, withSourceTaskLabel } from '../../../../../../src/main/ipc/handlers/backlog';
import { cleanupTaskResources, ensureTaskBranchCheckout, ensureTaskWorktree, notifySpawnBlocked, openAttachmentFile, spawnAgent } from '../../../../../../src/main/ipc/helpers';
import { issueLinkServers, readyIssueLinkServers } from '../../../../../../src/main/issue-links/issue-link-servers';
import { linkPR } from '../../../../../../src/main/pr/pr-linking';
import { linkPromotedPullRequest } from '../../../../../../src/main/pr/promoted-pull-request';
import { clearSpawnProgress, createProgressCallback } from '../../../../../../src/main/transition-engine/spawn-progress';
import { isInWorkflow } from '../../../../../../src/main/workflows/workflow-home';
import { workflowTitleOf } from '../../../../../../src/main/workflows/workflow-lock-check';
import type { ExternalIssue, ImportSource, Task } from '../../../../../../src/shared/types';
import { replace, type Fake, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, id, PLANNING, row, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { files, NONE, openedAttachment, projectRepo, say, two } from './board';
import { appWith, card, given, now, PROJECT } from './settings';

const disk = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles;

/** What a board of a recording can do. */
interface Able { stub?: boolean; typed?: boolean; hydrates?: boolean; lists?: boolean; files?: boolean; prepares?: boolean; resolves?: boolean }

const board = (fake: Fake, source: string, able: Able) => ({
  id: source,
  displayName: 'Sample',
  icon: 'box',
  status: able.stub ? 'stub' : 'stable',
  workItemTypeIsItemType: able.typed,
  checkCli: (repository?: string) => fake.later('check', source, repository ?? null),
  fetch: async (input: { source: string; repository: string }, find: (source: string, ids: string[]) => Set<string>, project?: { path: string }) => {
    const { finds, ...page } = await fake.later('fetch', input.repository, input, project?.path ?? null) as { finds?: string[] };
    if (finds) fake.log(['found', [...find(input.source, finds)].sort()]);
    return page;
  },
  downloadImages: async (body: string) => (await fake.later('images', body)) ?? { attachments: [], skippedCount: 0 },
  ...(able.hydrates ? {
    hydrateForImport: async (repository: string, issues: ExternalIssue[]) => {
      const more = await fake.later('hydrate', repository, issues.map((issue) => issue.externalId));
      return issues.map((issue) => ({ ...issue, body: `${issue.body}${more}` }));
    },
  } : {}),
  ...(able.lists ? { listExternalIds: (input: { source: string; repository: string }, project?: { path: string }) => fake.later('list-ids', input.repository, input.source, project?.path ?? null) } : {}),
  ...(able.files ? { downloadFileAttachments: (attached: Array<{ url: string }>) => fake.later('files', attached.map((one) => one.url).join(' ')) } : {}),
  ...(able.prepares ? { prepareSource: (repository: string, project?: { path: string }) => fake.later('prepare', repository, project?.path ?? null) } : {}),
  ...(able.resolves ? { resolveLabel: (repository: string) => fake.later('resolve', repository) } : {}),
}) as unknown as BoardAdapter;

/** The port gives a source an id that nobody can guess, so a new one is only called new. */
const tidySource = (source: ImportSource) => ({ ...source, id: source.id.length === 36 ? 'new' : source.id });
const tidy = (answer: unknown): unknown => {
  if (Array.isArray(answer)) return answer.map(tidy);
  return answer !== null && typeof answer === 'object' && 'repository' in answer ? tidySource(answer as ImportSource) : answer;
};

type Start = { signal: AbortSignal; onProgress: (phase: string) => void; projectId: string };

function app(world: World, log: Log) {
  disk().files.clear();
  const { fake, context, handlers, methods } = appWith(world, log, (asked) => ({
    context: { projectRepo: projectRepo(world) },
    config: {
      getEffectiveConfig: (path?: string) => { asked.ask('effective-config', path ?? null); return { git: { defaultBaseBranch: 'main' }, backlog: { priorities: asked.quiet('priorities') } }; },
      loadProjectOverrides: (path: string) => (asked.quiet('overrides') as Record<string, object> | undefined)?.[path] ?? null,
      saveProjectOverrides: (path: string, overrides: { importSources?: ImportSource[] }) => {
        asked.ask('save-overrides', path, { ...overrides, importSources: overrides.importSources?.map(tidySource) });
        world.answers = { ...world.answers, overrides: { ...(asked.quiet('overrides') as object), [path]: overrides } };
      },
    },
  }));
  Object.assign(context.sessionManager, {
    removeByTaskId: async (taskId: string, options: object) => {
      if (!isDeepStrictEqual(options, { keepShellPanes: true })) throw new TypeError(JSON.stringify(options));
      await fake.later('end-sessions', taskId);
    },
  });
  // A step that is told to stop does so when it would have ended.
  const step = async (name: string, { signal, onProgress, projectId }: Start, ...values: unknown[]) => {
    onProgress(`${name}...`);
    try {
      await fake.later(name, ...values, projectId);
      if (signal.aborted) throw new Error('aborted');
    } catch (error) {
      throw error instanceof Error && error.message === 'aborted' ? new DOMException('This operation was aborted', 'AbortError') : error;
    }
  };
  const servers = () => ({ gitlab: new Set((fake.quiet('servers') ?? []) as string[]) });
  const restore = replace({
    ensureTaskWorktree: async (_context: unknown, task: Task, _tasks: unknown, path: string, options: Start) => {
      await step('worktree', options, task.id, path);
      task.worktree_path = `/w/${task.display_id}`;
    },
    ensureTaskBranchCheckout: (_context: unknown, task: Task, path: string, options: Start) => step('checkout', options, task.id, task.worktree_path, path),
    spawnAgent: async (options: { task: Task; fromSwimlaneId: string; toLane: { id: string }; signal: AbortSignal; projectId: string; projectPath: string }) => {
      const { task, fromSwimlaneId, toLane, signal, projectId, projectPath } = options;
      const known = ['attachments', 'context', 'engine', 'fromSwimlaneId', 'projectId', 'projectPath', 'sessionRepo', 'signal', 'task', 'tasks', 'toLane'];
      if (!isDeepStrictEqual(Object.keys(options).sort(), known)) throw new TypeError(Object.keys(options).join());
      await step('spawn', { signal, projectId, onProgress: () => {} }, task.id, task.worktree_path, fromSwimlaneId, toLane.id, projectPath);
    },
    notifySpawnBlocked: (_context: unknown, task: Task, failed: string, error: Error, projectId: string) => { fake.ask('blocked', task.id, failed, error.message, projectId); },
    createProgressCallback: (_window: unknown, taskId: string) => (phase: string) => { fake.ask('progress', taskId, phase); },
    clearSpawnProgress: (_window: unknown, taskId: string) => { fake.ask('clear-progress', taskId); },
    cleanupTaskResources: async (_context: unknown, task: Task, _tasks: unknown, projectId: string, path: string) => { await fake.later('clean-up', task.id, projectId, path); },
    removeTaskArtifacts: async (path: string, taskId: string) => { await fake.later('remove-artifacts', path, taskId); },
    linkPromotedPullRequest: (_tasks: unknown, taskId: string, url: string, path: string) => fake.later('link', taskId, url, path),
    linkPR: async (_context: unknown, { projectId, taskId, ...how }: { projectId: string; taskId: string }) => {
      if (!isDeepStrictEqual(how, { force: true, preserveLinkOnNotFound: true, caller: 'link_pass' })) throw new TypeError(JSON.stringify(how));
      await fake.later('read-pr', projectId, taskId);
    },
    isInWorkflow: (task: Task) => typeof fake.quiet('workflow', task.id) === 'string',
    workflowTitleOf: (task: Task) => fake.quiet('workflow', task.id),
    supersedeMessageDeliveries: (taskId: string) => { fake.ask('supersede', taskId); },
    issueLinkServers: servers,
    readyIssueLinkServers: async () => { await fake.later('ready-servers'); return servers(); },
    openAttachmentFile: openedAttachment(fake),
    trackFeatureUsed: (feature: string) => { fake.ask('feature', feature); },
    // The port's window writes this one down itself.
    recordPush: (channel: string, values: unknown[], options?: { dropped?: boolean }) => { if (channel !== 'task:changedInOtherWindow') log(['record-push', channel, values, options?.dropped ?? false]); },
  }, () => ({
    ensureTaskWorktree, ensureTaskBranchCheckout, spawnAgent, notifySpawnBlocked, createProgressCallback, clearSpawnProgress, cleanupTaskResources, removeTaskArtifacts, linkPromotedPullRequest, linkPR,
    isInWorkflow, workflowTitleOf, supersedeMessageDeliveries, issueLinkServers, readyIssueLinkServers, openAttachmentFile, trackFeatureUsed, recordPush,
  }));
  const registered = (boardRegistry as unknown as { adapters: Map<string, BoardAdapter> }).adapters;
  const original = [...registered];
  registered.clear();
  for (const [source, able] of Object.entries((fake.quiet('boards') ?? {}) as Record<string, Able>)) registered.set(source, board(fake, source, able));
  registerBacklogHandlers(context);
  return {
    ...methods,
    end: () => {
      registered.clear();
      for (const [source, adapter] of original) registered.set(source, adapter);
      restore();
      methods.end();
    },
    files,
    drop: (file: string) => { disk().files.delete(file); },
    put: (file: string, text: string) => { disk().files.set(file, Buffer.from(text)); },
    // The user opens another project.
    leave: () => { Object.assign(context, { currentProjectId: 'q', currentProjectPath: '/q' }); },
    /** A file of so many characters in base64. */
    large: (length: number) => handlers['backlogAttachment:add'](null, { backlog_task_id: 'i', filename: 'large.bin', data: 'A'.repeat(length), media_type: 'image/png' }),
    do: (channel: string, page: number | null, ...values: unknown[]) => {
      const answer = handlers[channel](page && { sender: { id: page, isDestroyed: () => false } }, ...values);
      if (!channel.startsWith('backlog:importSources')) return answer;
      return answer instanceof Promise ? answer.then(tidy) : tidy(answer);
    },
  };
}

const at = '2026-12-01T00:00:00.000Z';
let position = 0;
const item = (itemId: string, values: object = {}) => row('backlog_tasks', { id: itemId, title: `Item ${itemId}`, position: (position += 1), created_at: at, updated_at: at, ...values });
const ITEMS: Call = ['rows', 'SELECT id, title, description, priority, labels, position, external_id, external_source, external_url, external_repository, attachment_count, updated_at FROM backlog_tasks ORDER BY position'];
const TASKS: Call = ['rows', 'SELECT id, title, description, swimlane_id, position, priority, labels, session_id, external_id, external_source, external_url, external_repository FROM tasks ORDER BY id'];
const LINKS: Call = ['rows', 'SELECT task_id, backlog_task_id, tracker, issue_id, display_id, repository, url, title FROM task_issue_links ORDER BY url, task_id'];
const pending = (filename: string, data = 'aGk=') => ({ filename, data, media_type: 'text/plain' });

const MESSAGES: Array<[World, Call[]]> = [
  [two([], { servers: ['https://git.example.com'] }), [
    say('backlog:list'), say('backlog:create', { title: 'One' }), say('backlog:create', { title: 'Two', description: 'Do it', priority: 2, labels: ['a'], assignee: 'x', dueDate: '2026-12-31', itemType: 'Bug', pendingAttachments: [pending('a.txt'), pending('b c.txt', 'aGVsbG8=')] }),
    say('backlog:create', { title: 'Far', externalUrl: 'https://git.example.com/group/app/-/issues/7', externalId: '7', externalSource: 'gitlab', externalRepository: 'group/app', externalMetadata: { more: 1 }, syncStatus: 'imported', pendingAttachments: [] }),
    LINKS, ['files'], say('backlog:list'),
  ]],
  [two([item('i'), item('j', { priority: 3, labels: '["a"]' }), item('k'), item('l')]), [
    say('backlog:update', { id: 'i', title: 'New', labels: ['b'], pendingAttachments: [pending('a.txt')] }), say('backlog:update', { id: 'j', priority: 0, description: 'More' }), say('backlog:update', { id: 'j' }), say('backlog:update', { id: 'gone', title: 'x', pendingAttachments: [pending('a.txt')] }),
    ITEMS, say('backlog:reorder', ['k', 'i', 'l', 'j'], 'i'), ITEMS, ['tick', 10], say('backlog:reorder', ['i', 'j', 'k', 'l'], 7), say('backlog:reorder', ['j', 'i', 'k', 'l']), say('backlog:reorder', ['i', 'j', 'k', 'l'], 'gone'), ITEMS,
    say('backlog:delete', 'i'), say('backlog:delete', 'gone'), ['files'], ITEMS, say('backlogAttachment:add', { backlog_task_id: 'j', ...pending('z.txt') }), say('backlog:bulk-delete', ['j', 'gone', 'k']), say('backlog:bulk-delete', []), ['files'], ITEMS,
  ]],
  // A file that cannot be written: the item is there without it.
  [two([item('i')]), [['put', `/p/.kangentic/backlog/${id(15)}/attachments`, 'x'], say('backlog:create', { title: 'One', pendingAttachments: [pending('a.txt')] }), ['put', '/p/.kangentic/backlog/i/attachments', 'x'], say('backlog:update', { id: 'i', title: 'New', pendingAttachments: [pending('a.txt')] }), ITEMS]],
  // Levels and labels are the board's too.
  [two([
    item('i', { priority: 1, labels: '["a","b"]' }), item('j', { priority: 2, labels: '["b"]' }), item('k', { labels: 'broken' }), card({ priority: 1, labels: '["a"]' }), card({ priority: 4, session_id: null }, 'u'),
    `UPDATE swimlanes SET first_message_filter = '{"priorities":[1,3]}' WHERE id = '${EXECUTING}'`,
    row('column_automations', { id: 'a', swimlane_id: EXECUTING, name: 'Go', type: 'send_message', trigger: 'enter', position: 0, enabled: 1, config_json: '{"message":"Go"}', filter_json: '{"priorities":[1,2],"labels":["a"]}', created_at: at, updated_at: at }),
  ]), [
    say('backlog:remapPriorities', { 1: 0, 2: 1, 3: 3 }), ITEMS, TASKS, ['rows', 'SELECT filter_json, updated_at FROM column_automations'], ['rows', `SELECT first_message_filter FROM swimlanes WHERE id = '${EXECUTING}'`], say('backlog:remapPriorities', {}),
    say('backlog:renameLabel', 'a', 'b'), ITEMS, TASKS, say('backlog:renameLabel', 'gone', 'x'), say('backlog:deleteLabel', 'b'), say('backlog:deleteLabel', 'b'), ITEMS, TASKS,
    // All of it or nothing.
    ['sql', "CREATE TRIGGER refuses BEFORE UPDATE ON swimlanes BEGIN SELECT RAISE(ABORT, 'It is refused'); END"], say('backlog:remapPriorities', { 0: 2 }), ITEMS, TASKS,
  ]],
  ...[NONE, { open: { id: 'p', path: '' } }].map((open): [World, Call[]] => [two([item('i')], {}, open), [
    say('backlog:list'), say('backlog:create', { title: 'x' }), say('backlog:update', { id: 'i' }), say('backlog:delete', 'gone'), say('backlog:reorder', []), say('backlog:bulk-delete', []), say('backlog:remapPriorities', {}), say('backlog:renameLabel', 'a', 'b'), say('backlog:deleteLabel', 'a'),
    say('backlog:promote', { backlogTaskIds: ['i'], targetSwimlaneId: TO_DO }), say('backlog:demote', { taskId: 't' }), say('backlog:importGetCached', { source: 'github_issues', repository: 'o/r' }), say('backlog:importReconcile', { source: 'github_issues', repository: 'o/r' }),
    say('backlog:importExecute', { source: 'github_issues', repository: 'o/r', issues: [] }), say('backlog:importSourcesList'), say('backlog:importSourcesAdd', { source: 'github_issues', url: '' }), say('backlog:importSourcesRemove', 'x'), say('backlog:importSourcesUpdate', { id: 'x', taskLabel: '' }),
    say('backlogAttachment:list', 'i'), say('backlogAttachment:add', { backlog_task_id: 'i', ...pending('a.txt') }), say('backlogAttachment:remove', 'x'), say('backlogAttachment:getDataUrl', 'x'), say('backlogAttachment:open', 'x'),
  ]]),
];

const attached = `/p/.kangentic/backlog/i/attachments/${id(15)}_a_b.png`;
const attach = (values: object = {}): Call => say('backlogAttachment:add', { backlog_task_id: 'i', filename: 'a b.png', data: 'aGk=', media_type: 'image/png', ...values });
const ATTACHMENTS: Array<[World, Call[]]> = [
  [two([item('i')]), [
    say('backlogAttachment:list', 'i'), attach(), attach({ filename: 'notes.md', data: 'IyBO' }), attach({ backlog_task_id: 'gone' }), ['files'], say('backlogAttachment:list', 'i'), say('backlogAttachment:getDataUrl', id(15)), say('backlogAttachment:getDataUrl', 'gone'),
    say('backlogAttachment:open', id(15)), now('open-attachment', 'No app opens it'), say('backlogAttachment:open', id(16)), say('backlogAttachment:open', 'gone'), ['drop', attached], say('backlogAttachment:getDataUrl', id(15)),
    say('backlogAttachment:remove', id(15)), say('backlogAttachment:remove', 'gone'), ['files'], ITEMS, ['large', 13_981_016],
  ]],
  [two([item('i')], { 'board-changed': { $throws: 'A listener failed' } }), [attach(), ['files']]],
];

const FROM = { external_id: '7', external_source: 'github_issues', external_repository: 'o/r', external_url: 'https://github.com/o/r/pull/7' };
const linkOf = (values: object) => row('task_issue_links', { id: 'link', tracker: 'github', issue_id: '7', display_id: '#7', repository: 'o/r', url: 'https://github.com/o/r/issues/7', title: 'Seven', created_at: at, ...values });
const fileOf = (fileId: string, itemId = 'i') => row('backlog_attachments', { id: fileId, backlog_task_id: itemId, filename: `${fileId}.txt`, file_path: `/p/${fileId}.txt`, media_type: 'text/plain', size_bytes: 2, created_at: at });
const promote = (itemIds: string[], column: string = TO_DO): Call => say('backlog:promote', { backlogTaskIds: itemIds, targetSwimlaneId: column });
const after = (milliseconds: number, value: unknown = null) => ({ $after: milliseconds, $value: value });
const SLOW = { worktree: after(10), checkout: after(10), spawn: after(10) };
const ticks = (count: number): Call[] => Array.from({ length: count }, (): Call => ['tick', 10]);
const PROMOTES: Array<[World, Call[]]> = [
  // What an item brings with it.
  [two([item('i', { description: 'Do it', priority: 2, labels: '["a"]', ...FROM }), linkOf({ backlog_task_id: 'i' }), fileOf('f'), fileOf('g'), item('j'), item('k')]), [
    ['put', '/p/f.txt', 'hi'], ['put', '/p/g.txt', 'you'], promote(['i', 'gone', 'k']), TASKS, ITEMS, LINKS, ['files'], ['rows', 'SELECT task_id, filename, file_path, size_bytes FROM task_attachments ORDER BY filename'], promote([]), promote(['gone']), promote(['j'], 'nowhere'), ITEMS,
  ]],
  // A file that is gone is left behind. One that cannot be copied keeps its item, and what came before it is on the board.
  [two([item('i'), fileOf('f'), fileOf('g')]), [['put', '/p/g.txt', 'you'], promote(['i']), ['files'], ITEMS]],
  [two([item('i', FROM), item('j', { ...FROM, external_url: 'https://github.com/o/r/pull/8' }), fileOf('f', 'j'), item('k')], { link: after(10, { url: 'x' }) }), [['put', '/p/f.txt', 'hi'], ['put', `/p/.kangentic/tasks/${id(17)}/attachments`, 'x'], promote(['i', 'j', 'k'], EXECUTING), ...ticks(1), TASKS, ITEMS, ['files']]],
  [two([item('i')], { 'board-changed': { $throws: 'A listener failed' } }), [promote(['i']), ITEMS]],
  // The pull request it came from.
  [two([item('i', FROM), item('j', { external_url: 'https://github.com/o/r/pull/8' }), item('k', { external_url: '' })], { link: { $by: { [id(15)]: after(10, { url: 'x' }), [id(16)]: after(10) } }, 'read-pr': after(10) }), [promote(['i', 'j', 'k']), ...ticks(2)]],
  ...[{ link: { $throws: 'No remote' } }, { link: { url: 'x' }, 'read-pr': { $throws: 'No answer' } }].map((answers): [World, Call[]] => [two([item('i', FROM)], answers), [promote(['i'])]]),
  [two([item('i', FROM)], { link: { url: 'x' } }, { windowGone: true }), [promote(['i'])]],
  // Their agents start one after the other.
  [two([item('i'), item('j')], SLOW), [promote(['i', 'j'], EXECUTING), ...ticks(6)]],
  [two([item('i'), item('j')], { ...SLOW, worktree: { $by: { [id(15)]: { $throws: 'No worktree' } } }, checkout: { $throws: 'No branch' } }), [promote(['i', 'j'], EXECUTING), ...ticks(1)]],
  [two([item('i'), item('j')], { ...SLOW, spawn: after(10, { $throws: 'No such agent' }) }), [promote(['i', 'j'], EXECUTING), ...ticks(4)]],
  // One that is called off, by itself and because the task goes back. Each runs out, because the original's locks are one for all cases.
  ...['worktree', 'checkout', 'spawn'].map((name): [World, Call[]] => [two([item('i'), item('j')], { ...SLOW, [name]: { $by: { [id(15)]: after(10, { $throws: 'aborted' }) } } }), [promote(['i', 'j'], EXECUTING), ...ticks(6), TASKS]]),
  [two([item('i')], { ...SLOW, spawn: after(10, { $throws: 'aborted' }) }), [promote(['i'], EXECUTING), ...ticks(2), ['sql', 'DELETE FROM tasks'], ...ticks(1)]],
  // Its project was removed meanwhile.
  [two([item('i')], { ...SLOW, spawn: after(10, { $throws: 'aborted' }) }), [promote(['i'], EXECUTING), ...ticks(2), ['close', 'p'], ...ticks(1)]],
  [two([item('i')], SLOW), [promote(['i'], EXECUTING), say('backlog:demote', { taskId: id(15) }), ...ticks(1), TASKS, ITEMS]],
  // The second one is moved, or goes back, while the first one starts. Its own start has not begun, so nothing stops it.
  [two([item('i'), item('j')], SLOW), [promote(['i', 'j'], EXECUTING), ['sql', `UPDATE tasks SET swimlane_id = '${PLANNING}' WHERE id = '${id(17)}'`], ...ticks(6), TASKS]],
  [two([item('i'), item('j')], SLOW), [promote(['i', 'j'], EXECUTING), say('backlog:demote', { taskId: id(17) }), ...ticks(6), TASKS, ITEMS]],
  // It joined a workflow, so it stays and its agent starts.
  [two([item('i')], SLOW), [promote(['i'], EXECUTING), now('workflow', 'Release'), say('backlog:demote', { taskId: id(15) }), ...ticks(4), TASKS, ITEMS]],
  // It is called off while something else holds the task.
  [two([item('i')], SLOW), [['lock', id(15), 10], promote(['i'], EXECUTING), say('backlog:demote', { taskId: id(15) }), ...ticks(5), TASKS, ITEMS]],
  [two([item('i')], SLOW), [promote(['i'], EXECUTING), ...ticks(3), say('backlog:demote', { taskId: id(15) }), ITEMS]],
];

const demote = (input: object = {}, projectId?: string | null, page: number | null = 1): Call => ['do', 'backlog:demote', page, { taskId: 't', ...input }, ...(projectId === undefined ? [] : [projectId])];
const taskFile = (fileId: string) => row('task_attachments', { id: fileId, task_id: 't', filename: `${fileId}.txt`, file_path: `/p/${fileId}.txt`, media_type: 'text/plain', size_bytes: 2, created_at: at });
const FAR: Partial<World> = { sql: { p: [], q: [card({ session_id: null, swimlane_id: id(10) }, 'far')] } };
const DEMOTES: Array<[World, Call[]]> = [
  [two([card({ description: 'Do it', priority: 2, labels: '["a"]', ...FROM }), linkOf({ task_id: 't' }), taskFile('f'), taskFile('g'), card({ position: 1, session_id: null }, 'u'), item('i')]), [['put', '/p/f.txt', 'hi'], demote({}, 'p'), TASKS, ITEMS, LINKS, ['files'], demote({ taskId: 'u', priority: 0, labels: ['b'] }, undefined, 2), ITEMS]],
  [two([card({ priority: 2, labels: '["a"]' })]), [demote({ priority: 1, labels: [] }, null, null), demote({}, 'p'), demote({ taskId: 'far' }, 'q'), demote({ taskId: 'far' }, 'q'), demote({}, 'unknown'), demote({}, 'broken'), demote({}, '')]],
  [two([], {}, { ...FAR, open: { id: null, path: null } }), [demote({ taskId: 'far' }, 'q', 2)]],
  [two([], {}, { ...FAR, projects: [{ ...PROJECT, id: 'q', path: '' }] }), [demote({ taskId: 'far' }, 'q')]],
  // One of a workflow stays, also when it joined while this waited.
  [two([card()], { workflow: 'Release' }), [demote(), TASKS, now('workflow', ''), demote()]],
  [two([card()]), [['lock', 't', 10], demote(), now('workflow', 'Release'), ['tick', 10], TASKS]],
  [two([card()]), [['lock', 't', 10], demote(), ['sql', 'DELETE FROM tasks'], ['tick', 10]]],
  // Its project is removed meanwhile.
  [two([card()]), [['lock', 't', 10], demote(), ['close', 'p'], ['tick', 10]]],
  [two([card()], { 'clean-up': after(10) }), [demote(), ['close', 'p'], ['tick', 10]]],
  // What can go wrong.
  [two([card()], { 'clean-up': after(10, { $throws: 'It holds on' }) }), [demote(), ['tick', 10], TASKS, ITEMS]],
  [two([card(), taskFile('f'), linkOf({ task_id: 't' })]), [['put', '/p/f.txt', 'hi'], ['put', `/p/.kangentic/backlog/${id(15)}/attachments`, 'x'], demote(), TASKS, ITEMS, LINKS, ['files']]],
  [two([card()], { 'remove-artifacts': after(10), 'board-changed': { $throws: 'A listener failed' } }), [demote(), ITEMS]],
];

const GITHUB = { source: 'github_issues', repository: 'o/r' };
const issue = (issueId: string, more: object = {}) => ({
  externalId: issueId, externalSource: 'github_issues', externalUrl: `https://github.com/o/r/issues/${issueId}`, title: `Issue ${issueId}`, body: `Body ${issueId}`, labels: ['a'], assignee: null, state: 'open', stateCategory: 'open',
  createdAt: at, updatedAt: at, alreadyImported: false, attachmentCount: 0, ...more,
});
const cached = (issueId: string, fetchedAt: string, more: object = {}, updatedAt = at) =>
  row('remote_item_cache', { external_source: 'github_issues', repository: 'o/r', external_id: issueId, remote_updated_at: updatedAt, state_category: 'open', payload: JSON.stringify(issue(issueId, more)), fetched_at: fetchedAt });
const RECENT = '2026-12-22T09:08:07.654Z';
const page = (issues: object[], more: object = {}) => ({ issues, totalCount: issues.length, hasNextPage: false, ...more });
const CACHE: Call = ['rows', 'SELECT external_source, repository, external_id, remote_updated_at, fetched_at FROM remote_item_cache ORDER BY repository, external_id'];
const reconcile = (more: object = {}): Call => say('backlog:importReconcile', { ...GITHUB, ...more });
const boards = (able: Able = {}) => ({ boards: { github_issues: able } });
const FETCHES: Array<[World, Call[]]> = [
  [two([], { boards: { github_issues: {}, linear: { stub: true } }, check: { $each: [{ available: true, authenticated: false, error: 'Sign in' }, { available: true, authenticated: true }, { $throws: 'It broke' }] } }), [
    say('backlog:importCheckCli', 'github_issues'), say('backlog:importCheckCli', 'github_issues', 'o/r'), say('backlog:importCheckCli', 'github_issues', null), say('backlog:importCheckCli', 'trello'), say('backlog:importCheckCli', 'gone'),
    reconcile({ source: 'linear' }), reconcile({ source: 'trello' }), reconcile({ source: 'gone' }), say('backlog:importGetCached', { ...GITHUB, source: 'gone' }),
  ]],
  // The issues of the last time, and which of them are here.
  [two([cached('1', RECENT), cached('2', RECENT, {}, '2026-12-02T00:00:00.000Z'), cached('3', RECENT, { stateCategory: 'other' }), item('i', { external_id: '1', external_source: 'github_issues' }), item('j', { external_id: '2', external_source: 'github_issues', external_repository: 'o/other' })]), [
    say('backlog:importGetCached', GITHUB), say('backlog:importGetCached', { ...GITHUB, projectId: 'p' }), say('backlog:importGetCached', { ...GITHUB, projectId: 'q' }), say('backlog:importGetCached', { ...GITHUB, repository: 'other' }), say('backlog:importGetCached', { ...GITHUB, projectId: '' }),
  ]],
  // The first time all of them are fetched, page by page. After that only what changed.
  [two([item('i', { external_id: '1', external_source: 'github_issues', external_repository: 'o/r' }), card({ external_id: '3', external_source: 'github_issues' })], {
    ...boards(), fetch: { $each: [page([issue('1'), issue('2')], { hasNextPage: true, finds: ['1', '2', '3'] }), page([issue('2', { title: 'Newer', updatedAt: '2026-12-03T01:00:00+01:00' }), issue('3')]), page([issue('4')]), page([]), page([issue('2')]), page([])] },
  }), [reconcile(), CACHE, ['tick', 10], reconcile({ mode: 'incremental' }), reconcile(), reconcile({ mode: 'full', projectId: 'p' }), CACHE, reconcile({ mode: 'full' }), CACHE]],
  // One that was not read whole for more than a day is.
  [two([cached('1', RECENT), cached('2', RECENT)], { ...boards(), fetch: page([issue('1')]) }), [reconcile(), ['tick', 1], reconcile(), CACHE, ['sql', "UPDATE remote_item_cache SET fetched_at = 'never'"], reconcile()]],
  [two([cached('1', RECENT), cached('2', RECENT)], { ...boards({ lists: true }), fetch: page([]), 'list-ids': { $each: [['2', '9'], [], { $throws: 'No answer' }] } }), [['tick', 1], reconcile({ projectId: 'p' }), reconcile(), reconcile(), CACHE]],
  // Of another project, and of one that is gone.
  [two([], { ...boards({ lists: true }), fetch: page([issue('1')], { finds: ['1'] }), 'list-ids': ['1'] }, { sql: { p: [], q: [], lost: [] } }), [reconcile({ projectId: 'q' }), CACHE, say('backlog:importGetCached', { ...GITHUB, projectId: 'q' }), reconcile({ projectId: 'lost' })]],
  // Its project is removed while the service is asked.
  ...[{ finds: ['1'] }, {}].map((more): [World, Call[]] => [two([], { ...boards(), fetch: after(10, page([issue('1')], more)) }), [reconcile(), ['close', 'p'], ['tick', 10]]]),
  [two([cached('1', RECENT)], { ...boards({ lists: true }), fetch: page([]), 'list-ids': after(10, ['1']) }), [['tick', 1], reconcile(), ['close', 'p'], ['tick', 10]]],
  // Two for one source wait for each other, also when the first fails. Others do not.
  [two([], { ...boards(), fetch: { $each: [after(10, page([issue('1')])), after(10, page([issue('2')])), after(10, { $throws: 'No answer' }), after(10, page([issue('3')]))] } }), [reconcile(), reconcile({ mode: 'full' }), reconcile({ repository: 'other' }), ...ticks(2), reconcile(), ...ticks(1), CACHE]],
  [two([], { ...boards(), fetch: { $each: [after(10, page([issue('1')])), after(10, page([issue('2')]))] } }), [reconcile({ projectId: 'p' }), reconcile({ projectId: 'q' }), ...ticks(2), CACHE]],
  [two([], { ...boards(), fetch: { $each: [after(10, { $throws: 'No answer' }), after(10, page([issue('3')]))] } }), [reconcile(), reconcile(), ...ticks(2), CACHE]],
];

const picked = (issueId: string, more: object = {}) => ({ externalId: issueId, externalUrl: `https://github.com/o/r/issues/${issueId}`, title: `Issue ${issueId}`, body: `Body ${issueId}`, labels: ['a'], assignee: null, ...more });
const take = (issues: object[], more: object = {}): Call => say('backlog:importExecute', { ...GITHUB, issues, ...more });
const file = (filename: string) => ({ filename, data: 'aGk=', mediaType: 'image/png', sizeBytes: 2, sourceUrl: `https://files.example.com/${filename}` });
const attachedFiles = [{ url: 'https://files.example.com/x', filename: 'x', sizeBytes: 1 }, { url: 'https://files.example.com/y', filename: 'y', sizeBytes: 1 }];
const saved = (sourceId: string, more: object = {}) => ({ id: sourceId, source: 'github_issues', label: 'o/r', repository: 'o/r', url: 'https://github.com/o/r', createdAt: at, ...more });
const withSources = (...sources: object[]) => ({ overrides: { '/p': { theme: 'dark', importSources: sources } } });
const IMPORTS: Array<[World, Call[]]> = [
  [two([item('i', { external_id: '1', external_source: 'github_issues' })], boards()), [
    take([picked('1'), picked('2', { assignee: 'x', priority: 'high', dueDate: '2026-12-31', itemType: 'Bug' }), picked('3', { priority: 'Highest', dueDate: '', labels: [], fileAttachments: attachedFiles }), picked('4', { priority: 'other', externalUrl: '' })]), ITEMS, LINKS,
    take([]), take([picked('5')], { source: 'trello' }), take([picked('5')], { source: 'gone' }),
  ]],
  // Its level by the project's own names, its type, and what is fetched for the chosen ones only.
  [two([], { ...boards({ typed: true, hydrates: true, files: true }), hydrate: { $each: [' and more', { $throws: 'No answer' }] }, priorities: [{ label: 'Bottom', color: '#000' }, { label: ' HIGH ', color: '#111' }], servers: ['https://git.example.com'], 'ready-servers': after(10) }), [
    take([picked('1', { itemType: 'Bug', priority: 'High' }), picked('2', { itemType: '', priority: 'Lowest', externalUrl: 'https://git.example.com/group/app/-/issues/7' })]), ['tick', 10], take([picked('3'), picked('4')]), ['tick', 10], ITEMS, LINKS,
  ]],
  // Pictures and files.
  [two([], { ...boards({ files: true }), images: { $by: { 'Body 1': { attachments: [file('a.png'), file('b.png')], skippedCount: 1 } } }, files: { attachments: [file('x.png')], skippedCount: 2 } }), [take([picked('1', { fileAttachments: attachedFiles }), picked('2', { fileAttachments: [] }), picked('3', { fileAttachments: attachedFiles })]), ['files']]],
  [two([], { ...boards({ files: true }), images: { $by: { 'Body 2': { $throws: 'It broke' } } }, files: { $throws: 'No answer' } }), [take([picked('1'), picked('2'), picked('3')]), ITEMS, take([picked('4', { fileAttachments: attachedFiles })])]],
  // The project is removed meanwhile.
  [two([], { ...boards(), images: after(10, { attachments: [], skippedCount: 0 }) }), [take([picked('1')]), ['close', 'p'], ['tick', 10]]],
  // A bug that stays: what is open is read again after the wait.
  [two([], { ...boards(), images: after(10, { attachments: [file('a.png')], skippedCount: 0 }) }), [take([picked('1')]), ['leave'], ['tick', 10], ITEMS, ['files']]],
  // The label of the dialog, or else of the source.
  [two([], { ...boards(), ...withSources(saved('s', { taskLabel: 'Mine' }), saved('plain', { repository: 'o/x' }), saved('own', { taskLabel: 'A' })) }), [
    take([picked('1')], { taskLabel: ' Dialog ', sourceId: 's' }), take([picked('2')], { taskLabel: ' ', sourceId: 's' }), take([picked('3')], { sourceId: 'plain' }), take([picked('4')], { sourceId: 'gone' }), take([picked('5')], { sourceId: 'own' }), take([picked('6')], { sourceId: '' }), ITEMS,
  ]],
];

const add = (url: string, more: object = {}): Call => say('backlog:importSourcesAdd', { source: 'github_issues', url, ...more });
const list = say('backlog:importSourcesList');
const REPOSITORY = 'https://github.com/o/r/issues/';
const SOURCES: Array<[World, Call[]]> = [
  [two([]), [
    list, add(REPOSITORY), add('https://github.com/o/r', { taskLabel: 'x' }), add('https://github.com/o/two', { taskLabel: ' Mine ', name: '  ' }), add('https://github.com/o/three', { name: ` ${'n'.repeat(110)} `, taskLabel: ' ' }), add('nowhere'), add('x', { source: 'gone' }),
    add('  npm run list\nmore ', { source: 'script', name: 'List' }), add('npm test', { source: 'script' }), list,
  ]],
  [two([], withSources(saved('s', { taskLabel: 'Mine' }), saved('old', { source: 'folder' }), saved('far', { repository: 'o/x', scopeKind: 'group', host: 'git.example.com' }))), [
    list, say('backlog:importSourcesUpdate', { id: 's', taskLabel: ' Other ' }), say('backlog:importSourcesUpdate', { id: 's', taskLabel: '', name: ` ${'n'.repeat(110)} ` }), say('backlog:importSourcesUpdate', { id: 'far', taskLabel: 'x', name: ' ' }), say('backlog:importSourcesUpdate', { id: 'gone', taskLabel: 'x' }),
    say('backlog:importSourcesRemove', 's'), say('backlog:importSourcesRemove', 'gone'), list,
  ]],
  // A service that knows a better name.
  [two([], { ...boards({ resolves: true }), resolve: { $each: [after(10, 'Better'), 'o/two', '', null, { $throws: 'No answer' }, ' '] } }), [add('https://github.com/o/one'), ['tick', 10], ...['two', 'three', 'four', 'five', 'six'].map((name) => add(`https://github.com/o/${name}`)), add('https://github.com/o/seven', { name: 'Mine' }), list]],
  // The source is removed while its name is asked for.
  [two([], { ...boards({ resolves: true }), resolve: after(10, 'Better') }), [add('https://github.com/o/one'), now('overrides', { '/p': { importSources: [] } }), ['tick', 10], list]],
  // One that looks at a source first.
  [two([], { ...boards({ prepares: true, resolves: true }), prepare: { $each: [{ label: 'Prepared' }, { label: ' ', repository: 'o/whole', scopeKind: 'group', host: 'git.example.com' }, { $throws: 'No such board' }] } }), [add('https://github.com/o/one', { taskLabel: 'Mine', name: 'Mine' }), add('https://github.com/o/two'), add('https://github.com/o/three'), add('nowhere'), list]],
];

const LABELS: Array<[string[], string?]> = [[['a'], undefined], [['a'], ''], [['a'], ' '], [['a'], ' b '], [['a', 'B'], 'b'], [[], 'B'], [['STRASSE'], 'straße'], [['İ'], 'i̇']];

const onLinux = (lists: Array<[World, Call[]]>) => ({ ...scenarios(app, lists), platform: 'linux' });

export default {
  'backlog-messages': onLinux(MESSAGES),
  'backlog-attachments': onLinux(ATTACHMENTS),
  'backlog-promotes': onLinux(PROMOTES),
  'backlog-demotes': onLinux(DEMOTES),
  'import-fetches': onLinux(FETCHES),
  'import-items': onLinux(IMPORTS),
  'import-sources': onLinux(SOURCES),
  'source-labels': { call: withSourceTaskLabel, inputs: LABELS },
};

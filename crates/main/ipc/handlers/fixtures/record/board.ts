// The messages about attachments, columns, automations and the files of a board.
import { pruneDeletedColumnFromProfiles } from '../../../../../../src/main/config/board-config/prune-profile-references';
import { registerBoardHandlers } from '../../../../../../src/main/ipc/handlers/board';
import { openAttachmentFile } from '../../../../../../src/main/ipc/helpers';
import { runAutomationAgain } from '../../../../../../src/main/ipc/helpers/automation-run-again';
import { refreshPlanApprovals } from '../../../../../../src/main/plan-approval/plan-approval-writer';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { replace, type Fake, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { CODE_REVIEW, DONE, EXECUTING, id, PLANNING, row, SHIP_IT, TESTS, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { setPaths } from './churn';
import { appWith, card, given, now, PROJECT, recordOf, running } from './settings';

const disk = () => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles;
/** The files with how large each is. */
export const files = () => [...disk().files].sort(([left], [right]) => (left < right ? -1 : 1)).map(([file, bytes]) => [file, bytes.length]);
export const openedAttachment = (fake: Fake) => (one: { id: string; filename: string; file_path: string }) => fake.later('open-attachment', one.id, one.filename, one.file_path).then((why) => why ?? '');
/** The list of projects, which the usual world does not have. */
export const projectRepo = (world: World) => ({
  getById: (projectId: string) => {
    if (projectId === 'broken') throw new Error('The projects cannot be read');
    return world.projects?.find((project) => project.id === projectId);
  },
  list: () => world.projects ?? [],
});

function app(world: World, log: Log) {
  disk().files.clear();
  const { fake, context, handlers, methods } = appWith(world, log, (asked) => ({
    context: { projectRepo: projectRepo(world) },
    // No prompts of older versions. `crates/main/agent/launch` has the cases with them.
    config: { loadProjectOverrides: () => null },
    board: {
      exists: () => asked.ask('exists') ?? false,
      exportFromDb: () => { asked.ask('export'); },
      applyFileChange: (projectId: string, path: string) => ({ warnings: asked.ask('apply-file', projectId, path) ?? [] }),
      getLastWarnings: (projectId: string) => asked.ask('last-warnings', projectId) ?? [],
      setBoardProfiles: (profiles: unknown, path?: string) => { asked.ask('set-profiles', path ?? null, profiles); },
      removeLocalColumn: (...values: string[]) => { asked.ask('remove-local-column', ...values); },
      getShortcuts: () => asked.ask('shortcuts') ?? [],
      setShortcuts: (shortcuts: unknown, target: string) => { asked.ask('set-shortcuts', target, shortcuts); },
      getPromptEntriesForPath: (path: string) => asked.ask('prompt-entries', path) ?? { team: [], local: [] },
      setPrompts: (entries: unknown, target: string, path: string) => { asked.ask('set-prompts', target, path, entries); },
      setDefaultBaseBranch: (branch: string) => { asked.ask('set-branch', branch); },
      setStopScript: (path: string, script: string | null) => { asked.ask('set-stop-script', path, script); },
      writeBack: () => { asked.ask('write-back'); },
      writeBackForProject: (projectId: string, path: string) => { asked.ask('write-back-for', projectId, path); },
    },
  }));
  const restore = replace({
    pruneDeletedColumnFromProfiles: (_accessors: unknown, column: { columnId: string; columnName: string }) => { fake.ask('prune', column.columnId, column.columnName); },
    refreshPlanApprovals: (projectId: string | null) => { fake.ask('plan-approvals', projectId ?? null); },
    runAutomationAgain: (_context: unknown, ...values: string[]) => fake.later('run-again', ...values),
    openAttachmentFile: openedAttachment(fake),
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { fake.ask('broadcast', channel, ...values); },
  }, () => ({ pruneDeletedColumnFromProfiles, refreshPlanApprovals, runAutomationAgain, openAttachmentFile, broadcast }));
  registerBoardHandlers(context);
  setPaths(fake.quiet('paths'));
  return {
    ...methods,
    end: () => { restore(); methods.end(); },
    files,
    drop: (file: string) => { disk().files.delete(file); },
    /** A file of so many characters in base64. */
    large: (length: number, end: string) => handlers['attachment:add'](null, { task_id: 't', filename: 'large.bin', data: 'A'.repeat(length) + end, media_type: 'application/octet-stream' }),
    do: (channel: string, page: number | null, ...values: unknown[]) => handlers[channel](page && { sender: { id: page, isDestroyed: () => false } }, ...values),
  };
}

export const say = (channel: string, ...values: unknown[]): Call => ['do', channel, null, ...values];
const OTHER = { ...PROJECT, id: 'q', name: 'Other', path: '/q' };
export const NONE: Partial<World> = { open: { id: null, path: null } };
export const two = (rows: string[], answers: object = {}, more: Partial<World> = {}): World => given(rows, { suspend: { $after: 10 }, ...answers }, { projects: [PROJECT, OTHER], sql: { p: rows, q: [card({ session_id: null, swimlane_id: id(10) }, 'far')] }, ...more });

const add = (page: number | null, input: object = {}): Call => ['do', 'attachment:add', page, { task_id: 't', filename: 'a b.png', data: 'aGk=', media_type: 'image/png', ...input }];
const first = `/p/.kangentic/tasks/t/attachments/${id(15)}_a_b.png`;
const ATTACHMENTS: Array<[World, Call[]]> = [
  [two([card()]), [
    say('attachment:list', 't'), add(1), add(2, { filename: 'notes.md', data: 'IyBO', media_type: 'text/markdown' }), add(null, { task_id: 'gone' }), ['files'], say('attachment:list', 't'),
    say('attachment:getDataUrl', id(15)), say('attachment:getDataUrl', 'gone'), say('attachment:open', id(15)), now('open-attachment', 'No app opens it'), say('attachment:open', id(16)), say('attachment:open', 'gone'),
    say('attachment:getDataUrl', id(16)), ['drop', first], say('attachment:getDataUrl', id(15)), say('attachment:open', id(15)), ['do', 'attachment:remove', 2, id(15)], ['do', 'attachment:remove', 1, id(16)], say('attachment:remove', 'gone'), ['files'], say('attachment:list', 't'),
  ]],
  // How large it may be.
  [two([card()]), [['large', 13_981_014, ''], ['large', 13_981_015, ''], ['large', 13_981_016, ''], ['large', 13_981_014, '=='], ['large', 13_981_016, '='], ['large', 20_000_000, ''], ['files'],
    // Or the recording has all of them.
    ...[15, 16].map((number): Call => ['drop', `/p/.kangentic/tasks/t/attachments/${id(number)}_large.bin`]),
  ]],
  // A listener that fails is reported, and the file is there.
  [two([card()], { 'board-changed': { $throws: 'A listener failed' } }), [add(1), ['files']]],
  [two([card()], {}, NONE), [say('attachment:list', 't'), add(1), say('attachment:remove', 'x'), say('attachment:getDataUrl', 'x'), say('attachment:open', 'x')]],
  [two([card()], {}, { open: { id: 'p', path: '' } }), [add(1)]],
];

const LANES: Call = ['rows', 'SELECT id, name, position, role, color, model_override, auto_spawn FROM swimlanes ORDER BY position'];
const COLUMNS: Array<[World, Call[]]> = [
  [two([]), [say('swimlane:list'), say('swimlane:list', 'q'), say('swimlane:list', 'p'), say('swimlane:list', ''), say('swimlane:list', 'unknown'), say('swimlane:list', 'broken')]],
  [two([]), [say('swimlane:create', { name: 'New', color: '#fff', auto_spawn: true }, 'p'), say('swimlane:create', { name: 'More' }), say('swimlane:create', { name: 'Late' }, 'q'), say('swimlane:create', { name: 'Any' }, ''), LANES]],
  // Its sessions get the new settings.
  [two([card(), recordOf()]), [
    say('swimlane:update', { id: EXECUTING, model_override: 'haiku', name: 'Work' }, 'p'), ['tick', 10], say('swimlane:update', { id: EXECUTING, color: '#000' }), say('swimlane:update', { id: EXECUTING, name: 'Late' }, 'q'), say('swimlane:update', { id: 'gone', name: 'x' }, 'p'), LANES,
  ]],
  [two([card({ session_id: null, swimlane_id: TESTS }), `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${TESTS}'`], { sessions: [], 'auto-spawn': { $after: 10 } }), [say('swimlane:update', { id: TESTS, auto_spawn: true }, 'p'), ['tick', 10]]],
  [two([card({ swimlane_id: CODE_REVIEW })]), [say('swimlane:delete', SHIP_IT, 'p'), say('swimlane:delete', TESTS), say('swimlane:delete', PLANNING, 'q'), say('swimlane:delete', 'gone'), say('swimlane:delete', TO_DO), say('swimlane:delete', CODE_REVIEW), LANES]],
  [two([], {}, { open: { id: 'p', path: null } }), [say('swimlane:delete', SHIP_IT)]],
  [two([]), [say('swimlane:reorder', [TO_DO, EXECUTING, PLANNING, CODE_REVIEW, TESTS, SHIP_IT, DONE], 'p'), say('swimlane:reorder', [], 'q'), say('swimlane:reorder', [PLANNING, TO_DO, EXECUTING, CODE_REVIEW, TESTS, SHIP_IT, DONE]), LANES]],
  // The column is saved, and what its sessions should get cannot be read.
  [two([card(), recordOf()], { profiles: { $throws: 'The board file cannot be read' } }), [say('swimlane:update', { id: EXECUTING, model_override: 'haiku' }), LANES]],
  // A listener that fails says so, after the write.
  [two([], { 'board-changed': { $throws: 'A listener failed' } }), [say('swimlane:create', { name: 'New' }), say('swimlane:delete', SHIP_IT), LANES]],
  [two([], {}, NONE), [say('swimlane:list'), say('swimlane:list', 'q'), say('swimlane:create', { name: 'x' }), say('swimlane:create', { name: 'x' }, 'p'), say('swimlane:update', { id: TO_DO, name: 'x' }), say('swimlane:delete', TESTS), say('swimlane:reorder', [])]],
];

const message = (name: string, more: object = {}) => ({ name, type: 'send_message', trigger: 'enter', enabled: true, config: { message: 'Go' }, final_line: null, text_match_source: 'agent', filter: null, ...more });
const run = (runId: string, values: object = {}) => row('automation_runs', { id: runId, automation_id: 'a', automation_name: 'Go', type: 'send_message', task_id: 't', swimlane_id: EXECUTING, trigger: 'enter', status: 'succeeded', started_at: '2026-12-01T00:00:00.000Z', ...values });
const AUTOMATIONS: Array<[World, Call[]]> = [
  [two([]), [
    say('automation:list'), say('automation:replaceForColumn', EXECUTING, [message('Go'), message('Again', { enabled: false })], 'p'), say('automation:replaceForColumn', id(10), [message('Far')], 'q'), say('automation:replaceForColumn', TESTS, [message('Here')]),
    say('automation:replaceForColumn', TESTS, [], ''), say('automation:list'), say('automation:list', 'q'), say('automation:list', 'p'), say('automation:list', ''), say('automation:list', 'unknown'), say('automation:list', 'broken'), say('automation:replaceForColumn', EXECUTING, [message('x'), message('x')], 'p'),
  ]],
  // The project of the rows is not registered.
  [given([], {}, { sql: { p: [], q: [] } }), [say('automation:replaceForColumn', id(10), [message('Far')], 'q')]],
  [two([card()], { 'run-again': { $each: [{ ok: true, runId: 'r', automationName: 'Go', columnName: 'Executing', status: 'succeeded', detail: null }, { ok: false, error: 'It is gone.' }, { $throws: 'It broke' }] } }), [
    say('automation:runAgain', 'a', 't', 'q'), say('automation:runAgain', 'a', 't'), say('automation:runAgain', 'a', 't', 'p'), say('automation:runAgain', 'a', 't', ''),
  ]],
  [two([], {}, NONE), [say('automation:list'), say('automation:replaceForColumn', EXECUTING, []), say('automation:runsForTask', 't'), say('automation:runAgain', 'a', 't')]],
];
const RUNS: Array<[World, Call[]]> = [
  [two([card(), run('r'), run('later', { started_at: '2026-12-02T00:00:00.000Z', status: 'failed', detail: 'No' }), card({ session_id: null }, 'u'), run('other', { task_id: 'u' })]), [say('automation:runsForTask', 't'), say('automation:runsForTask', 't', 'p'), say('automation:runsForTask', 't', 'q'), say('automation:runsForTask', 'none')]],
];

const profile = (columns: object, more: object = {}) => ({ id: 'fast', name: 'Fast', columns, ...more });
const profiled = card({ profile_id: 'fast' });
const FILES: Array<[World, Call[]]> = [
  [two([], { exists: true, shortcuts: [{ id: 's', label: 'Open', command: 'code', extra: 1 }], 'last-warnings': ['A column has no name'] }), [
    say('boardConfig:exists'), now('exists', false), say('boardConfig:exists'), say('boardConfig:export'), say('boardConfig:getLastWarnings', 'p'), say('boardConfig:getShortcuts'),
    say('boardConfig:setShortcuts', [{ label: 'Open', command: 'code', icon: 'code' }], 'team'), say('boardConfig:setShortcuts', [], 'local'), say('boardConfig:setDefaultBaseBranch', 'dev'),
    say('boardConfig:setStopScript', 'q', 'npm stop'), say('boardConfig:setStopScript', 'p', null), say('boardConfig:setStopScript', 'gone', 'x'),
    ...['set-shortcuts', 'set-branch', 'set-stop-script'].map((name) => now(name, { $throws: 'The board file cannot be read' })), say('boardConfig:setShortcuts', [], 'team'), say('boardConfig:setDefaultBaseBranch', 'dev'), say('boardConfig:setStopScript', 'p', 'x'),
  ]],
  [two([], { 'apply-file': { $each: [['A column has no name'], [], { $throws: 'It broke' }] } }), [say('boardConfig:apply', 'q'), say('boardConfig:apply', 'p'), say('boardConfig:apply', 'p'), say('boardConfig:apply', 'gone')]],
  // Profiles reach the sessions of the open board only.
  [two([profiled, recordOf()], { profiles: { $by: { null: [profile({})], '/q': [profile({}, { more: 1 })] } } }), [
    say('boardConfig:getBoardProfiles'), say('boardConfig:getBoardProfiles', 'q'), say('boardConfig:getBoardProfiles', 'p'), say('boardConfig:getBoardProfiles', ''), say('boardConfig:getBoardProfiles', 'gone'),
    say('boardConfig:setBoardProfiles', [profile({ [EXECUTING]: { modelOverride: 'haiku' } })], 'q'), say('boardConfig:setBoardProfiles', [], 'gone'), say('boardConfig:setBoardProfiles', [profile({ [EXECUTING]: { modelOverride: 'haiku' } }, { more: 1 })], 'p'), ['tick', 10], say('boardConfig:setBoardProfiles', []),
  ]],
  // Somebody broke a part of the file. A task still finds its profile by the id.
  ...[
    { id: 'fast', columns: { [EXECUTING]: { modelOverride: 'haiku' }, [TESTS]: 'broken' } }, { id: 'fast', name: 'Fast' },
    profile({ [EXECUTING]: { modelOverride: 'haiku', autoSpawn: 'yes' } }, { description: 7 }),
  ].map((broken): [World, Call[]] => [two([profiled, recordOf()], { profiles: [broken] }), [say('boardConfig:setBoardProfiles', [profile({ [EXECUTING]: { modelOverride: 'sonnet' } })]), ['tick', 10], say('boardConfig:setBoardProfiles', [broken]), ['tick', 10]]]),
  [two([profiled], { 'set-profiles': { $throws: 'The board file cannot be read' } }), [say('boardConfig:setBoardProfiles', [], 'q'), say('boardConfig:setBoardProfiles', [])]],
  [two([], {}, { projects: [{ ...OTHER, path: '' }] }), [say('boardConfig:getBoardProfiles', 'q'), say('boardConfig:setBoardProfiles', [], 'q')]],
  [two([], {}, NONE), [say('boardConfig:getBoardProfiles'), say('boardConfig:setBoardProfiles', [], 'p'), say('boardConfig:setBoardProfiles', [])]],
];

const prompt = (more: object = {}) => ({ id: 'mine', name: 'Mine', body: 'Do it', icon: 'star', ...more });
const own = (promptId: string, name: string) => ({ id: promptId, name, message: 'Go' });
const change = (value: unknown, path: unknown = '/p'): Call => say('boardConfig:applyPromptChange', path, value);
const PROMPTS: Array<[World, Call[]]> = [
  [two([], { 'prompt-entries': { team: [own('a', 'A'), 'broken'], local: [own('b', 'B')] } }), [
    say('boardConfig:getPrompts', '/q'), say('boardConfig:getPrompts', '/gone'), say('boardConfig:getPrompts', null), say('boardConfig:getPrompts', 7),
    change({ kind: 'create', prompt: prompt(), scope: 'team' }), change({ kind: 'create', prompt: prompt(), scope: 'personal' }, '/q'), change({ kind: 'update', prompt: prompt({ id: 'a' }), scope: 'personal' }), change({ kind: 'delete', id: 'b' }),
    change({ kind: 'create', prompt: prompt({ name: 'a' }), scope: 'team' }), change({ kind: 'delete', id: 'gone' }), change({ kind: 'create', prompt: prompt({ name: '' }), scope: 'team' }), change({ kind: 'update', prompt: prompt({ id: 'a', name: 'A', body: 'Go', icon: '' }) }),
    change({ kind: 'delete', id: 'a' }, '/gone'), change({ kind: 'delete' }), change(null), change({ kind: 'other' }), change({ kind: 'add-starter', starterId: 'none' }),
  ]],
  [two([], { 'set-prompts': { $throws: 'The board file cannot be read' } }), [change({ kind: 'create', prompt: prompt(), scope: 'team' })]],
];

const onLinux = (lists: Array<[World, Call[]]>) => ({ ...scenarios(app, lists), platform: 'linux' });

export default {
  'task-attachments': onLinux(ATTACHMENTS),
  'column-messages': onLinux(COLUMNS),
  'automation-messages': onLinux([...AUTOMATIONS, ...RUNS]),
  'board-file-messages': onLinux(FILES),
  'prompt-messages': onLinux(PROMPTS),
};

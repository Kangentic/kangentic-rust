// What a board keeps besides its tasks: imported issues, issue links, the backlog, columns and their automations.
import type Database from 'better-sqlite3';
import { columnNameKey } from '../../../../../../src/main/automations/move-target';
import { AutomationRepository, isWholeMaxRuns, normalizeCondition, normalizeFinalLine, normalizeMaxRuns, renameAutomationColumnReferences } from '../../../../../../src/main/db/repositories/automation-repository';
import { BacklogRepository } from '../../../../../../src/main/db/repositories/backlog-repository';
import { IssueLinkRepository, parseIssueLinksColumn } from '../../../../../../src/main/db/repositories/issue-link-repository';
import { RemoteItemCacheRepository } from '../../../../../../src/main/db/repositories/remote-item-cache-repository';
import { SessionTypedMessageRepository, TYPED_MESSAGES_KEPT_PER_SESSION, typedMessageKey } from '../../../../../../src/main/db/repositories/session-typed-message-repository';
import { SwimlaneRepository, deleteSwimlaneRowWithReferences } from '../../../../../../src/main/db/repositories/swimlane-repository';
import { parseStringList } from '../../../../../../src/main/db/string-list';
import { type Call, DONE, EXECUTING, PLANNING, TESTS, TO_DO, id, noteReports, projectCalls, row, session, task, withMethods } from './harness';

/** In the order the app's type has its keys, which the port writes them in. */
const issue = (externalId: string, { updatedAt = '2026-12-02T00:00:00Z', fileAttachments, ...values }: { updatedAt?: string; fileAttachments?: object[]; [key: string]: unknown } = {}) => ({
  externalId, externalSource: 'github_issues', externalUrl: `https://github.com/dev/repo/issues/${externalId}`, title: `Issue ${externalId} é🚀`, body: 'Body', labels: ['bug'], assignee: null,
  state: 'open', stateCategory: 'open', ...values, createdAt: '2026-12-01T00:00:00Z', updatedAt, alreadyImported: true, attachmentCount: 0, ...(fileAttachments ? { fileAttachments } : {}),
});
const cached = (externalId: string, payload: string, values: object = {}) =>
  row('remote_item_cache', { external_source: 'github_issues', repository: 'dev/repo', external_id: externalId, remote_updated_at: externalId, state_category: 'open', payload, fetched_at: 't', ...values });
const REPOSITORY = ['github_issues', 'dev/repo'];

const github = (number: number, title: string | null = null, values: object = {}) =>
  ({ url: `https://github.com/dev/repo/issues/${number}`, tracker: 'github', issue_id: String(number), display_id: `#${number}`, repository: 'dev/repo', title, ...values });
const linkRow = (linkId: string, values: object) =>
  row('task_issue_links', { id: linkId, tracker: 'github', issue_id: '1', display_id: '#1', url: `https://github.com/dev/repo/issues/${linkId}`, created_at: linkId, ...values });

/** The same issue to the original: only the project in the address differs. */
const azure = (project: string) => ({ url: `https://dev.azure.com/org/${project}/_workitems/edit/5`, tracker: 'azuredevops', issue_id: '5', display_id: '#5', repository: 'org', title: null });

const backlogItem = (itemId: string, position: number, values: object = {}) =>
  row('backlog_tasks', { id: itemId, title: itemId, description: '', priority: 0, labels: '[]', position, created_at: 't', updated_at: 't', ...values });

const automation = (name: string, values: object = {}) => ({ name, type: 'send_message', trigger: 'enter', enabled: true, config: { message: 'Go é🚀' }, final_line: null, text_match_source: 'agent', filter: null, ...values });
const filter = (withPriorities: number[], values: object = {}) => ({ priorities: { with: withPriorities, without: [] }, labels: { with: [], without: [] }, ...values });
const automationRow = (automationId: string, values: object = {}) =>
  row('column_automations', { id: automationId, swimlane_id: PLANNING, name: automationId, type: 'send_message', trigger: 'enter', position: 0, config_json: '{}', created_at: 't', updated_at: 't', ...values });

const everySetting = {
  description: 'What it is for', color: '#112233', icon: 'rocket', permission_mode: 'plan', auto_spawn: false, auto_command: '/go', auto_command_mode: 'deferred', first_message_enabled: false,
  first_message: ' Do {{title}} ', first_message_filter: filter([2, 1, 2], { labels: { with: ['a'], without: ['b'] } }), first_message_condition: ' It is ready ', plan_exit_target_id: EXECUTING, plan_approval: 'automatic',
  agent_override: 'codex', model_override: 'gpt', effort_override: 'high', handoff_context: true, session_target: 'isolated', session_spawn_strategy: 'always_new', max_agents: 3, is_archived: true,
};
const everySettingEmpty = {
  description: null, icon: null, permission_mode: null, auto_command: null, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, agent_override: null, model_override: null,
  effort_override: null, max_agents: null,
};
/** Empty text and 0, which the original stores as they are and reads as none. */
const everySettingBlank = { auto_command: '', plan_exit_target_id: '', agent_override: '', model_override: '', effort_override: '', max_agents: 0 };

const issueLinks = (db: Database.Database) => withMethods(new IssueLinkRepository(db), {
  listUntitled: (repository, limit, skip) => repository.listUntitled(limit as number, skip ? new Set(skip as string[]) : undefined),
});
const backlog = (db: Database.Database) => withMethods(new BacklogRepository(db), {
  create: (repository, input, gitlab) => repository.create(input as never, gitlab ? { gitlab: new Set(gitlab as string[]) } : undefined),
});
const automations = (db: Database.Database, asked: unknown[]) => {
  noteReports(asked);
  return withMethods(new AutomationRepository(db), {
    renameColumn: (_, oldName, newName) => renameAutomationColumnReferences(db, oldName as string, newName as string),
  });
};
const swimlanes = (db: Database.Database) => withMethods(new SwimlaneRepository(db), { deleteRow: (_, laneId) => deleteSwimlaneRowWithReferences(db, laneId as string) });

const labelled: Call = ['sql',
  backlogItem('b-1', 0, { labels: '["one","two","one"]', priority: 1 }), backlogItem('b-2', 1, { labels: '["two"]', priority: 2 }), backlogItem('b-3', 2, { labels: 'broken', priority: 3 }), backlogItem('b-4', 3, { labels: '["three","two"]', priority: 9 })];

export default {
  'remote-item-cache': projectCalls((db) => new RemoteItemCacheRepository(db), [
    [
      ['getForSource', ...REPOSITORY], ['getOldestFetchedAt', ...REPOSITORY], ['getWatermark', ...REPOSITORY], ['count', ...REPOSITORY], ['upsertMany', ...REPOSITORY, [], 'f-0'], ['pruneMissing', ...REPOSITORY, ['1']],
      ['upsertMany', ...REPOSITORY, [issue('1'), issue('2', { updatedAt: '2026-12-03T02:00:00+02:00', state: 'closed', stateCategory: 'closed', workItemType: 'Bug', displayId: '#2', priority: 'High', dueDate: '2026-12-31', stateOrder: 2, fileAttachments: [{ url: 'https://example.com/a.png', filename: 'a.png', sizeBytes: 5 }] }), issue('1', { title: 'Again' })], 'f-2'],
      ['upsertMany', ...REPOSITORY, [issue('2', { updatedAt: 'some time' }), issue('3', { updatedAt: '2026-12-04' })], 'f-1'], ['upsertMany', 'github_projects', 'dev/repo', [issue('1')], 'f-9'],
      ['getForSource', ...REPOSITORY], ['getOldestFetchedAt', ...REPOSITORY], ['getWatermark', ...REPOSITORY], ['count', ...REPOSITORY],
      ['pruneMissing', ...REPOSITORY, ['1', '2', '3', 'other']], ['pruneMissing', ...REPOSITORY, ['2']], ['clear', ...REPOSITORY], ['count', 'github_projects', 'dev/repo'],
    ],
    // What an earlier version stored.
    [
      ['sql', cached('1', 'broken'), cached('2', 'null'), cached('3', '[]'), cached('4', '{"externalId":4,"stateCategory":"open"}'), cached('5', '{"externalId":"5"}'), cached('6', '{"externalId":"6","stateCategory":"other"}'),
        cached('7', '{"stateCategory":"closed","externalId":"7","more":{"b":1,"a":[1.5]}}'), cached('8', JSON.stringify(issue('8'))),
        // Text cut in the middle of an emoji.
        cached('9', JSON.stringify(issue('9', { title: 'cut \ud83d' })))],
      ['getForSource', ...REPOSITORY], ['count', ...REPOSITORY],
    ],
    // A write that fails halfway changes nothing.
    [
      ['upsertMany', ...REPOSITORY, [issue('1'), issue('2')], 'f-1'],
      ['sql', "CREATE TRIGGER no_new BEFORE INSERT ON remote_item_cache WHEN NEW.external_id = '4' BEGIN SELECT RAISE(ABORT, 'no'); END", "CREATE TRIGGER no_delete BEFORE DELETE ON remote_item_cache WHEN OLD.external_id = '2' BEGIN SELECT RAISE(ABORT, 'no'); END"],
      ['upsertMany', ...REPOSITORY, [issue('3'), issue('4')], 'f-2'], ['pruneMissing', ...REPOSITORY, []], ['count', ...REPOSITORY],
    ],
  ]),

  'session-typed-messages': projectCalls((db) => new SessionTypedMessageRepository(db), [
    [
      ['sql', task('a'), session('s-1', 'a'), session('s-2', 'a')], ['keysForSession', 's-1'], ['keysForSessions', []],
      ['record', 's-1', 'Hello  é🚀\n there'], ['record', 's-1', ' \n\t'], ['record', 'gone', 'Hello'], ['record', 's-1', 'Hello é🚀 there'], ['record', 's-2', 'Other'],
      ['keysForSession', 's-1'], ['keysForSessions', ['s-1', 's-2', 's-1']], ['keysForSessions', ['s-1', 'gone']],
    ],
    [
      ['sql', task('a'), session('s-1', 'a'), session('s-2', 'a'), ...Array.from({ length: 51 }, (_, index) => row('session_typed_messages', { id: `m-${index}`, session_id: 's-1', text_hash: `h-${index}`, created_at: index === 50 ? '2026-12-01' : '2026-12-02' })),
        row('session_typed_messages', { id: 'other', session_id: 's-2', text_hash: 'h', created_at: '2020' })],
      ['record', 's-1', 'Next'],
    ],
  ]),
  'typed-message-key': { call: typedMessageKey, inputs: ['', ' \n', 'a', 'A', '\u001b[1mBold\u001b[0m  text', '"quoted" é🚀', 'x'.repeat(5000)].map((text) => [text]) },
  'typed-messages-kept': { call: () => TYPED_MESSAGES_KEPT_PER_SESSION, inputs: [[]] },

  'issue-links': projectCalls(issueLinks, [
    [
      ['list', { taskId: 'a' }], ['add', { taskId: 'a' }, []], ['add', { taskId: 'a' }, [github(1), github(2, 'Two é🚀'), github(1, 'Once more'), github(1, null, { url: 'https://github.com/Dev/Repo/issues/1/' })]],
      ['at', '2026-12-24T00:00:00.000Z'], ['add', { taskId: 'a' }, [github(2), github(3, null, { repository: null })]], ['add', { backlogTaskId: 'a' }, [github(1), github(4)]],
      ['list', { taskId: 'a' }], ['list', { backlogTaskId: 'a' }], ['listUntitled', 10], ['listUntitled', 1], ['listUntitled', 0], ['listUntitled', 10, [github(4).url, github(3).url]],
      ['setTitle', github(1).url, 'One'], ['setTitle', github(1).url, 'Again'], ['setTitle', github(4).url, 'Four'],
      ['remove', { taskId: 'a' }, [github(2).url, 'gone']], ['apply', { taskId: 'a' }, {}], ['apply', { taskId: 'a' }, { add: [], remove: [] }], ['apply', { taskId: 'a' }, { add: [github(3)] }],
      ['apply', { taskId: 'a' }, { add: [github(5)], remove: ['gone'] }], ['apply', { taskId: 'a' }, { remove: [github(5).url] }],
      ['move', { backlogTaskId: 'a' }, { taskId: 'a' }], ['move', { backlogTaskId: 'a' }, { taskId: 'a' }], ['move', { taskId: 'a' }, { backlogTaskId: 'b' }], ['deleteAll', { taskId: 'a' }], ['deleteAll', { backlogTaskId: 'b' }],
    ],
    // Links in the order of their place, and one of a tracker from a later version.
    [
      ['sql', linkRow('1', { task_id: 'a', position: 2 }), linkRow('2', { task_id: 'a', position: 1 }), linkRow('3', { task_id: 'a', position: 1.5 }), linkRow('4', { task_id: 'a', position: 0, tracker: 'later' }), linkRow('5', { task_id: 'b', url: 'https://github.com/dev/repo/issues/1' })],
      ['list', { taskId: 'a' }], ['listUntitled', 3], ['setTitle', 'https://github.com/dev/repo/issues/1', 'One'], ['add', { taskId: 'a' }, [github(4)]], ['add', { taskId: 'a' }, [github(9)]], ['move', { taskId: 'a' }, { taskId: 'c' }],
    ],
    // One issue under two addresses, two links at one place, and an owner with only links of a later version.
    [
      ['add', { taskId: 'a' }, [azure('One'), azure('Two')]], ['add', { taskId: 'a' }, [azure('Three')]],
      ['sql', linkRow('late', { task_id: 'b', position: 0, created_at: '2' }), linkRow('early', { task_id: 'b', position: 0, created_at: '1' }), linkRow('x', { task_id: 'd', tracker: 'later' })],
      ['list', { taskId: 'b' }], ['move', { taskId: 'd' }, { taskId: 'e' }],
    ],
  ]),
  'parse-issue-links-column': {
    call: parseIssueLinksColumn,
    inputs: [null, '', '[]', 'broken', '{}', 'null', JSON.stringify([github(1), github(2, 'Two')]), JSON.stringify([null, 1, 'x', [], {}, github(1, null, { tracker: 'later' }), github(1, null, { tracker: 5 }), github(1, null, { issue_id: 5 }), github(1, null, { url: null }),
      github(1, null, { display_id: null }), github(1, null, { repository: 5 }), github(1, null, { repository: undefined }), { ...github(1), title: 5 }, { ...github(1), title: undefined }, github(3)]), JSON.stringify([github(1, 'cut \ud83d')])].map((text) => [text]),
  },

  backlog: projectCalls(backlog, [
    [
      ['list'], ['getById', 'gone'], ['create', { title: 'One' }], ['at', '2026-12-24T00:00:00.000Z'],
      ['create', { title: 'Two é🚀', description: 'D', priority: 2, labels: ['a', 'a'], assignee: 'dev', dueDate: '2026-12-31', itemType: 'Bug', externalId: '7', externalSource: 'github_issues', externalUrl: github(7).url, externalRepository: 'dev/repo', syncStatus: 'synced', externalMetadata: { z: 1.5, a: ['é'], 2: null, 1: true } }],
      ['create', { title: 'Given', externalUrl: github(7).url, issueLinks: [github(8), github(9)], externalMetadata: {} }], ['create', { title: 'None', externalUrl: github(7).url, issueLinks: [] }],
      ['create', { title: 'No issue', externalUrl: 'https://example.com/7' }], ['create', { title: 'Empty', externalUrl: '' }],
      ['create', { title: 'Own server', externalUrl: 'https://git.example.com/dev/repo/-/issues/3' }, ['https://git.example.com']], ['create', { title: 'Unknown server', externalUrl: 'https://git.example.com/dev/repo/-/issues/3' }],
      ['list'], ['getById', id(9)], ['listIssueLinks', id(9)], ['listIssueLinks', 'gone'],
      ['at', '2026-12-25T00:00:00.000Z'], ['update', { id: id(9) }], ['update', { id: id(9), title: '', description: '', priority: 0, labels: [] }], ['update', { id: id(9), title: 'New', labels: ['b'] }], ['update', { id: 'gone' }],
      ['delete', id(9)], ['delete', 'gone'],
    ],
    [
      labelled, ['list'], ['reorder', ['b-3', 'gone', 'b-1']], ['reorder', ['b-1', 'b-2'], 'b-2'], ['reorder', ['b-1'], 'b-2'], ['reorder', [], ''],
      ['sql', linkRow('1', { backlog_task_id: 'b-1' }), linkRow('2', { backlog_task_id: 'b-2' }), 'UPDATE backlog_tasks SET position = 10 WHERE id = \'b-4\''], ['bulkDelete', []], ['bulkDelete', ['b-1', 'gone']],
    ],
    [
      labelled, ['sql', backlogItem('b-5', 4, { labels: JSON.stringify(['keep', 'cut \ud83d']), external_metadata: JSON.stringify({ note: 'cut \ud83d' }) })], ['getById', 'b-5'], ['sql', "DELETE FROM backlog_tasks WHERE id = 'b-5'"],
      ['renameLabel', 'two', 'three'], ['renameLabel', 'gone', 'x'], ['renameLabel', 'one', 'new'], ['deleteLabel', 'three'], ['deleteLabel', 'three'],
      ['remapPriorities', { 1: 2, 2: 1, 3: 3 }], ['remapPriorities', {}],
    ],
    [
      ['sql', backlogItem('b-1', 0, { external_source: 's', external_id: '1', external_repository: 'r' }), backlogItem('b-2', 1, { external_source: 's', external_id: '2' }), backlogItem('b-3', 2, { external_source: 'x', external_id: '3', external_metadata: 'broken' }),
        task('t-1', { external_source: 's', external_id: '1', external_repository: 'q' }), task('t-2', { external_source: 's', external_id: '4', external_repository: 'q' })],
      ['findByExternalIds', 's', []], ['findByExternalIds', 's', ['4', '3', '2', '1']], ['findByExternalIds', 's', ['1', '2', '4'], 'r'], ['findByExternalIds', 's', ['1', '2', '4'], null],
      ['findByExternalIds', 's', [...Array.from({ length: 400 }, (_, index) => `none-${index}`), '1', '2']], ['getById', 'b-3'],
    ],
    [
      ['createFromTask', 'Plain', 'D'], ['createFromTask', 'Linked', 'D', 3, ['a'], { externalId: '7', externalSource: 'github_issues', externalUrl: github(7).url, externalRepository: 'dev/repo' }],
      ['createFromTask', 'Given', 'D', 0, [], { externalId: null, externalSource: null, externalUrl: null }, [github(1)]], ['createFromTask', 'None', 'D', 0, [], { externalId: '7', externalSource: 'github_issues', externalUrl: github(7).url }, []],
    ],
    // Many at once, whose places have gaps and are not in the order of the rows.
    [
      ['sql', ...Array.from({ length: 300 }, (_, index) => backlogItem(`m-${index}`, ((index * 7) % 300) * 2))],
      ['bulkDelete', Array.from({ length: 290 }, (_, index) => `m-${index}`)], ['list'],
    ],
  ]),

  automations: projectCalls(automations, [
    [
      ['listAll'], ['listForColumn', PLANNING], ['getById', 'gone'],
      ['replaceForColumn', PLANNING, [
        automation('First'), automation('Second', { trigger: 'exit', enabled: false, config: {} }),
        automation('Third', { trigger: 'turn_end', condition: ' The tests pass ', final_line: ' DONE\n\nnow ', text_match_source: 'user', filter: filter([3, 1, 3], { labels: { with: [' a '], without: ['b', 'b'] } }), max_runs: 2.9 }),
        automation('Fourth', { condition: ' ', final_line: 'x', text_match_source: 'user', filter: filter([]), max_runs: 0.5 }), automation('Fifth', { id: 'mine', trigger: 'turn_end', condition: null, max_runs: null }),
      ]],
      ['listAll'], ['getForTrigger', PLANNING, 'turn_end'], ['getForTrigger', PLANNING, 'exit'], ['getForTrigger', PLANNING, 'enter'], ['getById', 'mine'],
      // A row keeps its id by its name, its type and its trigger.
      ['at', '2026-12-24T00:00:00.000Z'],
      ['replaceForColumn', PLANNING, [automation('FIRST'), automation('Second'), automation('Third', { type: 'webhook', trigger: 'turn_end' }), automation('fifth', { trigger: 'turn_end' })]],
      ['replaceForColumn', PLANNING, [automation('First again', { id: id(8) }), automation('First')]], ['replaceForColumn', PLANNING, [automation('Same'), automation('SAME')]],
      ['replaceForColumn', PLANNING, [automation('É', { type: 'run_script', config: { script: 'npm test', timeoutMinutes: 2, workingDir: 'worktree' } }), automation('é', { type: 'webhook', config: { url: 'https://example.com', method: 'POST', body: '{}', headers: { b: '1', a: '2' } } })]],
      ['replaceForColumn', PLANNING, [automation('Later', { config: { message: 'Hi', laterKey: { deep: [1, null] } } })]],
      // Only A to Z are the same in either case.
      ['replaceForColumn', PLANNING, [automation('É'), automation('Zed')]], ['replaceForColumn', PLANNING, [automation('é'), automation('zED')]],
      // One old row for two new ones, and a list that fails after the old rows are gone.
      ['replaceForColumn', PLANNING, [automation('Same')]], ['replaceForColumn', PLANNING, [automation('Same'), automation('SAME')]],
      ['replaceForColumn', PLANNING, [automation('One', { id: 'x' }), automation('Two', { id: 'x' })]], ['listAll'],
      ['replaceForColumn', PLANNING, []], ['replaceForColumn', 'gone', [automation('First')]], ['replaceForColumn', 'gone', []],
    ],
    [
      ['sql',
        automationRow('a-1', { trigger: 'later' }), automationRow('a-2', { config_json: 'broken' }), automationRow('a-3', { config_json: 'null' }), automationRow('a-4', { config_json: '5', enabled: 2 }), automationRow('a-5', { type: 'later', condition: ' x ', max_runs: 2.5 }),
        automationRow('a-6', { trigger: 'turn_end', final_line: 'DONE', text_match_source: 'later' }), automationRow('a-7', { trigger: 'turn_end', text_match_source: 'user' }), automationRow('a-8', { final_line: 'DONE', text_match_source: 'user', max_runs: 0 }),
        automationRow('a-9', { trigger: 'turn_end', final_line: 'DONE', text_match_source: 'agent', filter_json: 'broken' }), automationRow('b-1', { trigger: 'turn_end', final_line: ' \n ', condition: '' }),
        automationRow('b-2', { type: 'webhook', position: 9, config_json: '{"headers":{"b":"1","a":"é"},"timeoutMinutes":2.5,"method":"PATCH","url":"https://example.com"}' }), automationRow('b-3', { config_json: JSON.stringify({ message: 'cut \ud83d' }) })],
      ['listForColumn', PLANNING], ['getById', 'a-1'], ['getById', 'a-2'], ['getForTrigger', PLANNING, 'enter'], ['deleteForColumn', PLANNING], ['deleteForColumn', PLANNING],
    ],
    [
      ['sql', automationRow('a-1', { filter_json: JSON.stringify(filter([1, 2])) }), automationRow('a-2', { filter_json: JSON.stringify(filter([5], { labels: { with: ['a'], without: [] } })) }), automationRow('a-3', { filter_json: 'broken' }), automationRow('a-4')],
      ['remapFilterPriorities', { 1: 1, 2: 2, 5: 5 }], ['remapFilterPriorities', { 1: 2, 2: 1, 5: 0 }], ['remapFilterPriorities', { 0: 0 }],
    ],
    [
      ['sql', automationRow('a-1', { type: 'move_to_column', config_json: '{"more":1,"targetColumn":" code REVIEW "}' }), automationRow('a-2', { type: 'move_to_column', config_json: 'broken' }), automationRow('a-3', { type: 'move_to_column' }),
        automationRow('a-4', { type: 'move_to_column', config_json: '{"targetColumn":5}' }), automationRow('a-5', { config_json: '{"targetColumn":"Code Review"}' }), automationRow('a-6', { type: 'move_to_column', config_json: '{"targetColumn":"Tests"}' })],
      ['renameColumn', 'Code Review', 'Revue "é🚀"'], ['renameColumn', '5', 'Five'], ['renameColumn', 'gone', 'x'],
    ],
    // Two rows take each other's name in one save.
    [
      ['replaceForColumn', PLANNING, [automation('Left', { id: 'l' }), automation('Right', { id: 'r' })]], ['at', '2026-12-24T00:00:00.000Z'],
      ['replaceForColumn', PLANNING, [automation('Right', { id: 'l' }), automation('Left', { id: 'r' })]], ['listForColumn', PLANNING],
    ],
  ]),
  'column-name-key': { call: columnNameKey, inputs: [[' Code REVIEW\n'], ['\ufeffÉ\u00a0'], ['']] },
  'normalize-condition': { call: normalizeCondition, inputs: [[null], [''], [' \n'], [' a b ']] },
  'normalize-final-line': { call: normalizeFinalLine, inputs: [[null, 'turn_end'], ['a', 'enter'], ['a', 'exit'], [' a\n\nb ', 'turn_end'], [' ', 'turn_end']] },
  'is-whole-max-runs': { call: isWholeMaxRuns, inputs: [[1], [0], [1.5], [-1], [3]] },
  'normalize-max-runs': { call: normalizeMaxRuns, inputs: [[null], [0], [0.9], [1], [2.9], [-3]] },
  'parse-string-list': { call: parseStringList, inputs: [[null], [''], ['broken'], ['{}'], ['["a",1,null,"b",["c"]]'],
    // Half an emoji, a whole one, a \ before the letters, and halves the wrong way round.
    ['["keep","\\ud83d","\\ud83d\\ude00","\\\\ud83d","\\ude00\\ud83d x\\n\\u0041"]'], ['["\\ud83d"'], ['["\\ud83'], ['["\\']] },

  swimlanes: projectCalls(swimlanes, [
    [
      ['list'], ['getById', PLANNING], ['getById', 'gone'], ['create', { name: 'New é🚀' }], ['create', { name: 'Full', ...everySetting }],
      ['create', { name: 'Empty', ...everySettingEmpty, color: '', icon: '', description: '' }], ['create', { name: 'Placed', id: 'mine', is_ghost: true, role: 'done', position: 20 }], ['create', { name: 'Again', id: 'mine', position: 21 }],
      ['create', { name: 'Nowhere', plan_exit_target_id: 'gone', position: 22 }], ['create', { name: 'Default message', first_message: 'default' }], ['create', { name: 'Again, last', id: 'mine' }], ['create', { name: 'Blank', ...everySettingBlank }], ['list'],
      ['sql', "UPDATE swimlanes SET role = NULL WHERE role = 'done'"], ['create', { name: 'Last' }], ['sql', 'DELETE FROM swimlanes'], ['create', { name: 'Only' }],
    ],
    [
      ['update', { id: PLANNING }], ['update', { id: PLANNING, ...everySetting, position: 1.5, is_ghost: true }], ['update', { id: PLANNING, ...everySettingEmpty }], ['update', { id: 'gone', name: 'x' }],
      ['sql', automationRow('a-1', { type: 'move_to_column', config_json: '{"targetColumn":"planning"}' })], ['update', { id: PLANNING, name: 'Planning', color: '', icon: '' }], ['update', { id: PLANNING, name: 'Plan' }], ['update', { id: PLANNING, ...everySettingBlank }],
    ],
    // What an earlier or a later version stored.
    [
      ['sql', `UPDATE swimlanes SET role = 'later', description = '', icon = '', permission_mode = 'later', auto_command = '', auto_command_mode = 'later', plan_approval = 'later', agent_override = '', model_override = '', effort_override = '', max_agents = 0,
        first_message = ' ', first_message_filter = 'broken', first_message_condition = ' ', plan_exit_target_id = '', session_target = 'later', session_spawn_strategy = 'later', is_archived = 2, is_ghost = 2, auto_spawn = 2, handoff_context = 2, first_message_enabled = 2 WHERE id = '${PLANNING}'`,
      `UPDATE swimlanes SET max_agents = 2.5, role = 'planning' WHERE id = '${EXECUTING}'`], ['getById', PLANNING], ['getById', EXECUTING],
    ],
    [
      ['reorder', [PLANNING, TO_DO]], ['reorder', []], ['reorder', [TO_DO, TESTS, 'gone', PLANNING]], ['delete', TO_DO], ['delete', DONE], ['delete', 'gone'],
      ['sql', task('t', { swimlane_id: PLANNING }), automationRow('a-1', { swimlane_id: EXECUTING }), row('actions', { id: 'act', name: 'A', type: 'webhook', created_at: 't' }), row('swimlane_transitions', { id: 'x', from_swimlane_id: '*', to_swimlane_id: EXECUTING, action_id: 'act', execution_order: 0 }),
        `UPDATE swimlanes SET plan_exit_target_id = '${EXECUTING}' WHERE id = '${PLANNING}'`],
      ['delete', PLANNING], ['delete', EXECUTING], ['deleteRow', PLANNING], ['deleteRow', TESTS],
      ['sql', "UPDATE swimlanes SET role = NULL WHERE role = 'todo'"], ['reorder', [TO_DO]], ['reorder', [DONE]],
    ],
    [
      ['setGhost', PLANNING, true], ['setGhost', TESTS, true], ['setGhost', EXECUTING, true], ['setGhost', EXECUTING, false], ['sql', task('t', { swimlane_id: PLANNING, archived_at: 'x' })], ['deleteEmptyGhosts'], ['deleteEmptyGhosts'],
      ['sql', `UPDATE swimlanes SET first_message_filter = '${JSON.stringify(filter([1, 2]))}' WHERE id = '${PLANNING}'`, `UPDATE swimlanes SET first_message_filter = 'broken' WHERE id = '${EXECUTING}'`],
      ['remapFirstMessageFilterPriorities', { 1: 4 }],
    ],
  ]),
};

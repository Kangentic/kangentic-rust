// A phone moves a task, starts and pauses its agent, writes to it, sends files and uses the tools of the board.
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { isBoardToolAllowedForVerb, isKnownMobileBoardTool } from '../../../../../../src/main/mobile-bridge/handlers/board-tool-allowlist';
import { uploadFolderName } from '../../../../../../src/main/mobile-bridge/uploads/upload-store';
import type { Session, Task } from '../../../../../../src/shared/types';
import type { World } from './app';
import { START_MS, runPhone, type Step } from './phone';
import { lane, project, session, task, terminal } from './rows';

type Script = [World, string[], Step[]];

const LANES = [lane('todo', 0, { role: 'todo' }), lane('doing', 1), lane('done', 2, { role: 'done' })];
const world = (more: World = {}): World => ({
  projects: [project('p1'), project('p2')], columns: { p1: LANES, p2: LANES }, tasks: { p1: [task('a'), task('b', { swimlane_id: 'todo' })] },
  sessions: [session('s1', 'a')], writable: ['s1'], ...more,
});
const now = (more: World): Step => ['now', more as object];
const GIVES: Step = ['gives', null];
const FAILS: Step = ['fails', 'other', 'it broke'];
const CERTAIN: Step = ['certain'];

/** The ids the uploads of a script get, from 1. */
const uploadId = (number: number): string => Buffer.from([...Array(15).fill(0), number]).toString('base64url');

const UPLOADS = 'upload-attachment';
const uploads = (payload: object): Step => ['asks', UPLOADS, payload];
const begins = (filename: string, sizeBytes: number, projectId = 'p1'): Step => uploads({ action: 'begin', projectId, filename, mediaType: 'text/plain', sizeBytes });
const piece = (number: number, offset: number, text: string): Step => uploads({ action: 'piece', uploadId: uploadId(number), offset, data: Buffer.from(text).toString('base64url') });
const finishes = (number: number): Step => uploads({ action: 'finish', uploadId: uploadId(number) });
const asksOf = (number: number): Step => uploads({ action: 'status', uploadId: uploadId(number) });
const pastes = (numbers: number[], sessionId = 's1'): Step => uploads({ action: 'paste', sessionId, uploadIds: numbers.map(uploadId) });
/** A whole file, the next one of the script. */
const sends = (number: number, filename: string, text: string, projectId = 'p1'): Step[] => [begins(filename, text.length, projectId), piece(number, 0, text), finishes(number)];

const SEND = 'send-user-message';
const says = (text: string, more: object = {}, sessionId = 's1'): Step => ['asks', SEND, { sessionId, text, ...more }];
const withFiles = (text: string, ...numbers: number[]): Step => says(text, { uploadIds: numbers.map(uploadId) });
const pane = session('s2', 'a', { shellFor: { kind: 'task', taskId: 'a' } as never });
const as = (more: Partial<Session>): Step => now({ sessions: [session('s1', 'a', more)] });
const STATUSES = ['queued', 'running', 'suspended', 'exited'] as const;

const messageCases: Script[] = [
  [world({ sessions: [session('s1', 'a'), pane], writable: ['s1', 's2'] }), [SEND], [says('Fix the tests'), says('Two\nlines'), says('x', {}, 's9'), says('x', {}, 's2'), says('no files', { uploadIds: undefined })]],
  [world({ terminalFails: true }), [SEND], [says('x')]],
  ...[{}, { sessionId: 's1' }, { sessionId: 's1', text: 'x', uploadIds: [] }, { sessionId: 's1', text: 'x', uploadIds: [''] }].map((payload): Script => [world(), [SEND], [['asks', SEND, payload]]]),
  // The terminal takes no input: the message is held for the task.
  [world({ writable: [] }), [SEND], STATUSES.flatMap((status) => [as({ status }), says('later')])],
  [world({ writable: [], holdRefusal: 'The task is in Done.' }), [SEND], STATUSES.flatMap((status) => [as({ status }), says('later')])],
  [world({ writable: [], sessions: [terminal('s1', 'one')] }), [SEND], [says('x'), as({ taskId: '' }), says('x'), as({ projectId: '' }), says('x'), as({ transient: false, status: 'suspended' }), says('x')]],
  [world({ writable: [], holdRefusal: 'gone' }), [SEND], [says('x')]],
  // The agent has not begun.
  [world({ starting: ['s1'] }), [SEND], [says('early'), now({ holdRefusal: 'The message is too long.' }), says('early'), as({ transient: true }), says('x'), as({ taskId: '' }), says('x'), as({ projectId: '' }), says('x')]],
  // With files.
  [
    world(), [SEND, UPLOADS],
    [...sends(1, 'my notes.txt', 'abc'), ...sends(2, 'photo one.png', 'def'), withFiles('Look at these', 1, 2), withFiles('', 2), withFiles('twice', 1, 1), withFiles('x', 9), begins('half file.txt', 4), withFiles('x', 1, 3), ...sends(4, 'other file.txt', 'x', 'p2'), withFiles('x', 4)],
  ],
  [world({ writable: [] }), [SEND, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), ...STATUSES.flatMap((status) => [as({ status }), withFiles('x', 1)]), as({ taskId: '', status: 'suspended' }), withFiles('x', 1)]],
  [world({ starting: ['s1'] }), [SEND, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), withFiles('x', 1)]],
  [world({ bracketed: { s1: false } }), [SEND, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), withFiles('x', 1), now({ bracketed: { s1: true } }), withFiles('x', 1), now({ asking: ['s1'] }), withFiles('x', 1), says('typed into the prompt')]],
  [world({ terminalFails: true }), [SEND, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), withFiles('x', 1)]],
  [world({ hostFails: 'no route to the host' }), [SEND, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), withFiles('x', 1)]],
];

const MOVE = 'move-task';
const moves = (targetSwimlaneId: string, more: object = {}): Step => ['asks', MOVE, { taskId: 'a', targetSwimlaneId, targetPosition: 0, projectId: 'p1', ...more }];
const board = (more: Partial<Task>): World => world({ tasks: { p1: [task('a', more), task('b', { swimlane_id: 'todo' })] } });
const TREE = '/work/p1/.kangentic/worktrees/a';
const inTree = (more: Partial<Task> = {}): Partial<Task> => ({ worktree_path: TREE, branch_name: 'a-branch', ...more });
const pending = (uncommittedFileCount: number, unpushedCommitCount: number) => ({ hasPendingChanges: true, uncommittedFileCount, unpushedCommitCount });
const CLEAN = { hasPendingChanges: false, uncommittedFileCount: 0, unpushedCommitCount: 0 };
const LINKED: Partial<Task> = { pr_number: 7, pr_state: 'merged', pr_url: 'https://example.test/pull/7', pr_head_sha: 'aaa', pr_head_local_sha: 'bbb' };

const moveCases: Script[] = [
  // The answer comes once the task is on its new place.
  [world(), [MOVE], [moves('doing'), CERTAIN, GIVES, moves('doing', { targetPosition: 1 }), CERTAIN, FAILS, moves('doing', { targetPosition: 5 }), GIVES, moves('doing', { projectId: 'p9' })]],
  // The cards of the column that are not archived count.
  [world({ tasks: { p1: [task('a'), ...['c', 'd', 'e'].map((id) => task(id, { swimlane_id: 'review' })), task('f', { swimlane_id: 'review', archived_at: '2026-01-02T03:04:05.678Z' })] } }), [MOVE], [2, 3, 4, 1.5].map((targetPosition) => moves('review', { targetPosition }))],
  // A column with no id is every column.
  ...[1, 2, 3].map((targetPosition): Script => [world(), [MOVE], [moves('', { targetPosition })]]),
  [world(), [MOVE], [moves('doing'), FAILS]],
  [world({ atOnce: 'ends' }), [MOVE], [moves('doing')]],
  [world({ atOnce: 'fails' }), [MOVE], [moves('doing')]],
  ...[{}, { taskId: 'a', targetSwimlaneId: 'doing', targetPosition: -1, projectId: 'p1' }].map((payload): Script => [world(), [MOVE], [['asks', MOVE, payload]]]),
  [world({ tasks: { p1: 'gone' } }), [MOVE], [moves('doing')]],
];

const looks = (target: string, more: Partial<Task>, answers: World['pending'], rest: World = {}): Script => [{ ...board(more), pending: answers, ...rest }, [MOVE], [moves(target)]];
const unsavedCases: Script[] = [
  ...[pending(1, 0), pending(2, 0), pending(0, 1), pending(1, 3), pending(0, 0), CLEAN].map((answer) => looks('done', inTree(), { [TREE]: answer })),
  // What git is told.
  looks('done', inTree({ ...LINKED, head_sha: 'ccc' }), { [TREE]: CLEAN }, { settings: { '/work/p1': { git: { autoCleanup: false } } as never } }),
  looks('done', inTree({ pr_head_sha: '', pr_head_local_sha: 'bbb', worktree_folder: 'a' }), { [TREE]: CLEAN }),
  looks('todo', inTree(LINKED), { [TREE]: pending(1, 1) }),
  // Without a worktree only To Do takes something: the branch.
  looks('todo', { ...LINKED, branch_name: 'kept', resolved_base_branch: 'release', base_branch: 'develop' }, { kept: pending(0, 2) }),
  looks('todo', { branch_name: 'kept', resolved_base_branch: '', base_branch: 'develop' }, { kept: pending(0, 2) }),
  looks('todo', { branch_name: 'kept' }, { kept: pending(0, 2) }, { baseBranches: { '/work/p1': 'trunk' } }),
  looks('todo', { branch_name: '', worktree_path: '' }, {}),
  looks('done', { branch_name: 'kept' }, {}),
  // Nothing to ask.
  looks('review', inTree(), {}, { columns: { p1: [...LANES, lane('review', 3)] } }),
  looks('nowhere', inTree(), {}),
  looks('done', inTree({ swimlane_id: 'done' }), {}),
  looks('done', inTree(), {}, { locked: ['a to done'] }),
  [{ ...board(inTree()), pending: { [TREE]: pending(1, 0) } }, [MOVE], [moves('done', { confirmUnsavedWork: true }), CERTAIN, moves('done', { confirmUnsavedWork: false }), moves('done', { taskId: 'z' })]],
  // Git that cannot say.
  looks('done', inTree(), { [TREE]: 'gone' }),
  [board(inTree()), [MOVE], [moves('done'), ['wait', 5900], ['wait', 200], ['gives', CLEAN]]],
  [board(inTree()), [MOVE], [moves('done'), ['wait', 3000], ['gives', CLEAN], ['wait', 5000]]],
];

const START = 'start-session';
const starts = (more: object = {}): Step => ['asks', START, { taskId: 'a', projectId: 'p1', ...more }];
const opens = starts({ trigger: 'open' });
const startCases: Script[] = [
  [world(), [START], [starts(), ['gives', 'starting'], GIVES, starts(), ['gives', 'live'], starts({ projectId: 'p9' })]],
  [world(), [START], [starts(), ['gives', 'starting'], FAILS]],
  [world(), [START], [starts(), FAILS]],
  [world(), [START], [opens, ['gives', 'not-eligible'], opens, ['gives', 'live'], opens, ['gives', 'starting'], FAILS]],
  [world(), [START], [opens, FAILS]],
  ...[{}, { taskId: 'a', projectId: 'p1', trigger: 'jump' }].map((payload): Script => [world(), [START], [['asks', START, payload]]]),
];

const PAUSE = 'pause-session';
const pauses = (more: object = {}): Step => ['asks', PAUSE, { taskId: 'a', projectId: 'p1', ...more }];
const pauseCases: Script[] = [
  [world(), [PAUSE], [pauses(), CERTAIN, ['gives', 'paused'], pauses(), CERTAIN, FAILS, pauses(), ['gives', 'declined'], pauses({ projectId: 'p9' })]],
  [world(), [PAUSE], [pauses(), ['gives', 'not-live']]],
  [world(), [PAUSE], [pauses(), FAILS]],
  [world({ atOnce: 'ends' }), [PAUSE], [pauses()]],
  [world({ atOnce: 'fails' }), [PAUSE], [pauses()]],
  [world(), [PAUSE], [['asks', PAUSE, { taskId: 'a' }]]],
];

const READ = 'board-tool-read';
const WRITE = 'board-tool-write';
const reads = (tool: unknown, params: unknown = {}): Step => ['asks', READ, { tool, params }];
const writes = (tool: string, params: unknown = {}): Step => ['asks', WRITE, { tool, params }];
const creates = (...numbers: number[]): Step => writes('create_task', { title: 'New', uploadIds: numbers.map(uploadId) });
const OPEN: World = { openProject: 'p1' };
const DONE = { success: true, data: { id: 'new' } };

const toolCases: Script[] = [
  [
    world({ ...OPEN, tools: { find_task: { success: true, data: { tasks: [1, 'two', null] } }, update_task: { success: true, message: 'Updated' }, delete_task: { success: true, data: null } } }), [READ, WRITE],
    [reads('find_task', { displayId: 4 }), reads('find_task', { project: 'p2' }), reads('find_task', { project: 'p9' }), reads('find_task', { project: 5 }), writes('update_task', { taskId: 'a', attachments: null, uploadIds: null }), writes('delete_task')],
  ],
  [world({ tools: { find_task: DONE } }), [READ], [reads('find_task'), reads('find_task', { project: '' }), now({ openProject: '' }), reads('find_task'), now(OPEN), reads('find_task', { project: '' })]],
  // Which tool for which verb.
  [world(OPEN), [READ, WRITE], [reads('create_task'), writes('find_task'), reads('query_db'), writes('move_task'), reads('nothing'), reads(''), reads('toString'), writes('create_task', []), reads('find_task', 'text'), reads('find_task', null)]],
  ...[{}, { tool: 5, params: {} }, { tool: 'find_task' }].map((payload): Script => [world(OPEN), [READ], [['asks', READ, payload]]]),
  // What a tool answers when it does not do it.
  ...[{ success: false, error: 'No such task', message: 'x' }, { success: false, message: 'Not now' }, { success: false }, { success: false, error: '' }, 'gone' as const].map(
    (answer): Script => [world({ ...OPEN, tools: { find_task: answer } }), [READ], [reads('find_task')]],
  ),
  // Files.
  [
    world({ ...OPEN, tools: { create_task: DONE, update_task: { success: false, error: 'No such task' } } }), [READ, WRITE, UPLOADS],
    [
      writes('create_task', { attachments: ['/etc/passwd'] }), writes('delete_task', { attachments: ['/etc/passwd'], uploadIds: [] }), writes('delete_task', { uploadIds: [uploadId(1)] }),
      ...[{}, 'x', [''], [5], [uploadId(1), null]].map((uploadIds) => writes('create_task', { uploadIds })), writes('create_task', { uploadIds: [] }),
      ...sends(1, 'my notes.txt', 'abc'), ...sends(2, 'photo.png', 'def'), writes('update_task', { uploadIds: [uploadId(1)] }), creates(1, 2), creates(1), asksOf(2),
      ...sends(3, 'other.txt', 'x', 'p2'), creates(3), begins('half.txt', 4), creates(4),
    ],
  ],
  // Another tool has the file, and lets go of it.
  [world(OPEN), [WRITE, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), creates(1), creates(1), ['gives', { success: false }], creates(1), ['gives', DONE], asksOf(1)]],
  [world(OPEN), [WRITE, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), ['deletes', `/work/p1/.kangentic/uploads/${uploadFolderName(START_MS, uploadId(1))}/my_notes.txt`], creates(1), creates(1)]],
  [world({ ...OPEN, tools: { create_task: 'gone' } }), [WRITE, UPLOADS], [...sends(1, 'my notes.txt', 'abc'), creates(1), now({ tools: { create_task: DONE } }), creates(1), asksOf(1)]],
];

const PUSH = 'register-push';
const PUSH_KEY = Buffer.from(Array.from({ length: 32 }, (_, index) => index * 8)).toString('base64url');
const registers = (more: object = {}): Step => ['asks', PUSH, { action: 'register', expoPushToken: 'ExponentPushToken[one]', pushKeyBase64: PUSH_KEY, ...more }];
const LIST: Step = ['registrations'];
const pushCases: Script[] = [
  [world(), [PUSH], [['wait', 1500], registers(), LIST, registers({ platform: 'ios', categories: ['input-required', 'permission'], acceptsClears: true }), LIST, registers({ categories: [], acceptsClears: false }), LIST, ['asks', PUSH, { action: 'unregister' }], LIST, ['asks', PUSH, { action: 'unregister' }]]],
  ...[{}, { action: 'register' }, { action: 'register', expoPushToken: 'ExponentPushToken[one]' }, { action: 'register', expoPushToken: 'ExponentPushToken[one]', pushKeyBase64: 'AAAA' }].map(
    (payload): Script => [world(), [PUSH], [['asks', PUSH, payload], LIST]],
  ),
];

const MEBIBYTE = 1024 * 1024;
const uploadCases: Script[] = [
  // A file from its begin to its paste.
  [
    world(), [UPLOADS],
    [
      begins('my notes.txt', 6), asksOf(1), finishes(1), piece(1, 0, 'abc'), piece(1, 0, 'abc'), piece(1, 5, 'f'), piece(1, 3, 'defg'), asksOf(1), pastes([1]), piece(1, 3, 'def'), finishes(1), finishes(1),
      piece(1, 6, 'x'), asksOf(1), pastes([1]), begins('photo one.png', 0), finishes(2), pastes([1, 2]),
    ],
  ],
  [world(), [UPLOADS], [begins('a.txt', 1, 'p9'), begins('a.txt', 10 * MEBIBYTE + 1), ...Array.from({ length: 11 }, () => begins('a.txt', 1))]],
  [world(), [UPLOADS], [asksOf(9), piece(9, 0, 'x'), finishes(9), uploads({ action: 'discard', uploadId: uploadId(9) }), begins('a.txt', 1), uploads({ action: 'discard', uploadId: uploadId(1) }), asksOf(1), pastes([1])]],
  [world(), [UPLOADS], [begins('large.bin', 300_000), uploads({ action: 'piece', uploadId: uploadId(1), offset: 0, data: Buffer.alloc(262_145).toString('base64url') }), uploads({ action: 'piece', uploadId: uploadId(1), offset: 0, data: 'a+b' }), asksOf(1)]],
  ...[{}, { action: 'jump' }, { action: 'begin', projectId: 'p1', filename: 'a', mediaType: 'x/y', sizeBytes: -1 }].map(
    (payload): Script => [world(), [UPLOADS], [uploads(payload)]],
  ),
  // Where a paste may go.
  [
    world({ sessions: [session('s1', 'a'), pane], writable: ['s1', 's2'] }), [UPLOADS],
    [
      ...sends(1, 'my notes.txt', 'abc'), pastes([1], 's9'), pastes([1], 's2'), pastes([1, 9]), now({ asking: ['s1'] }), pastes([1]), now({ asking: [], bracketed: { s1: false } }), pastes([1]),
      now({ starting: ['s1'] }), pastes([1]), now({ writable: [] }), pastes([1]), as({ status: 'suspended' }), pastes([1]),
    ],
  ],
  [world({ terminalFails: true }), [UPLOADS], [...sends(1, 'my notes.txt', 'abc'), pastes([1])]],
  [world({ hostFails: 'no route to the host' }), [UPLOADS], [...sends(1, 'my notes.txt', 'abc'), pastes([1])]],
];

const FILES = { '/work/p1/readme.md': 'x', '/work/p2/readme.md': 'x' };
const NAMES = [...Object.keys(commandHandlers), 'nothing', ''];

export default {
  'send-user-message': { call: runPhone, platform: 'linux', files: FILES, inputs: messageCases },
  'move-task': { call: runPhone, inputs: moveCases },
  'move-unsaved-work': { call: runPhone, inputs: unsavedCases },
  'start-session': { call: runPhone, inputs: startCases },
  'pause-session': { call: runPhone, inputs: pauseCases },
  'board-tool': { call: runPhone, files: FILES, inputs: toolCases },
  'register-push': { call: runPhone, files: FILES, inputs: pushCases },
  'upload-attachment': { call: runPhone, platform: 'linux', files: FILES, inputs: uploadCases },
  'board-tool-allowlist': {
    call: (tool: string) => ({ known: isKnownMobileBoardTool(tool), read: isBoardToolAllowedForVerb(tool, READ), write: isBoardToolAllowedForVerb(tool, WRITE) }),
    inputs: NAMES.map((name) => [name]),
  },
};

// Records what the desktop at d1b1d8652 does for a phone that reads a project with several boards, and for one that reads the
// conversation of a Command Terminal. Both boards have columns of the same names. For a project with one board it answers as 0.74.0 does, which the recordings beside this folder hold.
import type { Session, SessionEvent, Swimlane, Task } from '../../../../../../src/shared/types';
import type { Board, World } from '../record/app';
import { runPhone, type Step } from '../record/phone';
import { archived, lane, project, session, task, terminal, waiting, workflow, workflowSummary } from '../record/rows';

type Script = [World, string[], Step[]];

const AT = '2026-01-02T03:04:05.678Z';
const board = (id: string, position: number, name: string | null): Board => ({ id, name, position, is_home: id === 'home', created_at: AT });
const on = (id: string, prefix: string, more: Partial<Swimlane> = {}): Swimlane[] => [
  lane(`${prefix}todo`, 0, { name: 'To Do', role: 'todo', board_id: id, ...more } as never), lane(`${prefix}doing`, 1, { name: 'Doing', board_id: id, ...more } as never),
  lane(`${prefix}review`, 2, { name: 'Review', board_id: id, ...more } as never), lane(`${prefix}done`, 3, { name: 'Done', role: 'done', board_id: id, ...more } as never),
];
const HOME = on('home', '');
const BUGS = on('bugs', 'b-');
const IDEAS = on('ideas', 'i-');
const TWO = [board('home', 0, null), board('bugs', 1, 'Bugfix')];
const world = (more: World = {}): World => ({
  projects: [project('p1')], boards: { p1: TWO }, columns: { p1: [...HOME, ...BUGS] },
  tasks: { p1: [task('a'), task('b', { swimlane_id: 'b-doing' }), task('c', { swimlane_id: 'b-todo' }), task('d', { swimlane_id: 'nowhere' })] }, ...more,
});

const BOARD = 'read-board';
const READ: Step = ['asks', BOARD, { projectId: 'p1', view: 'full' }];
const readCases: Script[] = [
  [world(), [BOARD], [READ, ['asks', BOARD, { projectId: 'p1' }]]],
  // The first board of the desktop's order is the one an older phone shows, home or not.
  [world({ boards: { p1: [board('bugs', 0, 'Bugfix'), board('home', 1, 'Features')] }, columns: { p1: [...BUGS, ...HOME] } }), [BOARD], [READ, ['asks', BOARD, { projectId: 'p1', view: 'sessions' }]]],
  [world({ boards: { p1: [...TWO, board('ideas', 2, 'Ideas')] }, columns: { p1: [...HOME, ...BUGS, ...IDEAS] } }), [BOARD], [READ]],
  // A project with one board names none.
  [world({ boards: { p1: [board('home', 0, null)] }, columns: { p1: HOME } }), [BOARD], [READ]],
  [world({ boards: { p1: 'gone' } }), [BOARD], [READ, ['keys']]],
  // What a card offers goes by the role of its own column, on any board.
  [world({
    tasks: { p1: [task('a', { swimlane_id: 'b-doing' }), task('b', { swimlane_id: 'b-done' }), archived('z', { swimlane_id: 'b-done' })] },
    sessions: [session('s-a', 'a', { status: 'suspended', suspendedBy: 'user' }), session('s-b', 'b', { status: 'suspended', suspendedBy: 'user' })],
  }), [BOARD], [READ, ['asks', BOARD, { projectId: 'p1', action: 'archived' }]]],
  // The order of a column with a limit, on the second board.
  [world({
    columns: { p1: [...HOME, ...on('bugs', 'b-', { max_agents: 1 })] }, holders: [{ projectId: 'p1', taskId: 'runs' }],
    tasks: { p1: [task('first', { swimlane_id: 'b-doing' }), task('runs', { swimlane_id: 'b-doing', position: 1 })] },
  }), [BOARD], [READ]],
];

const MOVE = 'move-task';
const moves = (taskId: string, targetSwimlaneId: string, more: object = {}): Step => ['asks', MOVE, { taskId, targetSwimlaneId, targetPosition: 0, projectId: 'p1', ...more }];
const moveCases: Script[] = [
  // Archived from a phone that knows the first board's Done alone.
  [world(), [MOVE], [moves('b', 'done'), moves('a', 'done')]],
  // Any other column is the one that was named.
  [world(), [MOVE], [moves('a', 'b-done'), moves('b', 'b-done'), moves('b', 'doing'), moves('b', 'todo'), moves('b', 'nowhere')]],
  // A task nobody knows, and one whose own column is gone.
  [world(), [MOVE], [moves('z', 'done'), moves('d', 'done')]],
  // The second board is the first of the order.
  [world({ boards: { p1: [board('bugs', 0, 'Bugfix'), board('home', 1, null)] } }), [MOVE], [moves('a', 'b-done'), moves('b', 'done')]],
  // A board without a Done.
  [world({ columns: { p1: [...HOME, ...BUGS.filter((column) => column.role !== 'done')] } }), [MOVE], [moves('b', 'done')]],
  // The place is counted in the column the task ends in.
  [world({ tasks: { p1: [task('b', { swimlane_id: 'b-doing' }), task('x', { swimlane_id: 'b-done' }), task('y', { swimlane_id: 'b-done' })] } }), [MOVE], [moves('b', 'done', { targetPosition: 1 }), moves('b', 'done', { targetPosition: 2 })]],
];

const TREE = '/work/p1/.kangentic/worktrees/a';
const unsaved = (more: Partial<Task>, ...steps: Step[]): Script => [world({
  tasks: { p1: [task('a', { worktree_path: TREE, branch_name: 'a-branch', ...more })] }, pending: { [TREE]: { hasPendingChanges: true, uncommittedFileCount: 1, unpushedCommitCount: 0 } },
}), [MOVE], steps];
const unsavedCases: Script[] = [
  // A task in To Do has a worktree when its reset failed. Another board's To Do takes nothing from it.
  unsaved({ swimlane_id: 'todo' }, moves('a', 'b-todo')),
  unsaved({ swimlane_id: 'doing' }, moves('a', 'b-todo')),
  unsaved({ swimlane_id: 'todo' }, moves('a', 'b-done')),
  unsaved({ swimlane_id: 'nowhere' }, moves('a', 'b-todo')),
  // The check looks at the Done the task ends in.
  unsaved({ swimlane_id: 'b-doing' }, moves('a', 'done')),
  unsaved({ swimlane_id: 'b-done' }, moves('a', 'done')),
];

const inFlow = (id: string, swimlane: string, more: Partial<Task> = {}): Task => task(id, { swimlane_id: swimlane, workflow_id: 'w1', ...more });
const workflowCases: Script[] = [
  // The route and the gate stay on the task's own board.
  [world({
    tasks: { p1: [inFlow('a', 'review'), inFlow('b', 'b-doing'), inFlow('c', 'b-todo', { skipped_swimlane_ids: ['b-doing'] }), inFlow('d', 'b-doing', { route_last_swimlane_id: 'b-doing' }), inFlow('e', 'nowhere')] },
    workflows: { p1: [workflowSummary(workflow('w1'), { a: waiting() })] }, stopped: ['a in review', 'b in b-doing', 'd in b-doing'],
  }), [BOARD], [READ]],
];

const STREAM = 'read-stream';
const QUIET = { payloads: [], preview: null };
const WSL = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' };
const delta = (index: number): object => ({ mode: 'delta', revision: index + 1, totalEntries: index + 1, upserts: [{ index, entry: { kind: 'user', uuid: `u${index}`, ts: 5, text: 'Go' } }] });
const follows: Step = ['asks', STREAM, { sessionId: 's1', action: 'subscribe', terminal: false }];
const closes: Step = ['asks', STREAM, { sessionId: 's1', action: 'unsubscribe' }];
const page: Step = ['asks', STREAM, { sessionId: 's1', action: 'transcript-window', limit: 3 }];
const wait = (milliseconds: number): Step => ['wait', milliseconds];
const works: Step = ['emits', 'event', ['s1', { ts: 9, type: 'tool_start', tool: 'Bash', detail: 'ls' } as SessionEvent]];
const paused = (id: string, taskId: string, more: Partial<Session> = {}): Session => session(id, taskId, { status: 'suspended', ...more });
const row = (agentSessionId: string | null, more: Partial<Session> = {}): Session => terminal('s1', 'slot-1', { agentSessionId, ...more } as Partial<Session>);
const becomes = (next: Session): Step[] => [['now', { sessions: [next] }], ['emits', 'session-changed', ['s1', next]]];
const ofTerminal = (more: World = {}): World => ({
  projects: [project('p1')], sessions: [row('conversation-a')], agentNames: { s1: 'near' }, replies: { 'transcript.mobileSync': QUIET, 'transcript.window': { revision: 1, totalEntries: 0, startIndex: 0, entries: [] } }, ...more,
});
const ofTask = (more: World = {}): World => ofTerminal({ sessions: [session('s1', 'a', { agentSessionId: 'conversation-a' } as Partial<Session>)], tasks: { p1: [task('a')] }, ...more });

const conversationCases: Script[] = [
  // Each read says where the conversation is now: here, and on another system with the path the agent reported.
  [ofTerminal(), [STREAM], [follows, page, works, wait(300)]],
  [ofTerminal({ cliTargets: { s1: WSL }, transcriptPaths: { s1: '/reported/conversation.jsonl' } }), [STREAM], [follows, page]],
  // An agent nobody knows, and a terminal without one.
  [ofTerminal({ agentNames: { s1: 'nobody' } }), [STREAM], [follows, page]],
  [ofTerminal({ agentNames: {} }), [STREAM], [page]],
  // The session of a task is found by its record.
  [ofTask(), [STREAM], [follows, page, ...becomes(session('s1', 'a', { agentSessionId: 'conversation-b' } as Partial<Session>)), wait(300)]],
  // The id comes after the phone did, and `/clear` brings another one. The same one again reads nothing.
  [ofTerminal({ sessions: [row(null)] }), [STREAM], [
    follows, ...becomes(row(null)), wait(300), ...becomes(row('conversation-a')), wait(300), ...becomes(row('conversation-a')), wait(300), ...becomes(row('conversation-b')), wait(300), ...becomes(row(null)), wait(300),
  ]],
  // It ends, and no session of its task takes its place.
  [ofTerminal({ sessions: [row('conversation-a', { taskId: 'a' })] }), [STREAM], [follows, ['now', { sessions: [session('s2', 'a')] }], ['emits', 'session-changed', ['s2', session('s2', 'a')]], ['emits', 'exit', ['s2', 1, false]], ['emits', 'exit', ['s1', 1, false]]]],
  // Whether a paused one can go on. One of them is a Command Terminal.
  [ofTask({ sessions: [paused('s1', 'a')] }), [STREAM], [
    follows, ...[[paused('s1', 'a'), session('s2', 'a', { status: 'queued' })], [paused('s1', '')], [paused('s1', 'a', { projectId: '' })], [paused('s1', 'gone')], [paused('s1', 'a', { transient: true })]].flatMap((sessions): Step[] => [['now', { sessions }], follows]),
    ['now', { sessions: [paused('s1', 'a')], tasks: { p1: 'gone' } }], follows,
  ]],
  // No project knows it.
  [ofTerminal({ sessions: [row('conversation-a', { projectId: '' })] }), [STREAM], [follows, ...becomes(row('conversation-b', { projectId: '' })), wait(300), works, wait(300)]],
];

const firstReadCases: Script[] = [
  // What comes while the first read runs waits for it, once.
  [ofTask({ replies: {} }), [STREAM], [follows, works, wait(300), works, wait(300), ['gives', { payloads: [], preview: 'Hello' }], wait(200), wait(100), ['gives', { payloads: [delta(0)], preview: 'More' }], wait(600)]],
  [ofTerminal({ replies: {} }), [STREAM], [follows, ...becomes(row('conversation-b')), wait(300), ['gives', QUIET], wait(300), ['gives', QUIET]]],
  // Also when that read fails.
  [ofTask({ replies: {} }), [STREAM], [follows, works, ['fails', 'other', 'no worker'], wait(300), ['gives', { payloads: [delta(0)], preview: 'More' }]]],
  // The phone leaves meanwhile.
  [ofTask({ replies: {} }), [STREAM], [follows, works, closes, ['gives', { payloads: [], preview: 'Late' }], wait(600)]],
  [ofTask({ replies: {} }), [STREAM], [follows, works, closes, ['fails', 'other', 'no worker'], wait(600)]],
];

export default {
  'boards-read': { call: runPhone, inputs: readCases },
  'boards-move': { call: runPhone, inputs: moveCases },
  'boards-unsaved-work': { call: runPhone, inputs: unsavedCases },
  'boards-workflows': { call: runPhone, inputs: workflowCases },
  'terminal-conversations': { call: runPhone, inputs: conversationCases },
  'first-read': { call: runPhone, inputs: firstReadCases },
};

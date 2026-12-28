// A phone opens a session: its screen, its agent, its conversation, and the keys and sizes it sends.
import type { ActivityReason, Session, SessionEvent, SessionUsage } from '../../../../../../src/shared/types';
import type { World } from './app';
import { runPhone, type Step } from './phone';
import { lane, project, session, task, terminal } from './rows';

const STREAM = 'read-stream';
const KEYS: Step = ['keys'];
const LISTENERS: Step = ['listeners'];
const opens = (sessionId = 's1', more: object = {}): Step => ['asks', STREAM, { sessionId, action: 'subscribe', ...more }];
const follows = (sessionId = 's1'): Step => opens(sessionId, { terminal: false });
const closes = (sessionId = 's1'): Step => ['asks', STREAM, { sessionId, action: 'unsubscribe' }];
const emits = (name: string, ...values: unknown[]): Step => ['emits', name, values];
const prints = (data: string, endOffset: number, id = 's1'): Step => emits('data-tap', id, data, endOffset);
const wait = (milliseconds: number): Step => ['wait', milliseconds];

const idle = (more: object = {}): ActivityReason => ({ kind: 'idle', since: 5, ...more } as ActivityReason);
const TURN: ActivityReason = { kind: 'turn-active' };
const ASKS: ActivityReason = { kind: 'permission', since: 7 };
const usage = (usedTokens: number): SessionUsage => ({
  contextWindow: { usedPercentage: 12.5, usedTokens, cacheTokens: 10, totalInputTokens: 900, totalOutputTokens: 80, contextWindowSize: 200_000 },
  cost: { totalCostUsd: 0.5, totalDurationMs: 4000 }, model: { id: 'opus', displayName: 'Opus' },
} as SessionUsage);
const event = (more: object = {}): SessionEvent => ({ ts: 9, type: 'tool_start', tool: 'Bash', detail: 'ls', ...more } as SessionEvent);

const DIALOG = 'Do you want to proceed?\r\n 1. Yes\r\n 2. No, tell it what to do\r\n';
const LANES = [lane('todo', 0, { role: 'todo' }), lane('doing', 1), lane('done', 2, { role: 'done' })];
const QUIET = { payloads: [], preview: null };
const world = (more: World = {}): World => ({
  projects: [project('p1'), project('p2')], columns: { p1: LANES, p2: LANES }, tasks: { p1: [task('a')] }, sessions: [session('s1', 'a')],
  activity: { s1: 'thinking' }, reasons: { s1: TURN }, usage: { s1: usage(100) }, sizes: { s1: { cols: 80, rows: 24 } },
  seeds: { s1: { text: 'The screen', barrier: 100 } }, screens: { s1: DIALOG }, replies: { 'transcript.mobileSync': QUIET }, writable: ['s1'], ...more,
});
const slow = (more: World = {}): World => world({ seeds: {}, ...more });
const seed = (barrier: number, text = 'The screen'): Step => ['gives', { text, barrier }];

const paused = (id: string, taskId: string, more: Partial<Session> = {}): Session => session(id, taskId, { status: 'suspended', ...more });

const seedCases: Array<[World, string[], Step[]]> = [
  // The first answer, for a phone that wants the terminal and for one that does not.
  [world(), [STREAM], [opens(), ['spans', 'r1'], KEYS, LISTENERS, closes(), KEYS, LISTENERS]],
  [world(), [STREAM, 'start-session'], [follows(), ['spans', 'r1'], KEYS, LISTENERS, prints('not for this phone', 200), emits('pty-resize', 's1', 90, 30), ['leaves'], LISTENERS]],
  [world({ sizes: {}, activity: {}, reasons: {}, usage: {} }), [STREAM], [opens('s1', { terminal: true })]],
  [world({ prompts: { s1: 'tool-1' }, seeds: { s1: { text: DIALOG, barrier: 9 } }, activity: { s1: 'permission' }, reasons: { s1: ASKS } }), [STREAM], [opens(), emits('activity', 's1', 'permission', ASKS), ['now', { prompts: {} }], emits('activity', 's1', 'thinking', TURN)]],
  [world({ prompts: { s1: 'tool-1' } }), [STREAM], [opens(), follows()]],
  [world({ prompts: { s1: null } }), [STREAM], [opens()]],
  // Nothing to open.
  [world({ sessions: [session('s1', 'a', { shellFor: { kind: 'task', taskId: 'a' } as never })] }), [STREAM], [opens(), opens('s9'), KEYS, LISTENERS, ['asks', STREAM, { action: 'subscribe' }]]],
  // The marks of the terminal and of the conversation.
  [world(), [STREAM], [opens(), follows(), KEYS, LISTENERS, opens(), KEYS, LISTENERS]],
  // Output around the screen: before it, across its end, and after it.
  [slow(), [STREAM], [opens(), KEYS, prints('before', 90), prints('across the end', 104), prints('after', 109), prints('of another', 5, 's9'), seed(100), prints('late', 98), wait(100), prints('live', 113)]],
  [slow(), [STREAM], [opens(), prints('before', 90), wait(300), seed(100), ['spans', 'r1'], prints('late', 98), prints('\u{1f600} across \u{1f600}\u{1f600}', 104), prints('low offsets pass now', 4)]],
  [world(), [STREAM], [opens(), prints('\u001b]8;;https://example.com/a/long/address\u001b\\Label\u001b]8;;\u001b\\', 148), prints(' next', 153)]],
  [world({ seeds: { s1: { text: 'x', barrier: 120 } } }), [STREAM], [opens(), prints('\u001b]8;;https://example.com/a/long/address\u001b\\Label\u001b]8;;\u001b\\', 153)]],
  [world(), [STREAM], [opens(), prints('\u001b]8;;https://exa', 120), prints('mple.com\u001b\\La', 131), prints('bel\u001b]8;;\u001b', 141), prints('\\.', 143)]],
  [slow(), [STREAM], [opens(), prints('\u001b]8;;https://example.com\u001b\\Raced', 131), seed(100), wait(100)]],
  // A screen that never comes, and a session that is gone when it comes.
  [slow(), [STREAM], [opens(), ['fails', 'other', 'the host is gone'], KEYS, LISTENERS]],
  [slow({ seeds: { s1: { text: 'x', barrier: 1 } } }), [STREAM], [opens(), ['now', { seeds: {} }], opens(), ['fails', 'other', 'the host is gone'], KEYS, LISTENERS, prints('goes on', 20)]],
  [slow(), [STREAM], [opens(), ['now', { sessions: [] }], seed(1), KEYS, LISTENERS]],
  [slow(), [STREAM], [opens(), ['now', { sessions: [paused('s1', 'a', { resuming: true })] }], seed(1), KEYS]],
];

const LONG = { repeat: 'x'.repeat(100), times: 50_000 };
const NOISE = { noise: 3_000_000 };
const upgrade = (seeds: World['seeds'], more: World = {}): World => world({ seeds, ...more });

const shrinkCases: Array<[World, string[], Step[]]> = [
  // The lines above the screen go by how much too long it is, before or after it is packed.
  [upgrade({ s1: { text: NOISE, barrier: 50 }, 's1:137': { text: { noise: 2000 }, barrier: 60 } }), [STREAM], [opens(), ['spans', 'r1'], KEYS, LISTENERS, prints('0123456789abcdef', 66)]],
  [upgrade({ s1: { text: LONG, barrier: 50 } }), [STREAM], [opens(), prints('raced', 58), wait(200), ['gives', { text: 'Shorter', barrier: 55 }], ['spans', 'r1'], wait(100)]],
  // Then the screen alone, and then nothing.
  [upgrade({ s1: { text: LONG, barrier: 50 }, 's1:320': { text: LONG, barrier: 51 }, 's1:0': { text: 'Grid', barrier: 52 } }), [STREAM], [opens(), prints('0123456789', 60)]],
  [upgrade({ s1: { text: LONG, barrier: 50 }, 's1:320': { text: LONG, barrier: 51 }, 's1:0': { text: LONG, barrier: 52 } }), [STREAM], [opens(), prints('0123456789', 60), KEYS]],
  [upgrade({ s1: { text: LONG, barrier: 50 }, 's1:320': { text: '', barrier: 51 } }), [STREAM], [opens()]],
  // The answers of a question come from the first screen that is there when the agent asks.
  [upgrade({ s1: { text: { repeat: `${DIALOG}${' '.repeat(5000)}\r`, times: 1000 }, barrier: 50 } }, { prompts: { s1: 'tool-1' } }), [STREAM], [opens(), ['gives', { text: ' 1. Other\r\n 2. Words\r\n', barrier: 55 }]]],
  [upgrade({ s1: { text: LONG, barrier: 50 } }), [STREAM], [opens(), ['now', { prompts: { s1: 'tool-1' } }], ['gives', { text: DIALOG, barrier: 55 }]]],
  // A session that ends meanwhile, and one the phone had open already.
  [upgrade({ s1: { text: LONG, barrier: 50 } }), [STREAM], [opens(), ['now', { sessions: [] }], ['gives', { text: 'x', barrier: 55 }], KEYS, LISTENERS]],
  [upgrade({ s1: { text: LONG, barrier: 50 } }), [STREAM], [opens(), ['fails', 'other', 'the host is gone'], KEYS, LISTENERS]],
  [upgrade({ s1: { text: LONG, barrier: 50 } }), [STREAM], [follows(), opens(), ['gives', { text: 'x', barrier: 55 }], KEYS, LISTENERS]],
];

const many = (count: number): string => 'y'.repeat(count);

const feedCases: Array<[World, string[], Step[]]> = [
  // Keys echo at once, and a lot of output waits for more.
  [world(), [STREAM], [opens(), prints('a', 101), prints(many(300), 401), prints('b', 402), wait(100), prints(many(256), 700), prints(many(257), 957), emits('pty-resize', 's1', 100, 40), emits('pty-resize', 's9', 1, 1), wait(100)]],
  // What is printed while the app ends the session is not for a phone. What waited still is.
  [world(), [STREAM], [opens(), prints(many(300), 401), ['now', { ending: ['s1'] }], prints('/exit', 406), wait(100)]],
  [slow(), [STREAM], [opens(), prints('raced', 105), ['now', { ending: ['s1'] }], seed(100), wait(100)]],
  // The phone closes the session before what waits is sent.
  [world(), [STREAM], [opens(), prints(many(300), 401), closes(), wait(100), KEYS, LISTENERS]],
  // What the agent does, and the mark of a task the board stopped.
  [world(), [STREAM], [
    opens(), wait(100), emits('activity', 's1', 'idle', idle()), emits('activity', 's9', 'idle', idle()), emits('activity-reason', 's1', 'idle', idle({ since: 6 })), emits('activity-reason', 's1', 'idle', idle({ stopped: true })),
    emits('activity-reason', 's1', 'idle', idle({ stopped: true, since: 8 })), emits('activity-reason', 's1', 'idle', idle()), emits('activity', 's1', 'idle', idle({ stopped: true })), emits('activity-reason', 's1', 'idle', idle({ stopped: true })), emits('activity-reason', 's9', 'idle', idle()),
  ]],
  [world({ reasons: { s1: idle({ stopped: true }) }, activity: { s1: 'idle' } }), [STREAM], [opens(), emits('activity-reason', 's1', 'idle', idle({ stopped: true })), emits('activity-reason', 's1', 'idle', idle())]],
  [world(), [STREAM], [opens(), emits('usage', 's1', usage(1)), wait(1000), emits('usage', 's1', usage(2)), emits('usage', 's9', usage(9)), wait(900), wait(100), emits('usage', 's1', usage(3)), emits('exit', 's1', 0, true), wait(3000)]],
  // A question: its answers can be a moment late, and it can be settled before they are read.
  [world(), [STREAM], [opens(), ['now', { prompts: { s1: 'tool-1' } }], wait(100), emits('event', 's1', event({ toolId: 'tool-1' })), emits('activity', 's1', 'permission', ASKS), ['now', { prompts: {} }], emits('event', 's1', event({ type: 'tool_end' })), wait(300)]],
  [world({ screens: { s1: 'Nothing yet' } }), [STREAM], [opens(), ['now', { prompts: { s1: 'tool-1' } }], emits('activity', 's1', 'permission', ASKS), wait(200), ['now', { screens: { s1: DIALOG } }], wait(200)]],
  [world({ screens: { s1: 'Nothing' } }), [STREAM], [opens(), ['now', { prompts: { s1: 'tool-1' } }], emits('activity', 's1', 'permission', ASKS), wait(500), ['now', { prompts: { s1: 'tool-2' }, screens: { s1: 'gone' } }], emits('activity', 's1', 'permission', ASKS), wait(500)]],
  [world({ screens: {} }), [STREAM], [
    opens(), ['now', { prompts: { s1: 'tool-1' } }], emits('activity', 's1', 'permission', ASKS), ['now', { prompts: {} }], emits('activity', 's1', 'thinking', TURN), ['gives', DIALOG],
    ['now', { prompts: { s1: 'tool-2' } }], emits('activity', 's1', 'permission', ASKS), ['gives', 'Nothing'], wait(100), emits('exit', 's1', 0, false), wait(400), ['gives', DIALOG],
  ]],
  // The link of the phone goes and comes back.
  [world(), [STREAM], [opens(), ['link', false], prints('lost', 104), ['link', true], prints('heard', 109)]],
];

const delta = (index: number): object => ({ mode: 'delta', revision: index + 1, totalEntries: index + 1, upserts: [{ index, entry: { kind: 'user', uuid: `u${index}`, ts: 5, text: 'Go' } }] });
const reset = { mode: 'reset', revision: 9, totalEntries: 4 };
const windowed = { revision: 3, totalEntries: 9, startIndex: 7, entries: [{ kind: 'user', uuid: 'u7', ts: 5, text: 'Go' }] };
const window = (sessionId: string, more: object = {}): Step => ['asks', STREAM, { sessionId, action: 'transcript-window', ...more }];

const transcriptCases: Array<[World, string[], Step[]]> = [
  // What the phone reads itself is not sent, and a burst of events is read once.
  [world({ replies: {} }), [STREAM], [
    opens(), ['gives', { payloads: [], preview: 'Hello' }], emits('event', 's1', event()), wait(200), emits('event', 's1', event()), emits('event', 's9', event()), wait(100), emits('event', 's1', event()), emits('event', 's1', event()),
    ['gives', { payloads: [delta(0), delta(1)], preview: 'Hello' }], wait(300), ['gives', { payloads: [reset], preview: 'More' }], wait(600), emits('event', 's1', event()), wait(300), ['gives', { payloads: [], preview: null }],
  ]],
  // What cannot be read, and what comes after the end.
  [world({ replies: {} }), [STREAM], [opens(), ['fails', 'other', 'no worker'], emits('event', 's1', event()), wait(300), emits('event', 's1', event()), ['fails', 'other', 'no worker'], wait(300), closes(), ['fails', 'other', 'no worker'], opens(), closes(), ['gives', { payloads: [], preview: 'Late' }], opens(), emits('event', 's1', event()), closes(), wait(300)]],
  [world({ replies: {} }), [STREAM], [opens(), closes(), ['fails', 'other', 'no worker'], opens(), ['gives', QUIET], emits('event', 's1', event()), wait(300), closes(), ['gives', { payloads: [delta(0)], preview: 'Late' }]]],
  // A page of it, for a session that is there, one of an earlier run, and one nobody knows.
  [world({ replies: { 'transcript.window': windowed }, remoteTargets: [['/far', { url: 'http://127.0.0.1:1', auth: { kind: 'none' }, workingDirectory: null }]], ran: { p1: 'gone', p2: ['old'] } }), [STREAM], [window('s1', { beforeIndex: 8, limit: 1 }), window('old'), window('never'), KEYS]],
  [world({ replies: { 'transcript.window': 'gone' }, sessions: [session('s1', '', { projectId: '' }), session('s2', '')] }), [STREAM], [window('s1'), window('s2')]],
  // A session no project knows is shown without its conversation.
  [world({ sessions: [terminal('s1', 'slot-1', { projectId: '' })] }), [STREAM], [opens(), emits('event', 's1', event()), wait(300), emits('exit', 's1', 0, true)]],
  [world({ sessions: [terminal('s1', 'slot-1', { taskId: '' })] }), [STREAM], [follows(), emits('event', 's1', event()), wait(300)]],
];

const changes = (row: Session): Step => emits('session-changed', row.id, row);
const now = (...sessions: Session[]): Step => ['now', { sessions }];

const endCases: Array<[World, string[], Step[]]> = [
  // The session ends, on purpose and not, and as its task starts another.
  [world(), [STREAM], [opens(), prints(many(300), 401), emits('exit', 's1', 1), KEYS, LISTENERS, prints('after', 500), wait(100)]],
  [world(), [STREAM], [opens(), ['words', 'a', '\u001b[31mUpdating files: 10%\rUpdating files: 20%'], emits('exit', 's1', 0, true)]],
  [world(), [STREAM], [opens(), prints(many(300), 401), emits('session-removed', 's9', session('s9', 'b')), emits('session-removed', 's1', session('s1', 'a')), emits('exit', 's1', 0, true), KEYS]],
  // Its status, once for each change.
  [world(), [STREAM], [
    opens(), changes(session('s1', 'a')), now(paused('s1', 'a')), changes(paused('s1', 'a')), changes(paused('s1', 'a')), ['now', { tasks: { p1: [task('a', { swimlane_id: 'done' })] } }], changes(paused('s1', 'a')), changes(paused('s1', 'a', { resuming: true })),
    changes(session('s1', 'a', { status: 'exited' })), changes(session('s9', 'b')), emits('exit', 's1', 0, true),
  ]],
  // Whether a paused one can go on.
  [world({ sessions: [paused('s1', 'a')] }), [STREAM], [opens(), now(paused('s1', 'a'), session('s2', 'a', { status: 'queued' })), opens(), now(paused('s1', '')), opens(), now(paused('s1', 'a', { projectId: '' })), opens(), now(paused('s1', 'gone')), opens(), now(paused('s1', 'a', { transient: true })), opens(), ['now', { sessions: [paused('s1', 'a')], tasks: { p1: 'gone' } }], opens()]],
  // Another session takes its place, once its own row is gone.
  [world({ sessions: [paused('s1', 'a')] }), [STREAM], [opens(), now(paused('s1', 'a'), session('s2', 'a', { status: 'queued' })), changes(session('s2', 'a', { status: 'queued' })), now(session('s2', 'a')), changes(session('s3', 'b')), changes(terminal('s4', null, { taskId: 'a' })), ['words', 'a', 'Resuming'], changes(session('s2', 'a')), KEYS]],
  [world({ sessions: [paused('s1', 'a')] }), [STREAM], [opens(), now(session('s2', 'a', { status: 'exited' })), changes(session('s2', 'a', { status: 'exited' }))]],
  [world({ sessions: [paused('s1', 'a')] }), [STREAM], [opens(), now(paused('s1', 'a'), session('s2', 'a')), emits('exit', 's2', 1), now(session('s2', 'a'), session('s3', 'b')), emits('exit', 's3', 1), emits('exit', 's2', 1), KEYS]],
  // A Command Terminal has no successor.
  [world({ sessions: [terminal('s1', 'slot-1', { taskId: 'a' })] }), [STREAM], [opens(), now(session('s2', 'a')), changes(session('s2', 'a')), emits('exit', 's2', 1), KEYS, emits('exit', 's1', 1)]],
];

const TYPES = 'interactive-terminal';
const types = (payload: object, sessionId = 's1'): Step => ['asks', TYPES, { sessionId, ...payload }];
const resizes = (cols: number, rows: number): Step => types({ action: 'resize', dimensions: { cols, rows } });
const RELEASES = types({ action: 'release-size' });
const pane = session('s2', 'a', { shellFor: { kind: 'task', taskId: 'a' } as never });

const terminalCases: Array<[World, string[], Step[]]> = [
  [world({ sessions: [session('s1', 'a'), pane], writable: ['s1', 's2'] }), [TYPES], [types({ data: 'ls\r' }), types({ data: '\u001b[A', action: 'write' }), types({ data: 'x' }, 's2'), types({ action: 'resize', dimensions: { cols: 1, rows: 1 } }, 's2'), types({ action: 'release-size' }, 's2'), types({ data: 'x' }, 's9')]],
  // A kind of failure is reported once, so each bad request has a script of its own.
  ...[{}, { action: 'jump' }].map((payload): [World, string[], Step[]] => [world(), [TYPES], [types(payload)]]),
  [world({ prompts: { s1: 'tool-1234567890' } }), [TYPES], [types({ data: '\u{1f600}1' }), ['now', { prompts: { s1: null } }], types({ data: '2' })]],
  // The size goes back once: when the phone gives it back, when it leaves, and never into a session that ended.
  [world({ desktopSizes: { s1: { cols: 120, rows: 40 } }, colsChange: true }), [TYPES], [resizes(50, 20), KEYS, ['now', { colsChange: false }], resizes(50, 30), RELEASES, KEYS, RELEASES, resizes(60, 20), ['leaves'], KEYS, LISTENERS]],
  [world({ desktopSizes: { s1: { cols: 120, rows: 40 } } }), [TYPES], [resizes(50, 20), emits('exit', 's9', 0), KEYS, emits('exit', 's1', 0), KEYS, LISTENERS]],
  [world(), [TYPES], [resizes(50, 20), RELEASES]],
  // The desktop chose another size meanwhile, and that one comes back.
  [world({ desktopSizes: { s1: { cols: 120, rows: 40 } } }), [TYPES], [resizes(50, 20), ['now', { desktopSizes: { s1: { cols: 90, rows: 25 } } }], RELEASES]],
  // Nothing runs in it.
  [world({ writable: [] }), [TYPES], [types({ data: 'x' }), ...(['queued', 'suspended', 'exited'] as const).flatMap((status): Step[] => [now(session('s1', 'a', { status })), types({ data: 'x' }), resizes(50, 20), RELEASES]), KEYS]],
];

const ANSWERS = 'answer-permission-prompt';
const answers = (promptId: string, keystrokes: string, sessionId = 's1'): Step => ['asks', ANSWERS, { sessionId, promptId, keystrokes }];
const call = (id: string, since: number) => ({ id, tool: 'Bash', since: 1_000_000 + since, command: null });

const answerCases: Array<[World, string[], Step[]]> = [
  [world({ prompts: { s1: 'tool-1234567890' }, sessions: [session('s1', 'a'), pane], writable: ['s1', 's2'] }), [ANSWERS], [answers('s1:tool-1234567890', '1'), answers('s1:tool-2', '1'), answers('s2:tool-1234567890', '1', 's2'), answers('s9:tool-1', '1', 's9'), ['now', { prompts: {} }], answers('s1:tool-1234567890', '1'), ['now', { prompts: { s1: null } }], answers('s1:null', '1')]],
  [world({ prompts: { s1: 'tool-1' }, writable: [] }), [ANSWERS], [answers('s1:tool-1', '1'), now(paused('s1', 'a')), answers('s1:tool-1', '1'), ['asks', ANSWERS, { sessionId: 's1' }]]],
  // What the log says of it.
  [world({ prompts: { s1: 'tool-1' }, calls: { s1: [call('tool-0', 0), call('tool-1', 1000)] }, typedAt: { s1: 1_002_600 } }), [ANSWERS], [wait(5500), answers('s1:tool-1', '1'), ['now', { typedAt: { s1: 1_001_000 } }], answers('s1:tool-1', '\u001b[B\r'), ['now', { calls: {} }], answers('s1:tool-1', 'exactly 16 chars'), answers('s1:tool-1', 'a "longer" text of keys')]],
];

export default {
  'read-stream-seed': { call: runPhone, inputs: seedCases },
  'read-stream-shrink': { call: runPhone, inputs: shrinkCases },
  'read-stream-feed': { call: runPhone, inputs: feedCases },
  'read-stream-transcript': { call: runPhone, inputs: transcriptCases },
  'read-stream-end': { call: runPhone, inputs: endCases },
  'interactive-terminal': { call: runPhone, inputs: terminalCases },
  'answer-permission-prompt': { call: runPhone, inputs: answerCases },
};

import { EventEmitter } from 'node:events';
import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import { anyAgentWorking, quickSafePoint, type SafePointReader } from '../../../../../../src/main/pty/agent-safe-point';
import {
  automatedKeysHoldReason, automatedKeysRefusal, forgetAutomatedKeysSession, resetAutomatedKeysGuardForTests, waitForAutomatedKeysClearance, waitUntilAutomatedKeysClear,
} from '../../../../../../src/main/pty/automated-keys-guard';
import { drawsNothing, waitForOutputSettle } from '../../../../../../src/main/pty/output-settle';
import {
  createPasteEngine, pasteFailureDetail, pasteOutputBucket, PasteSubmitError, sanitizeForPaste, userFacingDetailOf, type PasteOnlyOptions, type PasteOptions,
} from '../../../../../../src/main/pty/paste-engine';
import { PromptDraftLedger } from '../../../../../../src/main/pty/prompt-draft-ledger';
import { isSlashCommand } from '../../../../../../src/main/pty/slash-command';

const START = 1_700_000_000_000;
const SESSION = 'session-1-long';

/** What happens in the session. The last value of `tap`, `activity`, `ran`, `event` and `exit` can name another one. */
type Action =
  | ['tap', string, string?] | ['activity', string, string?] | ['ran', string?] | ['event', string?] | ['exit', string?]
  | ['block', string | null] | ['screen', string | null] | ['abort'];

interface Script {
  /** So long after the start, and before anything else when that is 0. */
  at?: Array<[number, Action]>;
  /** So long after the nth write of a text, and in the write itself when that is 0. The text `any` is any. */
  onWrite?: Array<[string, number, number, Action]>;
  /** How long each drain takes. Without it, no time. */
  drainMs?: number;
  /** How long a read of the screen takes, or `null` when it never ends. */
  screenMs?: number | null;
  /** A turn that a hook tells of follows a message. */
  expectsTurn?: boolean;
  shownAs?: string;
  /** What the agent's own check answers, and when. A text is thrown. */
  verifier?: Array<[boolean | string, number]>;
}

/** A long text by its length and its ends. */
const brief = (text: string): unknown => (text.length <= 60 ? text : [text.length, text.slice(0, 12), text.slice(-12)]);
const wait = (milliseconds: number) => new Promise<void>((resolve) => { setTimeout(resolve, milliseconds); });

class Session extends EventEmitter {
  private written: string[] = [];
  private taps = 0;
  private blocker: string | null = null;
  private screen: string | null = null;
  constructor(private log: (...entry: unknown[]) => void, private script: Script, private controller: AbortController) { super(); }

  run(action: Action): void {
    const [name] = action;
    if (name === 'tap') this.emit('data-tap', action[2] ?? SESSION, action[1], 0);
    else if (name === 'activity') this.emit('activity', action[2] ?? SESSION, action[1]);
    else if (name === 'ran') this.emit('agent-ran', action[1] ?? SESSION);
    else if (name === 'event') this.emit('event', action[1] ?? SESSION, { ts: 1, type: 'tool_end' });
    else if (name === 'exit') this.emit('exit', action[1] ?? SESSION, 0);
    else if (name === 'block') this.blocker = action[1];
    else if (name === 'screen') this.screen = action[1];
    else this.controller.abort();
  }

  schedule(delay: number, action: Action): void {
    if (delay === 0) this.run(action);
    else setTimeout(() => this.run(action), delay);
  }

  private wrote(data: string): void {
    this.written.push(data);
    for (const [text, nth, delay, action] of this.script.onWrite ?? []) {
      const count = text === 'any' ? this.written.length : this.written.filter((written) => written === text).length;
      if ((text === 'any' || text === data) && nth === count) this.schedule(delay, action);
    }
  }

  write(sessionId: string, data: string): void { this.log('write', sessionId, brief(data)); this.wrote(data); }
  writeRaw(sessionId: string, data: string): void { this.log('raw', sessionId, brief(data)); this.wrote(data); }
  automatedKeysBlocker(): string | null { return this.blocker; }
  async automatedKeysScreenBlocker(): Promise<string | null> {
    this.log('reads the screen');
    if (this.script.screenMs === null) return new Promise(() => undefined);
    if (this.script.screenMs) await wait(this.script.screenMs);
    return this.screen;
  }

  async drain(): Promise<void> {
    this.log('drain');
    if (this.script.drainMs) await wait(this.script.drainMs);
  }

  subscribeDataTap(sessionId: string): () => void {
    if ((this.taps += 1) === 1) this.log('tap', sessionId);
    return () => { if ((this.taps -= 1) === 0) this.log('tap ends'); };
  }

  expectsTurnAfterSubmit(): boolean { return this.script.expectsTurn ?? false; }
  pasteShownAs(_sessionId: string, characters: number): RegExp | undefined {
    if (this.script.shownAs) this.log('shown as', characters);
    return this.script.shownAs ? new RegExp(this.script.shownAs) : undefined;
  }
}

const failureOf = (error: unknown) => {
  if (!(error instanceof PasteSubmitError)) return { name: (error as Error).name, message: (error as Error).message, detail: userFacingDetailOf(error) ?? null };
  const { name, message, code, facts, heldReason, heldStage, beforeWrite } = error;
  return { name, message, detail: userFacingDetailOf(error) ?? null, code, facts, heldReason, heldStage, beforeWrite };
};

type Body = (session: SessionManager, signal: AbortSignal, log: (...entry: unknown[]) => void, script: Script) => Promise<unknown>;

/** Runs `body` until it ends and 20 seconds more, and gives everything that happened, with its time. */
const played = async (script: Script, body: Body) => {
  const time = new VirtualTime();
  const restore = time.install();
  const real = { log: console.log, setImmediate: globalThis.setImmediate };
  const calls: unknown[][] = [];
  const log = (...entry: unknown[]) => { calls.push([time.now - START, ...entry]); };
  try {
    time.now = START;
    time.advance(0);
    Object.assign(console, { log: (line: unknown) => log('log', line) });
    // The next turn of the loop, in which no time passes.
    Object.assign(globalThis, { setImmediate: (callback: () => void) => { queueMicrotask(callback); } });
    resetAutomatedKeysGuardForTests();
    const controller = new AbortController();
    const session = new Session(log, script, controller);
    for (const [delay, action] of script.at ?? []) session.schedule(delay, action);
    let ended = false;
    void body(session as unknown as SessionManager, controller.signal, log, script)
      .then((result) => log('ends', result ?? null), (error: unknown) => log('fails', failureOf(error)))
      .finally(() => { ended = true; });
    for (let turn = 0; turn < 5; turn += 1) await time.advanceAsync(0);
    // A long text goes out in many turns of the loop, and no time passes before its last one.
    await time.advanceAsync(script.drainMs ?? 0);
    for (let turn = 0; turn < 50; turn += 1) await time.advanceAsync(0);
    for (let step = 0; !ended && step < 10_000; step += 1) await time.advanceAsync(500);
    await time.advanceAsync(20_000);
    return { calls, listeners: session.eventNames().reduce((count, name) => count + session.listenerCount(name), 0) };
  } finally {
    Object.assign(console, { log: real.log });
    Object.assign(globalThis, { setImmediate: real.setImmediate });
    restore();
  }
};

type SubmitOptions = Omit<PasteOptions, 'signal' | 'verifier' | 'onEntered'>;

const verifierOf = (script: Script, log: (...entry: unknown[]) => void): PasteOptions['verifier'] => {
  const answers = [...(script.verifier ?? [])];
  if (!script.verifier) return undefined;
  return async (context) => {
    log('verifies', context.type);
    const [answer, delay] = answers.shift() ?? [false, 0];
    if (delay) await wait(delay);
    if (typeof answer === 'string') throw new TypeError(answer);
    return answer;
  };
};

const submit = (text: string, options: SubmitOptions, script: Script) => played(script, (session, signal, log) => (
  createPasteEngine(session).pasteAndSubmit(SESSION, text, { ...options, signal, verifier: verifierOf(script, log), onEntered: () => log('entered') })
));
const paste = (packets: string[], options: Omit<PasteOnlyOptions, 'signal'>, script: Script) => played(script, (session, signal) => (
  createPasteEngine(session).paste(SESSION, packets, { ...options, signal })
));
/** With no signal of the caller's, and no options at all. */
const submitPlain = (text: string, script: Script) => played(script, (session) => createPasteEngine(session).pasteAndSubmit(SESSION, text));

interface SettleInput { idleMs: number; capMs: number; until?: string; floorMs: number }
const settle = (input: SettleInput, script: Script) => played(script, (session, signal) => waitForOutputSettle(session as never, SESSION, {
  event: 'data-tap', idleMs: input.idleMs, capMs: input.capMs, floorMs: input.floorMs, until: input.until ? new RegExp(input.until) : undefined, signal, abortError: (stage) => new Error(stage),
}));

/** Waits one after the other, each with its limit or `null` for none. Every one can be given up. */
const clearance = (limits: Array<number | null>, script: Script) => played(script, async (session, signal, log) => {
  for (const timeoutMs of limits) {
    const options = { signal, source: 'test' };
    const cleared = timeoutMs === null ? await waitUntilAutomatedKeysClear(session, SESSION, options) : await waitForAutomatedKeysClearance(session, SESSION, { ...options, timeoutMs });
    log('cleared', cleared, automatedKeysHoldReason(session, SESSION));
  }
});

/** Refusals one after the other: a reason for a session, a session forgotten, or the reason it is held for. */
const refusals = (steps: Array<['ask' | 'forget' | 'reason', string, (string | null)?]>) => {
  const real = console.log;
  const lines: unknown[] = [];
  let reason: string | null = null;
  const session = { automatedKeysBlocker: () => reason } as unknown as SessionManager;
  console.log = (line: unknown) => { lines.push(line); };
  try {
    resetAutomatedKeysGuardForTests();
    for (const [name, sessionId, blocker] of steps) {
      reason = blocker ?? null;
      if (name === 'ask') lines.push([automatedKeysRefusal(session, sessionId, 'test')]);
      else if (name === 'reason') lines.push([automatedKeysHoldReason(session, sessionId)]);
      else forgetAutomatedKeysSession(sessionId);
    }
    return lines;
  } finally {
    console.log = real;
  }
};

/** Each write is of the session `one`, or of the one it names. */
const drafts = (writes: Array<[string, 'user' | 'system', string?] | 'clear'>) => {
  const ledger = new PromptDraftLedger();
  return writes.map((write) => {
    if (write === 'clear') ledger.clear('one');
    else ledger.record(write[2] ?? 'one', write[0], write[1]);
    return [ledger.get('one'), ledger.get('two')];
  });
};

interface SafePoint { blocker?: string; shells?: number; subagents?: number; depth?: number | null; draft?: string | null; activity?: 'thinking' | 'idle' | 'permission' }
const safePoint = (facts: SafePoint) => quickSafePoint({
  automatedKeysBlocker: () => facts.blocker ?? null,
  getOpenWork: () => ({ toolCalls: [], backgroundShells: Array(facts.shells ?? 0).fill({}), backgroundSubagents: Array(facts.subagents ?? 0).fill({}) }),
  getActivityStatsSnapshot: () => (facts.depth === undefined || facts.depth === null ? null : { subagentDepth: facts.depth }),
  getPendingDraft: () => facts.draft ?? null,
  getActivityCache: () => (facts.activity ? { one: facts.activity } : {}),
} as unknown as SafePointReader, 'one');
const working = (sessions: Array<[string, string]>, activity: Record<string, string>) => anyAgentWorking({
  listSessions: () => sessions.map(([id, status]) => ({ id, status })), getActivityCache: () => activity,
} as unknown as SessionManager);

const enter = '\r';
const pasted = (text: string) => `\x1b[200~${text}\x1b[201~`;
const tap = (data: string, session?: string): Action => (session ? ['tap', data, session] : ['tap', data]);
const redraw = tap('x'.repeat(60));
const thinking: Action = ['activity', 'thinking'];
const open: Action = ['block', 'a permission prompt is open'];
const close: Action = ['block', null];
/** The agent draws the paste, and starts a turn on the Enter. */
const taken: Script['onWrite'] = [['any', 1, 20, tap('drawn')], [enter, 1, 30, thinking]];
const drawn: NonNullable<Script['onWrite']> = [['any', 1, 20, tap('drawn')]];
const automated: SubmitOptions = { automated: true, source: 'task:abcd1234' };
const modeOff = '\x1b[?2004l';
const modeOn = '\x1b[?2004h';

const submits: Array<[string, SubmitOptions, Script]> = [
  // What is written.
  ['hello world', {}, { onWrite: taken }], ['hello', { source: 'test' }, { onWrite: taken, drainMs: 5 }], ['line\r\ntwo\rthree\tfour', {}, { onWrite: taken }], ['a\x1b[31mred\x07\x00\x0b\x7f', {}, { onWrite: taken }],
  ['plain', { bracketed: false }, { onWrite: taken }], ['', {}, { onWrite: taken }], ['x'.repeat(5_000), {}, { onWrite: taken }], ['x'.repeat(1_012), {}, { onWrite: taken }], ['x'.repeat(1_013), {}, { onWrite: taken }],
  [`${'x'.repeat(1_017)}\u{1F600} and on`, {}, { onWrite: taken }], [`${'x'.repeat(1_016)}\u{1F600}`, {}, { onWrite: taken }], ['caf\u00e9 \u{1F600}', {}, { onWrite: taken }],
  ['text', { leadingPackets: ['one', 'two\r'] }, { onWrite: taken }], ['', { leadingPackets: ['one'] }, { onWrite: taken }], ['\x1b', { leadingPackets: ['one'] }, { onWrite: taken }], ['', { leadingPackets: ['one'], bracketed: false }, { onWrite: taken }],
  // The output goes quiet.
  ['go', {}, { onWrite: [...[20, 200, 400, 640, 900].map((delay): [string, number, number, Action] => ['any', 1, delay, tap('frame')]), [enter, 1, 30, thinking]] }], ['go', {}, { onWrite: [[enter, 1, 30, thinking]] }],
  ['go', {}, { onWrite: [...Array.from({ length: 12 }, (_, index): [string, number, number, Action] => ['any', 1, 10 + index * 100, tap('frame')]), [enter, 1, 30, thinking]] }],
  ['go', {}, { onWrite: [['any', 1, 20, tap('drawn', 'other')], [enter, 1, 30, thinking]] }], ['go', {}, { onWrite: [['any', 1, 20, tap('\x1b[?2026h\x1b[?25l\x1b[?2026l')], [enter, 1, 30, thinking]] }],
  // A long paste the agent shows as something else.
  ['x'.repeat(2_000), {}, { shownAs: '\\[Pasted\\d+\\]', onWrite: [['any', 1, 20, tap('working')], ['any', 1, 1_400, tap('\x1b[1m[Pas\x1b')], ['any', 1, 1_500, tap('[0mted 2000]')], [enter, 1, 30, thinking]] }],
  ['x'.repeat(2_000), {}, { shownAs: 'Pasted', onWrite: [['any', 1, 20, tap('working')], [enter, 1, 30, thinking]] }], ['x'.repeat(2_000), {}, { shownAs: 'Pasted', onWrite: [['any', 1, 500, ['exit']]] }],
  // Proof.
  ['go', {}, { onWrite: [...drawn, [enter, 1, 30, redraw]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap('x'.repeat(49))], [enter, 1, 60, tap('y')]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 0, redraw]] }],
  ['go', { allowAnyDataFallback: false }, { onWrite: [...drawn, [enter, 1, 30, redraw]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, ['activity', 'idle']], [enter, 1, 90, thinking]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, ['activity', 'thinking', 'other']]] }],
  ['go', {}, { onWrite: [...drawn, [enter, 2, 30, thinking]] }], ['go', {}, { onWrite: drawn }], ['go', { retryEnter: false }, { onWrite: drawn }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap('x'.repeat(9))], [enter, 2, 30, tap('x'.repeat(12))]] }],
  ['go', { retryEnter: false }, { onWrite: [...drawn, [enter, 1, 30, tap('\x1b[?2026h\x1b[?2026l'.repeat(9))]] }], ['go', { allowAnyDataFallback: false, retryEnter: false }, { onWrite: [[enter, 1, 30, redraw]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 20, thinking]], drainMs: 40 }],
  // A turn that a hook will tell of.
  ['go', {}, { expectsTurn: true, onWrite: [...drawn, [enter, 1, 30, redraw]] }], ['go', {}, { expectsTurn: true, onWrite: [...drawn, [enter, 1, 30, redraw], [enter, 2, 30, redraw]] }], ['go', {}, { expectsTurn: true, onWrite: taken }],
  ['/usage', {}, { expectsTurn: true, onWrite: [...drawn, [enter, 1, 30, redraw]] }], ['/usr/bin', {}, { expectsTurn: true, onWrite: [...drawn, [enter, 1, 30, redraw]] }], ['go', {}, { expectsTurn: true, onWrite: [...drawn, [enter, 1, 30, redraw], [enter, 2, 50, ['exit']]] }],
  ['go', {}, { expectsTurn: true, onWrite: [...drawn, [enter, 2, 50, ['exit']]] }], ['go', { allowAnyDataFallback: false }, { expectsTurn: true, onWrite: [...drawn, [enter, 1, 30, redraw], [enter, 2, 50, ['exit']]] }],
  // The agent has a prompt open.
  ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap(modeOff)]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap(`${modeOn}x${modeOff}`)]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap(`${modeOff}x${modeOn}`)], [enter, 2, 30, thinking]] }],
  ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap(modeOff)], [enter, 1, 60, tap(modeOn)], [enter, 2, 30, thinking]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 30, tap(modeOff, 'other')], [enter, 2, 30, thinking]] }], ['go', { retryEnter: false }, { onWrite: [...drawn, [enter, 1, 30, tap(modeOff)]] }],
  // It opened one while the text was still drawn, which says nothing of the Enter. One Enter with a frame of 20 characters is no proof of a turn.
  ['go', {}, { onWrite: [...drawn, ['any', 1, 40, tap(modeOff)]] }], ['go', { retryEnter: false }, { onWrite: [...drawn, [enter, 1, 30, tap('\u2500'.repeat(20))]] }],
  // The session ends.
  ['go', {}, { onWrite: [['any', 1, 0, ['exit']]] }], ['go', {}, { onWrite: [...drawn, ['any', 1, 600, ['exit']]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 40, ['exit']]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 0, ['exit']]] }],
  ['go', {}, { onWrite: [...drawn, [enter, 1, 3, ['exit']]], drainMs: 9 }], ['go', {}, { onWrite: [...drawn, [enter, 1, 40, ['exit', 'other']], [enter, 1, 60, thinking]] }], ['go', { retryEnter: false }, { onWrite: [...drawn, [enter, 1, 40, ['exit']]] }],
  ['go', {}, { onWrite: [...drawn, [enter, 2, 3, ['exit']]], drainMs: 9 }],
  // Given up, or too slow.
  ['go', {}, { at: [[0, ['abort']]], onWrite: taken }], ['go', {}, { at: [[3, ['abort']]], drainMs: 9 }], ['go', { leadingPackets: ['one'] }, { onWrite: [['any', 1, 0, ['abort']]] }], ['x'.repeat(3_000), {}, { onWrite: [['any', 2, 0, ['abort']]] }],
  ['go', {}, { onWrite: [['any', 1, 0, ['abort']]] }], ['go', {}, { onWrite: [...drawn, ['any', 1, 100, ['abort']]] }], ['go', {}, { onWrite: [...drawn, ['any', 1, 500, ['abort']]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 100, ['abort']]] }], ['go', {}, { onWrite: [...drawn, [enter, 1, 0, ['abort']]] }],
  ['go', { timeoutMs: 500 }, { onWrite: drawn }], ['go', { timeoutMs: 100, source: 'slow' }, { onWrite: drawn }], ['go', { timeoutMs: 500 }, { onWrite: [...drawn, ['any', 1, 400, ['abort']]] }], ['go', { timeoutMs: 1_500 }, { onWrite: drawn }], ['go', { timeoutMs: 100 }, { drainMs: 300 }], ['go', { timeoutMs: 100 }, { drainMs: 300, at: [[200, ['abort']]] }],
  ['x'.repeat(9_000), {}, { drainMs: 20_000 }], ['go', {}, { drainMs: 16_000 }],
  // A text of 100,000 characters may take longer than a short one, up to its own limit.
  ...[150, 400].map((drainMs): [string, SubmitOptions, Script] => ['x'.repeat(100_000), {}, { drainMs, onWrite: [[enter, 1, 600, thinking]] }]),
  // The agent's own check.
  ['go', {}, { verifier: [[true, 40]], onWrite: drawn }], ['go', {}, { verifier: [[false, 0]], onWrite: taken }], ['go', {}, { verifier: [['no such file', 40]], onWrite: drawn }], ['go', {}, { verifier: [['no such file', 400]], onWrite: taken }], ['go', {}, { verifier: [[true, 400]], onWrite: taken }],
  ['go', {}, { verifier: [[false, 40], [true, 40]], onWrite: drawn }], ['go', {}, { verifier: [[true, 3_500], [false, 0]], onWrite: drawn }], ['go', { allowAnyDataFallback: false }, { verifier: [[true, 0]], onWrite: [...drawn, [enter, 1, 30, redraw]] }],
  // The app's own keys are held.
  ['go', automated, { onWrite: taken }], ['go', automated, { at: [[0, open], [5_000, close], [5_000, ['event']]], onWrite: taken }], ['go', automated, { at: [[0, open], [5_000, ['exit']]] }], ['go', automated, { at: [[0, open], [5_000, ['abort']]] }], ['go', automated, { at: [[0, open], [0, ['abort']]] }],
  ['go', automated, { at: [[0, open], [1_500_000, close], [1_500_000, thinking]], onWrite: taken }], ['go', { ...automated, clearanceTimeoutMs: 800 }, { at: [[0, open]] }], ['go', { ...automated, clearanceTimeoutMs: 800 }, { screenMs: null }], ['go', { ...automated, clearanceTimeoutMs: 2_500 }, { at: [[0, ['screen', 'a choice is open']]] }],
  ['go', automated, { onWrite: [...drawn, ['any', 1, 40, open], ['any', 1, 4_000, close], ['any', 1, 4_000, ['event']], [enter, 1, 30, thinking]] }], ['go', automated, { onWrite: [...drawn, ['any', 1, 40, open]] }], ['go', { ...automated, timeoutMs: 4_000 }, { onWrite: [...drawn, ['any', 1, 40, open]] }],
  ['go', automated, { onWrite: [...drawn, ['any', 1, 40, open], ['any', 1, 4_000, ['abort']]] }], ['go', automated, { onWrite: [...drawn, ['any', 1, 40, open], ['any', 1, 4_000, ['exit']]] }], ['go', automated, { onWrite: [...drawn, [enter, 1, 40, open]] }], ['go', automated, { onWrite: [...drawn, [enter, 1, 40, open], [enter, 1, 5_000, ['exit']]] }],
  ['go', automated, { onWrite: [...drawn, [enter, 1, 40, open], [enter, 1, 5_000, close], [enter, 1, 5_000, ['ran']], [enter, 2, 40, thinking]] }], ['go', automated, { at: [[0, ['screen', 'a choice is open']], [3_500, ['screen', null]]], onWrite: taken }],
  ['go', automated, { onWrite: [...drawn, [enter, 1, 40, ['screen', 'a choice is open']]] }], ['go', { source: 'person' }, { at: [[0, open]], onWrite: taken }], ['go', automated, { screenMs: 300, onWrite: taken }], ['go', automated, { screenMs: 300, onWrite: [...drawn, ['any', 1, 1_100, ['exit']]] }],
];

const pastes: Array<[string[], Omit<PasteOnlyOptions, 'signal'>, Script]> = [
  [['one', 'two'], {}, { onWrite: drawn }], [['one', 'two'], { bracketed: false, source: 'test' }, { onWrite: drawn }], [[], {}, {}], [['x'.repeat(2_100), 'y'], {}, { drainMs: 5 }], [['one'], {}, { onWrite: [['any', 1, 100, ['exit']]] }],
  [['one'], {}, { at: [[0, ['abort']]] }], [['one', 'two'], {}, { onWrite: [['any', 1, 0, ['abort']]] }], [['one'], {}, { onWrite: [...drawn, ['any', 1, 600, ['abort']]] }], [['one'], { timeoutMs: 300 }, {}], [['one'], { timeoutMs: 300, source: 'slow' }, { onWrite: [['any', 1, 200, ['abort']]] }], [['one'], {}, { drainMs: 16_000 }],
];

const shortest: SettleInput = { idleMs: 100, capMs: 500, floorMs: 0 };
const settles: Array<[SettleInput, Script]> = [
  [shortest, {}], [shortest, { at: [[50, tap('a')]] }], [shortest, { at: [[50, tap('a')], [140, tap('b')], [250, tap('c')]] }], [shortest, { at: Array.from({ length: 9 }, (_, index): [number, Action] => [20 + index * 60, tap('a')]) }],
  [shortest, { at: [[50, tap('')], [60, tap('\x1b[?25h')], [70, tap('\x1b[?25h ')]] }], [shortest, { at: [[50, tap('a')], [90, ['exit']]] }], [shortest, { at: [[50, ['exit', 'other']]] }], [shortest, { at: [[0, ['abort']]] }], [shortest, { at: [[50, ['abort']]] }], [shortest, { at: [[50, tap('a')], [150, ['abort']]] }],
  [{ ...shortest, floorMs: 1_000 }, { at: [[50, tap('a')], [400, tap('late')]] }], [{ ...shortest, floorMs: 1_000 }, { at: [[50, tap('a')], [400, ['exit']]] }], [{ ...shortest, floorMs: 1_000 }, { at: [[50, tap('a')], [400, ['abort']]] }], [{ ...shortest, floorMs: 1_000 }, {}], [{ ...shortest, floorMs: 150 }, { at: [[50, tap('a')]] }],
  [{ ...shortest, floorMs: 1_000 }, { at: [[60, ['exit']]] }], [{ ...shortest, until: '^\\[ok\\]' }, { at: [[50, tap('\x1b[2m[ o')], [90, tap('k ]')], [150, tap('more')]] }], [{ ...shortest, until: 'never' }, { at: [[50, tap('some')]] }],
  [{ ...shortest, until: '^b' }, { at: [[50, tap(`a${'b'.repeat(8_000)}`)]] }], [{ ...shortest, until: '^b' }, { at: [[50, tap(`a${'b'.repeat(7_999)}`)]] }], [{ ...shortest, until: '^b' }, { at: [[50, tap(`\u{1F600}${'b'.repeat(7_998)}`)], [90, tap('b\u{1F600}')]] }],
];

const clearances: Array<[Array<number | null>, Script]> = [
  [[1_000], {}], [[null], {}], [[1_000], { at: [[0, open]] }], [[10_000], { at: [[0, open], [500, ['event']], [900, close], [1_500, ['event', 'other']], [2_000, ['ran']]] }], [[10_000], { at: [[0, open], [500, ['block', 'the Bash tool call has not ended']], [500, thinking], [900, close], [900, thinking]] }],
  [[10_000, 10_000], { at: [[0, open], [500, ['exit', 'other']], [600, ['exit']]] }], [[10_000, 500], { at: [[0, open], [500, ['abort']]] }], [[10_000], { at: [[0, ['screen', 'a choice']], [3_300, ['screen', null]]] }], [[2_500, 500], { at: [[0, ['screen', 'a choice']]] }],
  [[10_000], { screenMs: 400, at: [[100, ['event']], [200, open], [600, close], [600, ['event']]] }], [[10_000], { screenMs: 400, at: [[0, ['screen', 'a choice']], [600, ['event']], [700, ['event']], [900, ['screen', null]]] }], [[800], { screenMs: null, at: [[100, ['event']]] }], [[10_000, 300], { screenMs: 400, at: [[0, ['screen', 'a choice']], [200, ['abort']]] }],
  [[null], { at: [[0, open], [1_350_000, close], [1_350_000, ['event']]] }], [[null], { at: [[0, open], [700_000, ['exit']]] }], [[null, 100], { at: [[0, open], [700_000, ['abort']]] }], [[null], { screenMs: null, at: [[700_000, ['exit']]] }], [[10_000], { screenMs: 400, at: [[200, ['exit']]] }], [[1_000], { at: [[0, ['block', '']]] }],
];

const failures: Array<Parameters<typeof pasteFailureDetail>> = [
  [{ code: 'aborted' }], [{ code: 'timeout' }], [{ code: 'held' }], ...(['writing', 'enter', 'retry-enter'] as const).map((heldStage): Parameters<typeof pasteFailureDetail> => [{ code: 'held', heldStage, heldReason: 'the session exited' }]),
];

export const recordings = {
  'paste-submit': { call: submit, inputs: submits },
  'paste-submit-plain': { call: submitPlain, inputs: [['hello', { onWrite: taken }], ['hello', { onWrite: drawn }]] as Array<[string, Script]> },
  'paste-packets': { call: paste, inputs: pastes },
  'paste-failure-detail': { call: pasteFailureDetail, inputs: failures },
  'paste-output-bucket': { call: pasteOutputBucket, inputs: [0, 1, 9, 10, 49, 50, 51, 9_999].map((bytes): [number] => [bytes]) },
  'sanitize-for-paste': { call: sanitizeForPaste, inputs: ['', 'a\rb', 'a\r\nb\r\r\n', '\ta\n', '\x00\x08\x0b\x0c\x0e\x1b[31m\x1f\x7f\x80', 'caf\u00e9 \u{1F600}'].map((text): [string] => [text]) },
  'output-settle': { call: settle, inputs: settles },
  'draws-nothing': { call: drawsNothing, inputs: ['', '\x1b[?2026h', '\x1b[?2026h\x1b[?25l\x1b[?25h\x1b[?2026l', '\x1b[?2026', '\x1b[?2026h ', '\x1b[?2027h', '\x1b[?2\x1b[?25h5h', 'a'].map((text): [string] => [text]) },
  'keys-clearance': { call: clearance, inputs: clearances },
  'keys-refusals': {
    call: refusals,
    inputs: [
      [[['ask', 'one-long-id', 'open'], ['ask', 'one-long-id', 'open'], ['ask', 'one-long-id', 'other'], ['reason', 'one-long-id'], ['reason', 'one-long-id', 'now'], ['ask', 'one-long-id'], ['reason', 'one-long-id'], ['ask', 'one-long-id', 'other']]],
      [[['ask', 'one', 'open'], ['ask', 'two', 'open'], ['forget', 'one'], ['ask', 'one', 'open'], ['ask', 'two', 'open'], ['ask', 'one', ''], ['reason', 'one', '']]],
    ] as Array<Parameters<typeof refusals>>,
  },
  'prompt-drafts': {
    call: drafts,
    inputs: [
      [[['hel', 'user'], ['lo', 'user'], ['\r', 'user'], ['a\nb', 'user'], ['\x03', 'user']]], [[['abc', 'user'], ['\x7f', 'user'], ['\b\b\b\b', 'user'], ['x', 'user'], 'clear']], [[['typed', 'user'], ['by the app', 'system'], ['\x7f', 'system'], ['\r', 'system']]],
      [[['a\x1b[Ab\x1b[1;5Cc\x1bOPd\x1bxe', 'user'], ['\x1b[200~pasted\x1b[201~', 'user'], ['\x1b[12', 'user'], ['\x1bO', 'user'], ['\x1b', 'user'], ['\x1b[', 'user'], ['~', 'user']]], [[['a\tb\x00c\x15', 'user'], ['\u{1F600}', 'user'], ['\x7f', 'user'], ['\x7f', 'user'], ['caf\u00e9', 'user']]],
      [[['x'.repeat(4_095), 'user'], ['\u{1F600}yz', 'user'], ['\x7f\x7fq', 'user']]], [[['', 'user'], ['\x1b\x5bZ\x1b[\u00e9~', 'user']]],
      // Two sessions, and the first one is forgotten.
      [[['ab', 'user'], ['cd', 'user', 'two'], ['e', 'user'], ['\x1b[20', 'user', 'two'], ['f', 'user'], ['0~\r', 'user', 'two'], 'clear', ['g', 'user', 'two']]],
    ] as Array<Parameters<typeof drafts>>,
  },
  'slash-command': { call: isSlashCommand, inputs: ['/usage', '  \n/model opus', '/a:b.c-d_e\tx', '/usr/bin', '/', '/1', 'x /usage', '', '/caf\u00e9', '/go\u00a0now', '\ufeff/go', '/go\u0085', '/go\n', '/Review', '/e2e'].map((text): [string] => [text]) },
  'quick-safe-point': {
    call: safePoint,
    inputs: ([
      {}, { activity: 'thinking' }, { activity: 'idle' }, { activity: 'permission' }, { activity: 'idle', blocker: 'open' }, { activity: 'idle', shells: 1 }, { activity: 'idle', subagents: 1 }, { activity: 'idle', depth: 1 }, { activity: 'idle', depth: 0 }, { activity: 'idle', draft: 'a' }, { activity: 'idle', draft: ' \n\ufeff' }, { activity: 'thinking', draft: '\u0085' },
    ] as SafePoint[]).map((facts): [SafePoint] => [facts]),
  },
  'any-agent-working': {
    call: working,
    inputs: [[[], {}], [[['one', 'running']], {}], [[['one', 'running']], { one: 'idle' }], [[['one', 'running']], { one: 'thinking' }], [[['one', 'suspended'], ['two', 'running']], { one: 'thinking', two: 'permission' }], [[['one', 'queued'], ['two', 'running']], { two: 'thinking' }]] as Array<Parameters<typeof working>>,
  },
};

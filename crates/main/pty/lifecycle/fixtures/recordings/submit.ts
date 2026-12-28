import { EventEmitter } from 'node:events';
import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { sessionManagerReporter } from '../../../../../../src/main/pty/session-manager-report';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import type { PasteEngine } from '../../../../../../src/main/pty/paste-engine';
import { TerminalSubmit, type InjectionCommand, type SubmitKeystrokesOptions, type TypedOrigin } from '../../../../../../src/main/pty/terminal-submit';

const START = 1_700_000_000_000;
const SESSION = 'session-1-long';

/** What happens in the session. A `ts` counts from the moment it happens. */
type Action = ['event', string, string, string | null, number] | ['block', string | null] | ['exit'] | ['abort'] | ['data'];
interface Script {
  /** The session draws this long after each write. */
  draws?: number[];
  drainMs?: number;
  drainFails?: string;
  /** At these times. */
  at?: Array<[number, Action]>;
  /** So long after the nth write of a text, and in the write itself when that is 0. */
  onWrite?: Array<[string, number, number, Action]>;
  /** The write that fails, by its number, and what it says. */
  writeFails?: [number, string];
  /** The conversation shows a command so long after its first Enter. `null` for never. */
  shownAfter?: number | null;
  verifierFails?: string;
  /** How long the conversation takes to answer. */
  verifierMs?: number;
  recorderFails?: boolean;
}
type Options = Omit<SubmitKeystrokesOptions, 'verifier' | 'signal'>;

class Session extends EventEmitter {
  private taps = 0;
  private written: string[] = [];
  blocker: string | null = null;
  constructor(private time: VirtualTime, private log: (entry: string) => void, private script: Script, private abort: () => void) { super(); }

  run(action: Action): void {
    if (action[0] === 'event') this.emit('event', action[1], { ts: this.time.now + action[4], type: action[2], ...(action[3] === null ? {} : { detail: action[3] }) });
    else if (action[0] === 'block') {
      this.blocker = action[1];
      if (action[1] === null) this.emit('activity', SESSION, 'idle');
    } else if (action[0] === 'exit') this.emit('exit', SESSION);
    else if (action[0] === 'abort') this.abort();
    else this.emit('data-tap', SESSION, 'drawn');
  }

  markUserInput(sessionId: string, options?: { messageSent?: boolean }): void { this.log(`user input ${sessionId} ${options?.messageSent ?? false}`); }
  markSystemSubmit(sessionId: string): void { this.log(`system submit ${sessionId}`); }
  automatedKeysBlocker(): string | null { return this.blocker; }
  automatedKeysScreenBlocker(): Promise<null> { return Promise.resolve(null); }
  drain(): Promise<void> {
    this.log('drain');
    return new Promise((resolve, reject) => {
      setTimeout(() => (this.script.drainFails ? reject(new Error(this.script.drainFails)) : resolve()), this.script.drainMs ?? 3);
    });
  }

  subscribeDataTap(sessionId: string): () => void {
    if ((this.taps += 1) === 1) this.log(`tap ${sessionId}`);
    return () => { if ((this.taps -= 1) === 0) this.log('tap ends'); };
  }

  write(sessionId: string, data: string): void {
    this.written.push(data);
    this.log(`write ${sessionId} ${JSON.stringify(data)}`);
    if (this.script.writeFails?.[0] === this.written.length) throw new Error(this.script.writeFails[1]);
    for (const delay of this.script.draws ?? [20]) setTimeout(() => this.run(['data']), delay);
    const count = this.written.filter((text) => text === data).length;
    for (const [text, nth, delay, action] of this.script.onWrite ?? []) {
      if (text !== data || nth !== count) continue;
      if (delay === 0) this.run(action);
      else setTimeout(() => this.run(action), delay);
    }
  }
}

/** Runs `body` on the clock until it ends, with everything it logs. */
const played = async (script: Script, body: (submit: TerminalSubmit, signal: AbortSignal, log: (entry: string) => void) => Promise<unknown>) => {
  const time = new VirtualTime();
  const restore = time.install();
  const real = { warn: console.warn, log: console.log, error: console.error };
  const realReport = sessionManagerReporter.report;
  const calls: string[] = [];
  try {
    time.now = START;
    time.advance(0);
    const log = (entry: string) => { calls.push(`${time.now - START} ${entry}`); };
    const line = (...parts: unknown[]) => { if (!String(parts[0]).startsWith('[automated-keys]')) log(parts.map(String).join(' ')); };
    Object.assign(console, { warn: line, log: line, error: line });
    sessionManagerReporter.report = (error, options) => { log(`report ${options?.tags?.stage} ${(error as Error).name}`); return true; };
    const controller = new AbortController();
    const session = new Session(time, log, script, () => controller.abort());
    const record = (name: string) => (sessionId: string, text: string) => {
      log(`${name} ${sessionId} ${text}`);
      if (script.recorderFails) throw new TypeError('disk full');
    };
    const engine: PasteEngine = {
      pasteAndSubmit: async (sessionId, text, options) => {
        log(`paste and submit ${sessionId} ${text} ${JSON.stringify(options)}`);
        if (script.writeFails) throw new Error(script.writeFails[1]);
      },
      paste: async (sessionId, packets, options) => { log(`paste ${sessionId} ${JSON.stringify(packets)} ${JSON.stringify(options)}`); },
    };
    const submit = new TerminalSubmit(session as unknown as SessionManager, engine, record('typed'), record('not delivered'));
    let answer: unknown;
    for (const [delay, action] of script.at ?? []) {
      if (delay === 0) session.run(action);
      else setTimeout(() => session.run(action), delay);
    }
    const running = body(submit, controller.signal, log).then((result) => { answer = { result: result ?? null }; }, (error: Error) => { answer = { fails: error.message }; });
    for (let step = 0; answer === undefined && step < 200_000; step += 1) await time.advanceAsync(1);
    await running;
    return { answer, calls, listeners: session.eventNames().reduce((count, name) => count + session.listenerCount(name), 0) };
  } finally {
    sessionManagerReporter.report = realReport;
    Object.assign(console, real);
    restore();
  }
};

const keystrokes = (commands: Array<string | InjectionCommand>, options: Options, script: Script) => played(script, (submit, signal, log) => {
  const asked = new Set<string>();
  const verifier = async (command: string, sentAt: number, mode: string) => {
    const question = `asks for ${command} as ${mode} since ${sentAt - START}`;
    if (!asked.has(question)) log(question);
    asked.add(question);
    if (script.verifierMs) await new Promise((resolve) => { setTimeout(resolve, script.verifierMs); });
    if (script.verifierFails) throw new Error(script.verifierFails);
    return script.shownAfter !== null && Date.now() >= sentAt + (script.shownAfter ?? 0);
  };
  return submit.submitKeystrokes(SESSION, commands, { ...options, signal, ...(script.shownAfter === undefined && !script.verifierFails ? {} : { verifier }) });
});

const content = (text: string, origin: TypedOrigin | null, script: Script) => played(script, async (submit) => {
  await submit.submitContent(SESSION, text, { ...(origin ? { origin } : {}), bracketed: true, source: 'test' });
  await submit.pasteContent(SESSION, ['one', text], { source: 'test' });
});

const plain = (text: string, verify: InjectionCommand['verify'] = 'submitted'): InjectionCommand => ({ text, verify });
const hook = (type: string, detail: string | null = null, offset = 0, session = SESSION): Action => ['event', session, type, detail, offset];
const open: Action = ['block', 'a permission prompt is open'];
const never: Script = { shownAfter: null };
const carryOn = [plain('carry on')];

const stories: Array<[Array<string | InjectionCommand>, Options, Script]> = [
  // What is typed, and when.
  [['/test'], {}, {}], [['review the diff'], { source: 'test' }, {}], [['/model opus', '/effort high', 'go'], {}, { draws: [10, 100, 300] }],
  [['line\none\rtwo\tthree', '', '  \n\t', ' a  b '], {}, {}], [['', '   '], { pendingDraft: 'kept' }, {}], [[], {}, {}],
  [['\u{1F600} caf\u00e9'], {}, { draws: [] }], [['go'], {}, { draws: Array.from({ length: 40 }, (_, index) => index * 50) }], [['go'], {}, { drainMs: 700 }],
  // The prompt before it.
  [['/go'], { pendingDraft: 'instead can we' }, {}], [['/go'], { freshlySpawned: true }, {}], [['/go'], { freshlySpawned: true, pendingDraft: '' }, {}], [['/go'], { freshlySpawned: true, pendingDraft: 'draft' }, {}],
  [['/go'], { sendCtrlC: false, pendingDraft: 'draft' }, {}], [['/go'], { sendCtrlC: true, freshlySpawned: true }, {}], [['/go'], { interruptingTurn: true }, {}],
  // The conversation shows it at once, late, or never.
  [[plain('/model opus', 'command-match'), plain('/code-review'), plain('/x', 'none')], {}, { shownAfter: 0 }], [[plain('/x', 'none'), '/y'], {}, { shownAfter: 0 }],
  [[plain('/go')], {}, { shownAfter: 450 }], [carryOn, {}, { shownAfter: 900 }], [carryOn, {}, { shownAfter: 2_300 }], [carryOn, {}, { shownAfter: 11_000 }],
  [[plain('/go'), plain('next')], { source: 'task:abcd1234' }, never], [[plain('/hello'), plain('/hello')], {}, { shownAfter: 30 }], [carryOn, { origin: 'person' }, never],
  [carryOn, {}, {}], [[plain('/go')], { interruptingTurn: true }, never],
  // The prompt hook.
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 30, hook('prompt')]] }], [carryOn, {}, { ...never, onWrite: [['\r', 5, 5_000, hook('prompt')]] }], [carryOn, {}, { ...never, onWrite: [['\r', 5, 10_500, hook('prompt')]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 30, hook('prompt', 'pty-activity')]] }], [carryOn, {}, { ...never, onWrite: [['\r', 1, 30, hook('prompt', null, 0, 'other')]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 30, hook('prompt', null, -31)]] }], [carryOn, {}, { ...never, onWrite: [['\r', 1, 30, hook('prompt', 'a text', -30)]] }],
  [[plain('/effort high', 'command-match')], {}, { ...never, onWrite: [['\r', 1, 30, hook('prompt')]] }],
  [carryOn, { pendingDraft: 'draft' }, { ...never, onWrite: [['\r', 1, 0, hook('prompt')]] }], [carryOn, { sendCtrlC: false, pendingDraft: 'draft' }, { ...never, onWrite: [['\r', 1, 0, hook('prompt')]] }],
  // An Enter that met a permission prompt.
  [[...carryOn, plain('more')], {}, { ...never, onWrite: [['\r', 1, 40, hook('idle', 'permission', -90)]] }], [['carry on', 'more'], {}, { onWrite: [['\r', 1, 40, hook('idle', 'permission', -90)]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 40, hook('idle', 'permission', 61)]] }], [carryOn, {}, { ...never, onWrite: [['\r', 1, 40, hook('idle', 'permission', 60)]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 40, hook('idle', 'permission')], ['\r', 1, 60, hook('prompt')]] }], [carryOn, {}, { ...never, onWrite: [['\r', 1, 40, hook('idle', 'timeout')]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 5, 2_000, hook('idle', 'permission', -2_000)]] }], [carryOn, {}, { ...never, onWrite: [['\r', 5, 2_001, hook('idle', 'permission', -2_001)]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 2, 100, hook('idle', 'permission', -5_000)]] }], [carryOn, {}, { shownAfter: 600, onWrite: [['\r', 2, 100, hook('idle', 'permission', -5_000)]] }],
  [carryOn, { sendCtrlC: false, pendingDraft: 'draft' }, { ...never, onWrite: [['\r', 1, 40, hook('idle', 'permission')], ['\r', 1, 60, hook('prompt')]] }],
  [['carry on'], {}, { onWrite: [['carry on', 1, 30, hook('idle', 'permission')]] }],
  // Keys that are held.
  [carryOn, {}, { shownAfter: 0, at: [[0, open], [1_000, ['block', null]]] }], [carryOn, {}, { shownAfter: 0, at: [[0, open], [1_000, ['exit']]] }], [carryOn, { origin: 'person' }, { at: [[0, open], [1_000, ['exit']]] }],
  [['/test'], {}, { onWrite: [['/test', 1, 10, open]], at: [[5_000, ['exit']]] }], [['/test'], { pendingDraft: 'draft' }, { onWrite: [['\x1b', 1, 0, open]], at: [[5_000, ['exit']]] }],
  [['/test'], {}, { onWrite: [['\x1b', 1, 0, open]], at: [[5_000, ['block', null]]] }], [[plain('one'), plain('two'), plain('one')], {}, { shownAfter: 10, onWrite: [['two', 1, 10, open]], at: [[5_000, ['exit']]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 0, open], ['\r', 1, 3_000, ['exit']]] }], [['go'], {}, { onWrite: [['go', 1, 30, ['exit']]] }],
  // Given up.
  [['/effort high', 'carry on'], { source: 'task:abcd1234' }, { at: [[0, ['abort']]] }], [['/effort high', 'carry on'], {}, { at: [[50, ['abort']]] }], [['/effort high', 'carry on'], { pendingDraft: 'draft' }, { onWrite: [['\r', 1, 0, ['abort']]] }],
  [carryOn, {}, { ...never, onWrite: [['\r', 1, 0, ['abort']]] }], [carryOn, {}, { ...never, onWrite: [['\r', 1, 100, ['abort']]] }], [[...carryOn, plain('more')], {}, { ...never, onWrite: [['more', 1, 1, ['abort']]] }],
  [['go'], {}, { at: [[0, open], [700, ['abort']]] }], [['go'], {}, { onWrite: [['go', 1, 30, open]], at: [[2_000, ['abort']]] }], [['go'], {}, { drainMs: 50, at: [[10, ['abort']]] }],
  // What fails.
  [['first', 'second'], {}, { writeFails: [1, 'pty gone'] }], [['first', 'second'], { pendingDraft: 'draft' }, { writeFails: [3, 'pty gone'] }], [['first'], { origin: 'person' }, { writeFails: [2, 'pty gone'] }], [['first'], {}, { writeFails: [2, 'the write was aborted'] }],
  [carryOn, {}, { verifierFails: 'no such file' }], [carryOn, {}, { verifierFails: 'The operation was aborted' }], [carryOn, {}, { verifierFails: 'Aborted' }],
  [['go'], {}, { recorderFails: true }], [['go'], {}, { recorderFails: true, writeFails: [1, 'pty gone'] }],
  [['go', 'more'], {}, { drainFails: 'host lost' }], [['go'], {}, { drainFails: 'the wait was aborted' }],
  // A conversation that is slow to answer.
  [carryOn, {}, { shownAfter: 0, verifierMs: 300 }], [carryOn, {}, { ...never, verifierMs: 300, onWrite: [['\r', 1, 100, ['abort']]] }], [carryOn, {}, { ...never, verifierMs: 300, onWrite: [['\r', 1, 100, hook('prompt')]] }],
  // Held between the text and its Enter during a turn.
  ...([['block', null], ['exit']] as Action[]).map((ending): (typeof stories)[number] => [['/go'], { interruptingTurn: true }, { onWrite: [['/go', 1, 10, open]], at: [[5_000, ending]] }]),
];

const contents: Array<[string, TypedOrigin | null, Script]> = [
  ['hello world', null, {}], ['hello', 'kangentic', {}], ['Looks great, signed off', 'person', {}], ['column message', null, { writeFails: [1, 'paste failed'] }], ['mine', 'person', { writeFails: [1, 'paste failed'] }],
  ['go', null, { recorderFails: true }], ['go', null, { recorderFails: true, writeFails: [1, 'paste failed'] }],
];

export const recordings = {
  'submit-keystrokes': { call: keystrokes, inputs: stories },
  'submit-content': { call: content, inputs: contents },
};

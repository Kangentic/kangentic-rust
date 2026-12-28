// Waiting for a turn, and typing commands when it is over: lists of steps on a session manager of the
// recording's own, on a clock that is moved by hand.
import type { ActivityState } from '../../../../../../src/shared/types';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import type { InjectionCommand, SubmitKeystrokesResult, TerminalSubmit } from '../../../../../../src/main/pty/terminal-submit';
import { TerminalSubmitScheduler } from '../../../../../../src/main/transition-engine/terminal-submit-scheduler';
import { waitForTurnCompletion, type TurnCompletionOptions } from '../../../../../../src/main/transition-engine/turn-completion';
import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';

/** `answers` are the verifier's, one per question. The last one stays. */
interface Options {
  freshlySpawned?: boolean;
  mode?: 'immediate' | 'deferred';
  timeoutMs?: number;
  answers?: Array<boolean | 'throws'>;
  escalate?: boolean | 'throws';
}

type Submission = SubmitKeystrokesResult | { throws: string };

type Step =
  | ['wait', number]
  | ['emit', 'activity', string, ActivityState]
  | ['emit', 'session-changed', string, string]
  | ['emit', 'output-seen' | 'exit', string]
  | ['status', string, string | null]
  | ['launching', string, boolean]
  | ['launched', string, boolean]
  | ['held', boolean]
  | ['draft', string | null]
  /** What the next submission comes to, and how long it takes. */
  | ['submission', number, Submission]
  | ['schedule', string, InjectionCommand[], Options, string?]
  | ['cancel']
  | ['cancelAll']
  | ['pending']
  | ['idle', number]
  | ['abortIdle']
  | ['turn', Omit<TurnCompletionOptions, 'signal'>]
  | ['abortTurn']
  /** One after the other, with nothing else in between. */
  | ['atOnce', ...Step[]];

const TASK = 'task-1234567890';

class Sessions {
  readonly activity: Record<string, ActivityState> = {};
  readonly status = new Map<string, string>([['session-1', 'running']]);
  readonly launching = new Set<string>();
  readonly launches = new Map<string, Array<(launched: boolean) => void>>();
  held = false;
  draft: string | null = null;
  private listeners: Array<[string, (...values: never[]) => void]> = [];

  constructor(private readonly log: (...entry: unknown[]) => void) {}

  getActivityCache = () => this.activity;
  isTurnHeldByBackgroundWork = () => this.held;
  getSession = (id: string) => (this.status.has(id) ? { id, status: this.status.get(id) } : undefined);
  isAgentLaunching = (id: string) => this.launching.has(id);
  on = (event: string, listener: (...values: never[]) => void) => void this.listeners.push([event, listener]);
  off = (event: string, listener: (...values: never[]) => void) => {
    this.listeners = this.listeners.filter((entry) => entry[0] !== event || entry[1] !== listener);
  };
  listening = () => this.listeners.length;

  readPendingDraft = async (id: string) => {
    this.log('read-draft', id);
    if (this.draft === 'throws') throw new Error('the terminal is gone');
    return this.draft;
  };

  awaitAgentLaunched = (id: string, timeoutMs: number, signal: AbortSignal) => {
    this.log('await-launched', id, timeoutMs);
    return new Promise<boolean>((resolve) => {
      signal.addEventListener('abort', () => void Promise.resolve().then(() => { this.log('stopped-waiting', id); resolve(false); }), { once: true });
      this.launches.set(id, [...(this.launches.get(id) ?? []), resolve]);
    });
  };

  emit(event: string, id: string, value?: string): void {
    if (event === 'activity') this.activity[id] = value as ActivityState;
    if (event === 'session-changed') this.status.set(id, value as string);
    const payload = event === 'session-changed' ? { status: value } : value;
    for (const [of, listener] of [...this.listeners]) if (of === event) (listener as (...values: unknown[]) => void)(id, payload);
  }
}

async function story(steps: Step[]): Promise<unknown[]> {
  const time = new VirtualTime();
  const restore = time.install();
  const recorded: unknown[] = [];
  const log = (...entry: unknown[]) => void recorded.push([time.now, ...entry]);
  const sessions = new Sessions(log);
  const submissions: Array<[number, Submission]> = [];
  const keystrokes = {
    submitKeystrokes: async (id: string, commands: InjectionCommand[], options: Parameters<TerminalSubmit['submitKeystrokes']>[2]) => {
      log('type', id, commands, {
        freshlySpawned: options?.freshlySpawned ?? false,
        pendingDraft: options?.pendingDraft ?? null,
        interruptingTurn: options?.interruptingTurn ?? false,
        verifies: Boolean(options?.verifier),
        source: options?.source,
      });
      const [delay, submission] = submissions.shift() ?? [0, confirmed(...commands.map((command) => command.text))];
      const signal = options?.signal as AbortSignal;
      const aborted = delay > 0 && await new Promise<boolean>((resolve) => {
        const timer = setTimeout(() => resolve(false), delay);
        signal.addEventListener('abort', () => { clearTimeout(timer); resolve(true); }, { once: true });
      });
      if (aborted) return result({ outcome: 'aborted' });
      if ('throws' in submission) throw new Error(submission.throws);
      return submission;
    },
  };
  const scheduler = new TerminalSubmitScheduler(sessions as unknown as SessionManager, keystrokes as unknown as TerminalSubmit);
  const [turn, idle] = [new AbortController(), new AbortController()];
  const scheduled = (options: Options) => {
    const answers = [...(options.answers ?? [])];
    return {
      freshlySpawned: options.freshlySpawned,
      mode: options.mode,
      timeoutMs: options.timeoutMs,
      verifier: options.answers && (async (text: string, sentAt: number, mode: string) => {
        log('verify', text, sentAt, mode);
        const answer = answers.length > 1 ? answers.shift() : answers[0];
        if (answer === 'throws') throw new Error('no transcript');
        return answer as boolean;
      }),
      escalate: options.escalate === undefined ? undefined : async (texts: string[]) => {
        log('restart', texts);
        if (options.escalate === 'throws') throw new Error('no free slot');
        return options.escalate as boolean;
      },
      onOutcome: (report: unknown) => log('report', report),
    };
  };
  const run = (step: Step): void => {
    switch (step[0]) {
      case 'emit': return sessions.emit(step[1], step[2], step[3]);
      case 'status': return void (step[2] === null ? sessions.status.delete(step[1]) : sessions.status.set(step[1], step[2]));
      case 'launching': return void (step[2] ? sessions.launching.add(step[1]) : sessions.launching.delete(step[1]));
      case 'launched': {
        sessions.launching.delete(step[1]);
        const waiting = sessions.launches.get(step[1]) ?? [];
        sessions.launches.delete(step[1]);
        return waiting.forEach((resolve) => resolve(step[2]));
      }
      case 'held': sessions.held = step[1]; return undefined;
      case 'draft': sessions.draft = step[1]; return undefined;
      case 'submission': return void submissions.push([step[1], step[2]]);
      case 'schedule': return scheduler.scheduleKeystrokes(step[4] ?? TASK, step[1], step[2], scheduled(step[3]));
      case 'cancel': return scheduler.cancel(TASK);
      case 'cancelAll': return scheduler.cancelAll();
      case 'pending': return log('pending', scheduler.hasPending(TASK));
      case 'idle': return void scheduler.awaitIdle(TASK, step[1], idle.signal).then((answer) => log('idle', answer));
      case 'abortIdle': return idle.abort();
      case 'turn': return void waitForTurnCompletion(sessions as unknown as SessionManager, 'session-1', { ...step[1], signal: turn.signal })
        .then((answer) => log('turn', answer, sessions.listening()));
      case 'abortTurn': return turn.abort();
      case 'atOnce': return step.slice(1).forEach((each) => run(each as Step));
      default: return undefined;
    }
  };
  try {
    await time.advanceAsync(1_000);
    for (const step of steps) {
      if (step[0] === 'wait') await time.advanceAsync(step[1]);
      else {
        run(step);
        await time.advanceAsync(0);
      }
    }
    log('end', scheduler.hasPending(TASK), sessions.listening());
  } finally {
    restore();
  }
  return recorded;
}

const result = (fields: Partial<SubmitKeystrokesResult>): SubmitKeystrokesResult =>
  ({ outcome: 'confirmed', unconfirmedCommands: [], deliveries: [], discardedDraft: null, interruptedTurn: false, ...fields });
const delivered = (text: string, confirmedAlready: boolean, firstSentAt: number | null = 1_000) => ({ text, firstSentAt, confirmed: confirmedAlready });
const confirmed = (...texts: string[]) => result({ deliveries: texts.map((text) => delivered(text, true)) });
const unseen = (...texts: string[]) => result({ outcome: 'failed', unconfirmedCommands: texts, deliveries: texts.map((text) => delivered(text, false)) });

const command = (text: string, fields: Partial<InjectionCommand> = {}): InjectionCommand => ({ text, verify: 'submitted', ...fields });
const activity = (state: ActivityState, session = 'session-1'): Step => ['emit', 'activity', session, state];
const send = (text: string, options: Options = {}, session = 'session-1'): Step => ['schedule', session, [command(text)], options];
const output: Step = ['emit', 'output-seen', 'session-1'];
const exit: Step = ['emit', 'exit', 'session-1'];
const atOnce = (...steps: Step[]): Step => ['atOnce', ...steps];
const LONG: Step = ['wait', 600_000];
const FRESH: Options = { freshlySpawned: true };
const DEFERRED: Options = { mode: 'deferred' };
/** A command that was typed and not seen, whose agent may be restarted. */
const lost = (options: Options, ...steps: Step[]): Step[] =>
  [activity('thinking'), ['submission', 100, unseen('/review')], send('/review', options), ['wait', 100], ...steps];

const TURNS: Step[][] = [
  [activity('idle'), ['turn', {}], ['wait', 1_499], ['wait', 1]],
  [['turn', {}], ['wait', 5_000], activity('idle'), ['wait', 1]],
  [activity('thinking'), ['turn', {}], ['wait', 3_000], output, ['wait', 1_000], activity('idle'), ['wait', 499], ['wait', 1]],
  [activity('idle'), ['turn', {}], ['wait', 1_000], output, ['wait', 1_000], activity('thinking'), ['wait', 9_000], activity('idle'), ['wait', 5]],
  [activity('idle'), ['turn', { quietMs: 0 }]],
  [activity('idle'), ['turn', { quietMs: 200 }], ['emit', 'output-seen', 'session-2'], ['wait', 200]],
  [activity('thinking'), ['turn', { timeoutMs: 4_000 }], activity('idle', 'session-2'), ['emit', 'exit', 'session-2'], ['wait', 4_000]],
  [activity('thinking'), ['turn', {}], ['wait', 119_999], ['wait', 1], LONG],
  [activity('thinking'), ['turn', {}], ['wait', 10], exit],
  [activity('idle'), ['turn', {}], ['wait', 10], ['abortTurn']],
  [['abortTurn'], ['turn', {}]],
  [activity('permission'), ['turn', { timeoutMs: 3_000 }], ['wait', 3_000]],
  [activity('thinking'), ['held', true], ['turn', { timeoutMs: 3_000 }], ['wait', 3_000]],
  [activity('thinking'), ['held', true], ['turn', { acceptHeld: true }], ['wait', 1_500]],
  [activity('thinking'), ['turn', { acceptHeld: true }], ['wait', 5_000], ['held', true], ['wait', 5_000], output, ['wait', 1_500]],
  [activity('thinking'), ['held', true], ['turn', { acceptHeld: true, timeoutMs: 9_000 }], ['wait', 1_000], ['held', false], ['wait', 8_000]],
  // Idle, and its terminal goes on drawing.
  [activity('idle'), ['turn', { idleWithoutQuietMs: 3_000 }], ...Array.from({ length: 5 }, (): Step[] => [['wait', 700], output]).flat()],
  [activity('idle'), ['turn', { idleWithoutQuietMs: 2_000, timeoutMs: 9_000 }], ['wait', 700], output, ['wait', 700], activity('thinking'), ['wait', 700], activity('idle'), output, ['wait', 1_000], output, ['wait', 999], ['wait', 1]],
  [activity('idle'), ['turn', { idleWithoutQuietMs: 500 }], ['wait', 500]],
  // The first of two events wins.
  [activity('thinking'), ['turn', {}], ['wait', 2_000], atOnce(activity('idle'), ['abortTurn'])],
  [activity('thinking'), ['turn', {}], ['wait', 2_000], atOnce(activity('idle'), activity('thinking'))],
  [activity('thinking'), ['turn', {}], atOnce(exit, ['abortTurn'])],
  [activity('thinking'), ['turn', {}], ['wait', 2_000], atOnce(['abortTurn'], activity('idle'), exit)],
  [activity('thinking'), ['turn', {}], ['wait', 2_000], atOnce(exit, activity('idle'))],
  [activity('idle'), atOnce(['turn', {}], exit, ['abortTurn'])],
];

const SCHEDULES: Step[][] = [
  // At once.
  [send('/review')],
  [['schedule', 'session-1', [], {}]],
  [['schedule', 'session-1', [command('/model opus', { verify: 'command-match' }), command('go')], { answers: [true] }]],
  [['draft', 'half a thought'], activity('thinking'), ['submission', 50, result({ outcome: 'unconfirmed', discardedDraft: 'half a thought', interruptedTurn: true, deliveries: [delivered('go', false)] })], send('go'), ['pending'], ['wait', 50], ['pending']],
  [['status', 'session-1', null], send('go')],
  [['draft', 'throws'], send('go')],
  [['submission', 0, { throws: 'The operation was aborted' }], send('go')],
  [['submission', 0, result({ outcome: 'failed', heldBy: 'a permission prompt is open', unconfirmedCommands: ['go'] })], send('go', { escalate: true })],
  [['submission', 0, result({ outcome: 'failed', heldBy: 'a permission prompt is open', unconfirmedCommands: ['go'], deliveries: [delivered('first', true)] })], send('go')],
  [['submission', 0, result({ outcome: 'confirmed', reachedPermissionPrompt: true, deliveries: [delivered('go', true)] })], send('go')],
  [['submission', 0, result({ outcome: 'aborted', unconfirmedCommands: ['go'], deliveries: [delivered('go', false)] })], send('go')],
  // One after the other.
  [['submission', 100, confirmed('a')], ['submission', 100, confirmed('b')], send('a'), send('b'), send('c', DEFERRED, 'session-2'), ['status', 'session-2', 'running'], ['wait', 100], ['wait', 100], ['pending']],
  [['status', 'session-2', 'running'], ['submission', 100, confirmed('a')], send('a'), send('b', {}, 'session-2'), ['wait', 100]],
  [['submission', 100, confirmed('a')], send('a'), send('b'), send('c'), ['cancel'], ['pending'], send('d')],
  [['submission', 100, confirmed('a')], send('a'), send('b'), ['cancelAll'], ['pending']],
  [['submission', 100, confirmed('a')], send('a'), send('new', FRESH), ['wait', 50], activity('thinking')],
  // The agent is still starting in its terminal.
  [['launching', 'session-1', true], send('a'), send('b'), send('c', DEFERRED), ['pending'], activity('idle'), ['launched', 'session-1', true], ['wait', 1_500]],
  [['launching', 'session-1', true], send('a', { timeoutMs: 5_000 }), ['launched', 'session-1', false]],
  [['launching', 'session-1', true], send('a'), send('b'), ['status', 'session-1', 'exited'], ['launched', 'session-1', false]],
  [['launching', 'session-1', true], send('a'), ['status', 'session-1', null], ['launched', 'session-1', false]],
  [['launching', 'session-1', true], send('a'), send('b'), ['cancel'], ['launched', 'session-1', true]],
  [['launching', 'session-1', true], send('a'), ['cancelAll'], ['launched', 'session-1', true]],
  [['launching', 'session-1', true], send('a'), send('new', FRESH), ['launched', 'session-1', true], activity('thinking')],
  [['launching', 'session-1', true], ['status', 'session-2', 'running'], send('a'), send('b', {}, 'session-2'), ['launched', 'session-1', true]],
  [['launching', 'session-1', true], activity('thinking'), send('a', DEFERRED), ['launched', 'session-1', true], ['wait', 5_000], activity('idle')],
  // An agent that was just started.
  [send('go', FRESH), ['wait', 500], activity('thinking', 'session-2'), activity('thinking')],
  [send('go', FRESH), activity('idle')],
  [send('go', FRESH), activity('permission'), ['wait', 29_000], ['wait', 1_000]],
  [send('go', { ...FRESH, timeoutMs: 10_000 }), ['wait', 9_999], ['wait', 1], LONG],
  [send('go', { ...FRESH, timeoutMs: 30_000 }), ['wait', 30_000], LONG],
  [send('go', FRESH), exit, activity('idle')],
  [send('go', FRESH), send('newer', FRESH), activity('idle')],
  [send('go', FRESH), ['cancel'], activity('idle'), LONG],
  [send('go', FRESH), ['cancelAll'], activity('idle'), LONG],
  [send('go', FRESH), ['submission', 100, confirmed('x')], send('x'), ['wait', 10], activity('idle'), ['wait', 200]],
  [send('go', FRESH), ['submission', 100, confirmed('x')], send('x'), exit, ['wait', 200]],
  // A session that waits for a free place.
  [['status', 'session-1', 'queued'], send('go'), activity('idle'), activity('thinking'), LONG, ['emit', 'session-changed', 'session-1', 'running'], activity('thinking'), ['wait', 10], activity('idle')],
  [['status', 'session-1', 'queued'], send('go'), ['emit', 'session-changed', 'session-1', 'suspended'], activity('idle')],
  [['status', 'session-1', 'queued'], send('go'), ['emit', 'session-changed', 'session-1', 'exited'], exit],
  [['status', 'session-1', 'queued'], send('go'), ['emit', 'session-changed', 'session-2', 'exited'], ['emit', 'exit', 'session-2'], ['emit', 'session-changed', 'session-1', 'queued'], ['emit', 'session-changed', 'session-1', 'running'], ['emit', 'session-changed', 'session-1', 'exited'], ['wait', 30_000], LONG],
  [['status', 'session-1', 'queued'], send('go'), exit],
  // After the turn.
  [activity('thinking'), send('go', DEFERRED), ['wait', 5_000], ['pending'], activity('idle'), ['wait', 1_500]],
  [activity('idle'), send('go', DEFERRED), ['wait', 1_500]],
  [activity('thinking'), send('go', DEFERRED), send('newer', DEFERRED), activity('idle'), ['wait', 1_500]],
  [activity('thinking'), send('go', DEFERRED), send('now'), ['wait', 100], activity('idle'), ['wait', 1_500]],
  [activity('thinking'), send('go', { ...DEFERRED, timeoutMs: 4_000 }), ['wait', 4_000]],
  [activity('thinking'), send('go', DEFERRED), exit],
  [activity('thinking'), send('go', DEFERRED), ['cancel'], activity('idle'), LONG],
  [activity('thinking'), send('go', DEFERRED), ['cancelAll'], activity('idle'), LONG],
  // Not confirmed.
  lost({}),
  lost({ escalate: true }, activity('idle'), ['wait', 1_500]),
  lost({ escalate: false }, activity('idle'), ['wait', 1_500]),
  lost({ escalate: 'throws' }, activity('idle'), ['wait', 1_500]),
  lost({ escalate: true }, exit),
  lost({ escalate: true }, LONG),
  lost({ escalate: true }, ['wait', 10], ['cancel']),
  lost({ escalate: true, answers: [true] }),
  lost({ escalate: true, answers: [false, false, 'throws', true] }, ['wait', 2_999], ['wait', 1]),
  lost({ escalate: true, answers: [false] }, activity('idle'), ['wait', 1_500]),
  lost({ escalate: true, answers: [false, false, true] }, activity('idle'), ['wait', 1_500]),
  [['submission', 0, unseen('/a', 'b', 'b', '/c')], ['schedule', 'session-1', [command('/a', { verify: 'command-match' }), command('b'), command('b'), command('/c', { escalatable: false }), command('d', { escalatable: true })], { escalate: true, answers: [true] }]],
  [['submission', 0, unseen('/a', 'b')], ['schedule', 'session-1', [command('/a', { verify: 'none' }), command('b')], { escalate: true, answers: [true] }]],
  [['submission', 0, unseen('/a')], ['schedule', 'session-1', [command('/a', { escalatable: false })], { escalate: true, answers: [true] }]],
  [activity('idle'), ['submission', 0, result({ outcome: 'failed', unconfirmedCommands: ['a', 'b'], deliveries: [delivered('a', false), delivered('b', false, null)] })], ['schedule', 'session-1', [command('a'), command('b')], { escalate: true, answers: [true] }], ['wait', 1_500]],
  // Both were typed twice and only one was seen.
  [['submission', 0, result({ outcome: 'failed', unconfirmedCommands: ['b'], deliveries: [delivered('b', true), delivered('b', false)] })], ['schedule', 'session-1', [command('b'), command('b')], { escalate: true, answers: [true] }]],
  [activity('idle'), ['submission', 0, unseen('a', 'b')], ['schedule', 'session-1', [command('a'), command('b')], { escalate: true, answers: [true, false] }], ['wait', 1_500]],
  lost({ escalate: true, answers: [false, false, 'throws'] }, activity('idle'), ['wait', 1_500]),
  [['submission', 0, result({ outcome: 'failed', reachedPermissionPrompt: true, unconfirmedCommands: ['go'], deliveries: [delivered('go', false)] })], send('go', { escalate: true })],
  [['submission', 0, result({ outcome: 'failed', heldBy: 'a question is open', reachedPermissionPrompt: true, unconfirmedCommands: ['go'] })], send('go')],
  [['submission', 0, result({ outcome: 'failed', heldBy: '', unconfirmedCommands: ['go'] })], send('go')],
  // Two things at once.
  lost({ escalate: true }, atOnce(exit, ['cancel'])),
  lost({ escalate: true }, ['wait', 2_000], atOnce(activity('idle'), ['cancel'])),
  lost({ escalate: true }, ['wait', 2_000], atOnce(['cancel'], activity('idle'))),
  [atOnce(['submission', 100, confirmed('a')], send('a'), send('b')), atOnce(['cancel'], send('d'), ['pending'])],
  [activity('thinking'), send('go', DEFERRED), ['wait', 2_000], atOnce(activity('idle'), ['cancel'])],
  [activity('thinking'), send('go', DEFERRED), ['wait', 2_000], atOnce(activity('idle'), ['submission', 100, confirmed('now')], send('now'), send('later')), ['wait', 100], ['pending']],
  // One that was waiting starts while another is typed, and takes its place.
  [activity('thinking'), send('go', DEFERRED), ['submission', 5_000, confirmed('now')], send('now'), activity('idle'), ['wait', 1_500], ['pending'], ['wait', 5_000]],
  [send('go', FRESH), ['submission', 100, confirmed('x')], send('x'), send('y'), activity('idle'), ['cancel'], ['wait', 200], ['pending']],
  // A new agent does not wait for a turn, and a session that waits for a place takes the last one.
  [activity('thinking'), send('go', { ...FRESH, mode: 'deferred' }), activity('thinking')],
  [['status', 'session-1', 'queued'], send('a'), send('b'), ['emit', 'session-changed', 'session-1', 'running'], activity('idle')],
  // The app ends while three tasks are typed to.
  [
    ...(['c', 'a', 'b'].flatMap((name): Step[] => [['submission', 100, confirmed(name)], ['schedule', 'session-1', [command(name)], {}, `task-${name}`]])),
    ['cancelAll'],
  ],
  // Waiting until nothing is left.
  [['idle', 1_000]],
  [['submission', 250, confirmed('go')], send('go'), ['idle', 1_000], ['wait', 1_000]],
  [['submission', 2_000, confirmed('go')], send('go'), ['idle', 350], ['wait', 1_000]],
  [['submission', 2_000, confirmed('go')], send('go'), ['idle', 1_000], ['wait', 50], ['abortIdle']],
  [['submission', 2_000, confirmed('go')], send('go'), ['idle', 0], ['abortIdle'], ['idle', 1_000]],
  // The user types while a message waits: for the turn to end, for the agent to start, and behind another message.
  [activity('thinking'), send('go', DEFERRED), ['draft', 'typed meanwhile'], activity('idle'), ['wait', 1_500]],
  [['launching', 'session-1', true], send('go'), ['draft', 'typed meanwhile'], ['launched', 'session-1', true], ['wait', 1_500]],
  [['submission', 100, confirmed('a')], send('a'), send('b'), ['draft', 'typed meanwhile'], ['wait', 100]],
];

export const recordings = {
  'turn-completion': { call: story, inputs: TURNS.map((steps) => [steps]) },
  'terminal-submit-scheduler': { call: story, inputs: SCHEDULES.map((steps) => [steps]) },
};

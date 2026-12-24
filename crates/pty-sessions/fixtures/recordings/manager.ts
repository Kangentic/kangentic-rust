// The original's session manager over a terminal host that a story plays.
import type { AgentParser, Session, SessionUsage, SpawnSessionInput } from '../../../../src/shared/types';
import { traceEngine, type TraceEntry } from '../../../activity-tracking/fixtures/record/engine-trace';
import { resetHookNodeForTests } from '../../../../src/main/agent/shared/hook-node';
import { resetDetectedCliIdentities } from '../../../../src/main/agent/shared/cli-identity';
import { resetLaunchReports } from '../../../../src/main/pty/agent-launch-report';
import { resetHistoryViewReports } from '../../../../src/main/pty/history-view-report';
import { PtyHostExitedError, PtyHostTimeoutError } from '../../../../src/main/pty/host/pty-host-request-errors';
import type { PtyHostLifecycleListener, PtyHostRequestOptions, PtyHostTransport } from '../../../../src/main/pty/host/pty-host-client';
import type { PtyHostEvent } from '../../../../src/main/pty/host/protocol';
import { resetNetworkState } from '../../../../src/main/pty/launch-network-state';
import { SessionManager } from '../../../../src/main/pty/session-manager';
import { START, aroundSteps, rest, scene } from './app';
import { agentOf as outputAgentOf, type Agent as OutputAgent } from './outputs';

/** An agent, by what its adapter can do. What is left out, its adapter lacks. */
export interface Agent extends OutputAgent {
  name?: string;
  activity?: 'hooks' | 'pty' | 'hooks_and_pty';
  reportsStart?: boolean;
  graceful?: boolean;
  pauseLoses?: boolean;
  usage?: Partial<SessionUsage>;
  endKeys?: string;
  holding?: string;
  approves?: string;
  queues?: boolean;
  longPaste?: [number, string];
  shellFile?: string;
  ended?: string[];
  rejected?: string[];
  moves?: boolean;
  store?: string;
  login?: string;
  hookLoad?: string;
}

/** What the host answers: a value, or a failure, after some time. */
export interface Answer { value?: unknown; fails?: 'timeout' | 'exited' | string; after?: number }

export type Step = [string, ...unknown[]];

export interface Story {
  agent?: Agent;
  /** The answers of a method in turn. The last one stays. */
  answers?: Record<string, Answer[]>;
  /** Events that somebody listens to with an interest in their answer. */
  hears?: string[];
  hostPid?: number;
  steps: Step[];
}

const EVENTS = [
  'pty-host-lost', 'renderer-ports-lost', 'pty-host-restarted', 'usage', 'activity', 'activity-reason', 'transient-turn-ended', 'turn-ended', 'turn-ended-held', 'event', 'idle-timeout', 'plan-exit', 'pr-candidate', 'branch-pushed',
  'artifact-links', 'artifact-publish-no-link', 'session-changed', 'agent-session-id', 'data-tap', 'output-seen', 'remote-link', 'remote-hook-file', 'remote-file-chunk', 'first-output', 'agent-ran', 'launch-ended-before-agent-ran',
  'launch-ended-agent-unseen', 'turn-anchor', 'queue-changed', 'session-resumed', 'pty-resize', 'session-removed', 'agent-absent', 'transcript-path', 'exit',
];

/** What a host answers when the story says nothing. */
const DEFAULTS: Record<string, unknown> = {
  listProcesses: [], drainWrites: true, getPromptDraft: null, getScrollback: '', getRawScrollback: '', getOutputPeek: [], getSerializedFrame: '', getSeedFrame: { frame: '', barrierOffset: 0, settleMs: 0, serializeMs: 0 },
  awaitAgentExit: { stillRunning: [], waitedMs: 0 }, getDiagnostics: { pipeline: [], dimensions: [] }, closeProject: null, openHistoryView: 'opened', remote: null,
};

type Log = (...entry: unknown[]) => void;

function managerAgentOf(agent: Agent | undefined, log: Log): AgentParser | undefined {
  if (!agent) return undefined;
  const base = outputAgentOf(agent)!;
  const asked = <T>(name: string, answer: T) => (values: unknown) => { log('agent', name, values); return answer; };
  const isSet = (name: keyof Agent) => agent[name] !== undefined;
  return {
    ...base,
    name: agent.name ?? 'claude',
    reportsAgentStart: agent.reportsStart === true,
    ...(isSet('graceful') ? { consoleCloseIsGraceful: () => agent.graceful } : {}),
    ...(isSet('pauseLoses') ? { pauseLosesConversation: () => agent.pauseLoses } : {}),
    ...(isSet('usage') ? { usageFromOutput: () => agent.usage } : {}),
    ...(isSet('endKeys') ? { promptEndKeys: agent.endKeys } : {}),
    ...(isSet('holding') ? { promptHoldingKeys: (frame: string) => (frame.includes(agent.holding!) ? 'a dialog is open' : null) } : {}),
    ...(isSet('approves') ? { mayApprovePlanTool: (tool: string) => tool === agent.approves } : {}),
    runtime: {
      ...base.runtime,
      ...(agent.activity ? { activity: { kind: agent.activity } } : {}),
      pasteQueuesMidTurn: agent.queues === true,
      ...(agent.longPaste ? { longPasteShownAs: { overCharacters: agent.longPaste[0], pattern: new RegExp(agent.longPaste[1]) } } : {}),
      ...(isSet('shellFile') ? { backgroundShells: {
        resolveOutputFile: asked('outputFile', agent.shellFile),
        reportTerminatedShells: asked('endedShells', agent.ended ?? []),
      } } : {}),
      ...(isSet('rejected') ? { permissionPrompts: { reportRejectedPromptTools: asked('rejected', agent.rejected) } } : {}),
      sessionId: {
        ...(isSet('store') ? { storeEvidence: async (values: unknown) => { log('agent', 'store'); void values; return agent.store; } } : {}),
        ...(isSet('login') ? { loginEvidence: async (values: unknown) => { log('agent', 'login', values); return agent.login; } } : {}),
        ...(isSet('hookLoad') ? { hookLoadEvidence: async () => { log('agent', 'hookLoad'); return agent.hookLoad; } } : {}),
      },
    },
  } as unknown as AgentParser;
}

/** The host: what it is told and asked is noted, and what it answers is the story's. */
class PlayedHost implements PtyHostTransport {
  hear: (event: PtyHostEvent) => void = () => undefined;
  lifecycle: PtyHostLifecycleListener | null = null;
  late: PtyHostRequestOptions<unknown> | undefined;

  constructor(private readonly log: Log, readonly answers: Record<string, Answer[]>, readonly hostPid: number | null) {}

  post(command: unknown): void { this.log('post', command); }
  attachRendererPort(rendererId: number): void { this.log('port', rendererId); }
  setEventListener(listener: (event: PtyHostEvent) => void): void { this.hear = listener; }
  setLifecycleListener(listener: PtyHostLifecycleListener): void { this.lifecycle = listener; }
  stopLostPtyTree(pid: number): void { this.log('stops tree', pid); }
  shutdown(exitWaitMs?: number): void { this.log('shutdown', exitWaitMs ?? null); }

  async request(method: string, params: unknown, options?: PtyHostRequestOptions<unknown>): Promise<never> {
    const { sentAtMs: _sentAtMs, ...asked } = params as Record<string, unknown>;
    this.log('ask', method, asked, options?.timeoutMs ?? null);
    if (options?.onLateResult) this.late = options;
    const answers = this.answers[method];
    const answer: Answer = answers === undefined ? { value: method === 'spawn' ? { ok: true, pid: 4000 + (asked.ptyId as number) } : DEFAULTS[method] } : answers.length > 1 ? answers.shift()! : answers[0];
    if (answer.after) await new Promise<void>((resolve) => { setTimeout(resolve, answer.after); });
    if (answer.fails === 'timeout') throw new PtyHostTimeoutError(method as never);
    if (answer.fails === 'exited') throw new PtyHostExitedError();
    if (answer.fails !== undefined) throw new Error(answer.fails);
    return answer.value as never;
  }
}

const plain = (value: unknown): unknown => {
  if (value === undefined || value === null) return null;
  if (value instanceof Set) return [...value];
  if (value instanceof RegExp) return value.source;
  if (value instanceof Error) return { error: value.name, message: value.message };
  if (typeof value === 'function') return 'function';
  return value;
};

/** Calls of the engine that only the manager makes. */
function traceOutputMarks(engine: Record<string, (sessionId: string) => void>, trace: TraceEntry[]): void {
  for (const name of ['markPtyChunk', 'markPtyOutput']) {
    const original = engine[name].bind(engine);
    engine[name] = (sessionId) => {
      trace.push(['call', name, [sessionId], null]);
      original(sessionId);
      trace.push(['return', null, null]);
    };
  }
}

export const managerStory = async (story: Story, _files: Record<string, string>): Promise<unknown> => {
  let engine: TraceEntry[] = [];
  const realEnvironment = { ...process.env };
  const { kill } = process;
  try {
    const calls = await scene(async ({ time, log }) => {
      for (const name of Object.keys(process.env)) if (name !== 'KANGENTIC_TELEMETRY') delete process.env[name];
      Object.assign(process.env, { PATH: '/usr/bin', USERPROFILE: '/home/dev', HOME: '/home/dev', KANGENTIC_SHELL_ENV: 'off' });
      resetLaunchReports();
      resetNetworkState();
      resetDetectedCliIdentities();
      resetHistoryViewReports();
      resetHookNodeForTests();
      const answers = Object.fromEntries(Object.entries(story.answers ?? {}).map(([method, given]) => [method, [...given]]));
      const ended = new Set<number>();
      // Asked with the signal 0 alone, whether a process is there.
      process.kill = (pid) => {
        if (ended.has(pid)) throw Object.assign(new Error('kill ESRCH'), { code: 'ESRCH' });
        return true;
      };
      const host = new PlayedHost(log, answers, story.hostPid ?? null);
      const manager = new SessionManager({ ptyHostTransport: host as unknown as PtyHostTransport });
      const activityEngine = (manager as unknown as { telemetry: { activityEngine: never } }).telemetry.activityEngine;
      engine = traceEngine(activityEngine);
      traceOutputMarks(activityEngine, engine);
      manager.setShell('/bin/bash');
      for (const name of [...EVENTS, ...(story.hears ?? [])]) manager.on(name, (...values: unknown[]) => log('event', name, ...values.map(plain)));

      const parser = managerAgentOf(story.agent, log);
      const undo: Record<string, () => void> = {};
      const aborts: Record<string, AbortController> = {};
      const answered = (name: string, answer: unknown): void => {
        if (!(answer instanceof Promise)) {
          if (answer !== undefined) log('answer', name, plain(answer));
          return;
        }
        void answer.then((value) => log('settled', name, plain(value)), (error: Error) => log('failed', name, error.name, error.message));
      };
      const target = manager as unknown as Record<string, unknown>;
      const inputOf = (input: Record<string, unknown>): SpawnSessionInput => ({
        taskId: 'task-0001', projectId: 'project-1', cwd: '/project', startPath: 'board', command: 'claude --resume abc', ...input, ...(parser && !input.bare ? { agentParser: parser } : {}),
      }) as unknown as SpawnSessionInput;
      const steppers: Record<string, (...values: never[]) => unknown> = {
        ...aroundSteps as never,
        spawn: (input: Record<string, unknown>) => { answered('spawn', manager.spawn(inputOf(input))); },
        adopt: (input: Record<string, unknown>) => { answered('adopt', manager.adoptRemoteSession(inputOf(input) as never)); },
        host: (...events: PtyHostEvent[]) => { for (const event of events) host.hear(event); },
        gone: (...pids: number[]) => { for (const pid of pids) ended.add(pid); },
        down: () => { host.lifecycle!.onHostDown(); },
        up: (restarted: boolean) => { host.lifecycle!.onHostUp(restarted); },
        late: (value: unknown) => { host.late!.onLateResult!(value); },
        answers: (method: string, given: Answer[]) => { answers[method] = [...given]; },
        call: (name: string, ...values: unknown[]) => { answered(name, (target[name] as (...all: unknown[]) => unknown)(...values)); },
        get: (name: string) => { log('answer', name, plain(target[name])); },
        // A call whose answer takes the call back.
        hold: (as: string, name: string, ...values: unknown[]) => { undo[as] = (target[name] as (...all: unknown[]) => () => void)(...values); },
        release: (as: string) => { undo[as](); },
        signalled: (as: string, name: string, ...values: unknown[]) => {
          aborts[as] = new AbortController();
          answered(name, (target[name] as (...all: unknown[]) => unknown)(...values, aborts[as].signal));
        },
        abort: (as: string) => { aborts[as].abort(); },
        resolver: (homes: Record<string, string>) => { manager.setAccountHomeResolver((accountId) => homes[accountId]); },
        gate: (blocked: string[]) => {
          const waits = (input: { taskId: string }) => blocked.includes(input.taskId);
          manager.setQueueGate({ mustWait: waits, pick: (entries: Array<{ taskId: string }>) => entries.findIndex((entry) => !waits(entry)), countBlocked: (entries: Array<{ taskId: string }>) => entries.filter(waits).length } as never);
        },
        open: (tasks: string[]) => { manager.setTaskWindowLookup((_projectId, taskId) => tasks.includes(taskId)); },
        approves: (sessions: string[]) => { manager.setPlanApprovalLookup((sessionId) => sessions.includes(sessionId)); },
        phone: (held: string[], streaming: string[]) => { manager.setMobileTerminalProbe({ isSizeHeld: (id) => held.includes(id), hasStreamSubscriber: (id) => streaming.includes(id) }); },
        trail: (position: { anchor: unknown; pending: boolean; reading: boolean }) => {
          manager.setTranscriptPositionSource({ transcriptPosition: () => position.anchor as never, hasPendingRead: () => position.pending, hasReadInFlight: () => position.reading });
        },
        earlier: (totals: unknown) => {
          manager.setEarlierRunsSource({ readToolTotals: (session: Session) => { log('earlier', session.id); if (totals === null) throw new Error('no rows'); return totals as never; }, fillMissingResultTokens: async (session: Session) => { log('fills', session.id); return true; } });
        },
        wait: (milliseconds: number) => time.advanceAsync(milliseconds),
      };
      for (const [name, ...values] of story.steps) {
        log('step', name);
        const answer = steppers[name](...values as never[]);
        if (name === 'wait') await answer;
        await rest();
      }
      manager.dispose();
      await rest();
    });
    return JSON.parse(JSON.stringify({ calls, engine }));
  } finally {
    process.kill = kill;
    for (const name of Object.keys(process.env)) delete process.env[name];
    Object.assign(process.env, realEnvironment);
  }
};

const telemetry = (sessionId: string, ...events: Array<Record<string, unknown>>) => ({ type: 'streamTelemetry', sessionId, usage: null, events: events.map((event, index) => ({ ts: START + index, ...event })) });

const first: Story[] = [{
  agent: { activity: 'hooks', reportsStart: true },
  steps: [
    ['spawn', { id: 'session-1', agentName: 'claude', openingPrompt: 'command_line', agentSessionId: 'agent-1', mintedAgentSessionId: true }],
    ['call', 'getSession', 'session-1'],
    ['wait', 150],
    ['host', { type: 'outputSeen', sessionId: 'session-1', chunks: 1 }, { type: 'firstOutput', sessionId: 'session-1', inAltScreen: false }],
    ['host', { type: 'agentOutput', sessionId: 'session-1' }],
    ['host', telemetry('session-1', { type: 'session_start' }, { type: 'prompt' })],
    ['wait', 1_000],
    ['host', telemetry('session-1', { type: 'tool_start', tool: 'Bash', toolId: 'tool-1' }, { type: 'tool_end', tool: 'Bash', toolId: 'tool-1' })],
    ['call', 'getActivityCache'],
    ['host', telemetry('session-1', { type: 'idle' })],
    ['wait', 5_000],
    ['call', 'getActivityReason', 'session-1'],
    ['call', 'currentWorkSerial', 'session-1'],
    ['call', 'listSessions'],
    ['host', { type: 'exit', sessionId: 'session-1', ptyId: 1, exitCode: 0, signal: null }],
    ['call', 'listSessions'],
    ['wait', 200],
    ['call', 'remove', 'session-1'],
  ],
}];

const files = { '/project/file': '', '/bin/bash': '', '/home/dev/file': '' };

export const recordings = {
  'manager-first': { call: managerStory, platform: 'linux' as const, files, inputs: first.map((story): [Story, Record<string, string>] => [story, files]) },
};

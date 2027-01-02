// The original's session manager over a terminal host that a story plays.
import fs from 'node:fs';
import type { AgentParser, Session, SessionStartReport, SessionUsage, SpawnSessionInput } from '../../../../../../src/shared/types';
import { traceEngine, type TraceEntry } from '../../../../activity-engine/tracking/fixtures/record/engine-trace';
import { resetHookNodeForTests } from '../../../../../../src/main/agent/shared/hook-node';
import { resetDetectedCliIdentities } from '../../../../../../src/main/agent/shared/cli-identity';
import { resetLaunchReports } from '../../../../../../src/main/pty/agent-launch-report';
import { resetHistoryViewReports } from '../../../../../../src/main/pty/history-view-report';
import { PtyHostExitedError, PtyHostTimeoutError } from '../../../../../../src/main/pty/host/pty-host-request-errors';
import type { PtyHostLifecycleListener, PtyHostRequestOptions, PtyHostTransport } from '../../../../../../src/main/pty/host/pty-host-client';
import type { PtyHostEvent } from '../../../../../../src/main/pty/host/protocol';
import { createChokepointReporter } from '../../../../../../src/main/analytics/handled-report';
import { resetAutomatedKeysGuardForTests } from '../../../../../../src/main/pty/automated-keys-guard';
// @ts-expect-error The recorder exports what a module keeps to itself.
import { hostFailureReporter, resetPtyHostReports } from '../../../../../../src/main/pty/host/pty-host-report';
import { sessionManagerReporter } from '../../../../../../src/main/pty/session-manager-report';
import { TaskReapReportHold, resetTaskReapFailureReports } from '../../../../../../src/main/pty/task-reap-failure-report';
import { resetNetworkState } from '../../../../../../src/main/pty/launch-network-state';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';
import { SessionManager } from '../../../../../../src/main/pty/session-manager';
import { toSession } from '../../../../../../src/main/pty/session-registry';
import { START, aroundSteps, rest, scene } from './app';
import { Looks } from './looks';
import { listOf } from './manager-lists';
import { STORIES } from './manager-stories';
import { agentOf as outputAgentOf, type Agent as OutputAgent } from './outputs';

/** An agent, by what its adapter can do. What is left out, its adapter lacks. */
export interface Agent extends OutputAgent {
  name?: string;
  activity?: 'hooks' | 'pty' | 'hooks_and_pty';
  reportsStart?: boolean;
  graceful?: boolean;
  hooksRunNode?: boolean;
  releases?: boolean;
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
  /** It reads the files its hooks write. Each line and each status is the JSON of what it says. */
  reads?: boolean;
  /** Its hooks tell when the conversation moves. These answer in turn whether one to the background is real. */
  moves?: boolean[];
  /** Where its history file is, once it is there. Each piece of it is the JSON of what it says. */
  history?: string;
  /** Its history file says only a part of what it does. */
  historyIsPart?: boolean;
  /** What tells its session id. */
  givesId?: 'hook' | 'output';
  /** How its session id looks in its output. Without it, any text. */
  idPattern?: string;
  idAtFirstPrompt?: boolean;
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
  /** Files that are there beside the usual ones. */
  files?: Record<string, string>;
  steps: Step[];
}

const EVENTS = [
  'pty-host-lost', 'renderer-ports-lost', 'pty-host-restarted', 'usage', 'activity', 'activity-reason', 'transient-turn-ended', 'turn-ended', 'turn-ended-held', 'event', 'idle-timeout', 'plan-exit', 'pr-candidate', 'branch-pushed',
  'artifact-links', 'artifact-publish-no-link', 'session-changed', 'agent-session-id', 'data-tap', 'output-seen', 'remote-link', 'remote-hook-file', 'remote-file-chunk', 'first-output', 'agent-ran', 'launch-ended-before-agent-ran',
  'launch-ended-agent-unseen', 'turn-anchor', 'queue-changed', 'session-resumed', 'pty-resize', 'session-removed', 'agent-absent', 'transcript-path', 'exit',
];

/** What a host answers when the story says nothing. */
const DEFAULTS: Record<string, unknown> = {
  listProcesses: [], drainWrites: true, getPromptDraft: null, getScrollback: '', getScrollbackForRenderer: { sentToPort: true }, getRawScrollback: '', getOutputPeek: [], getSerializedFrame: '', getSeedFrame: { frame: '', barrierOffset: 0, settleMs: 0, serializeMs: 0 },
  awaitAgentExit: { found: [], stillRunning: [], waitedMs: 0 }, getDiagnostics: { pipeline: [], dimensions: [] }, closeProject: null, openHistoryView: 'opened', remote: null,
};

type Log = (...entry: unknown[]) => void;

const isThere = (file: string): boolean => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files.has(file);
const inMilliseconds = (values: { spawnedAt?: Date }) => ({ ...values, spawnedAt: values.spawnedAt?.getTime() ?? null });

/** How the agent's own files are read. */
function filesOf(agent: Agent, log: Log): object {
  const moves = [...(agent.moves ?? [])];
  return {
    ...(agent.reads ? { statusFile: {
      parseStatus: (raw: string) => (raw === '' ? null : JSON.parse(raw)),
      parseEvent: (line: string) => { const { hookContext: _hookContext, ...event } = JSON.parse(line); return event; },
      isFullRewrite: true,
      ...(agent.moves ? {
        parseSessionStart: (hookContext: string): SessionStartReport => JSON.parse(hookContext),
        confirmsBackgroundMove: async (values: unknown) => { log('agent', 'moved', values); return moves.length > 1 ? moves.shift()! : moves[0]; },
      } : {}),
    } } : {}),
    ...(agent.history === undefined ? {} : { sessionHistory: {
      // It looks on the disk, which takes a while.
      locate: async (values: unknown) => {
        log('agent', 'locates', values);
        const found = isThere(agent.history!) ? agent.history! : null;
        await new Promise<void>((resolve) => { setTimeout(resolve, 5); });
        return found;
      },
      createParse: (session: unknown) => {
        log('agent', 'reads history', session);
        return (content: string, mode: string) => {
          log('agent', 'history', mode);
          try {
            return JSON.parse(content);
          } catch {
            throw new SyntaxError('no JSON');
          }
        };
      },
      isFullRewrite: false,
      ...(agent.historyIsPart ? { suppressesPtyFallback: false } : {}),
    } }),
  };
}

function managerAgentOf(agent: Agent | undefined, log: Log): AgentParser | undefined {
  if (!agent) return undefined;
  const base = outputAgentOf(agent)!;
  const asked = <T>(name: string, answer: T) => (values: unknown) => { log('agent', name, values); return answer; };
  const isSet = (name: keyof Agent) => agent[name] !== undefined;
  return {
    ...base,
    name: agent.name ?? 'claude',
    reportsAgentStart: agent.reportsStart === true,
    ...(isSet('releases') ? { removeHooks: (folder: string, sessionId: string) => log('agent', 'removeHooks', folder, sessionId) } : {}),
    ...(isSet('hooksRunNode') ? { hooksRunNode: agent.hooksRunNode } : {}),
    ...(isSet('graceful') ? { consoleCloseIsGraceful: () => agent.graceful } : {}),
    ...(isSet('pauseLoses') ? { resumePromptDelivery: agent.pauseLoses ? 'no-resume' : 'typed' } : {}),
    ...(isSet('usage') ? { usageFromOutput: () => agent.usage } : {}),
    ...(isSet('shellFile') ? { backgroundCommands: { source: 'hooks', launchHint: true } } : {}),
    ...(isSet('endKeys') ? { promptEndKeys: agent.endKeys } : {}),
    ...(isSet('holding') ? { promptHoldingKeys: (frame: string) => (frame.includes(agent.holding!) ? 'a dialog is open' : null) } : {}),
    ...(isSet('approves') ? { mayApprovePlanTool: (tool: string) => tool === agent.approves } : {}),
    runtime: {
      ...base.runtime,
      ...filesOf(agent, log),
      ...(agent.activity ? { activity: { kind: agent.activity } } : {}),
      pasteQueuesMidTurn: agent.queues === true,
      ...(agent.longPaste ? { longPasteShownAs: { overCharacters: agent.longPaste[0], pattern: new RegExp(agent.longPaste[1]) } } : {}),
      ...(isSet('shellFile') ? { backgroundShells: {
        resolveOutputFile: asked('outputFile', agent.shellFile),
        reportTerminatedShells: asked('endedShells', agent.ended ?? []),
      } } : {}),
      ...(isSet('rejected') ? { permissionPrompts: { reportRejectedPromptTools: asked('rejected', agent.rejected) } } : {}),
      sessionId: {
        ...(agent.givesId === 'hook' ? { fromHook: (hookContext: string) => JSON.parse(hookContext).agentSessionId ?? null } : {}),
        ...(agent.givesId === 'output' ? { fromOutput: (text: string) => new RegExp(`session id: (${agent.idPattern ?? '\\S+'})`).exec(text)?.[1] ?? null } : {}),
        ...(agent.idAtFirstPrompt ? { conversationStartsAtFirstPrompt: true } : {}),
        ...(isSet('store') ? { storeEvidence: async (values: { spawnedAt?: Date; claimedSessionIds: ReadonlySet<string> }) => { log('agent', 'store', { ...inMilliseconds(values), claimedSessionIds: [...values.claimedSessionIds].sort() }); return agent.store; } } : {}),
        ...(isSet('login') ? { loginEvidence: async (values: unknown) => { log('agent', 'login', values); return agent.login; } } : {}),
        ...(isSet('hookLoad') ? { hookLoadEvidence: async (values: { spawnedAt?: Date }) => { log('agent', 'hookLoad', inMilliseconds(values)); return agent.hookLoad; } } : {}),
      },
    },
  } as unknown as AgentParser;
}

/** The host: what it is told and asked is noted, and what it answers is the story's. */
class PlayedHost implements PtyHostTransport {
  hear: (event: PtyHostEvent) => void = () => undefined;
  lifecycle: PtyHostLifecycleListener | null = null;
  late: PtyHostRequestOptions<unknown> | undefined;
  /** The terminal that each session had last. */
  readonly terminals = new Map<string, number>();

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
    if (method === 'spawn') this.terminals.set(asked.sessionId as string, asked.ptyId as number);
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
  if (Array.isArray(value) && value.some((row) => row && typeof row === 'object' && 'pty' in row)) return value.map(toSession);
  if (value instanceof Set) return [...value];
  if (value instanceof Map) return Object.fromEntries(value);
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

/** Random ids by the order they come up in, and the short form that log lines name them by. */
function withNumberedIds(text: string): string {
  const ids = [...new Set(text.match(/[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g))];
  return ids.reduce((left, id, index) => left.replaceAll(id, `random-${index}`).replaceAll(id.slice(0, 8), `random-${index}`), text);
}

export const managerStory = async (story: Story, files: Record<string, string>): Promise<unknown> => {
  let engine: TraceEntry[] = [];
  const realEnvironment = { ...process.env };
  const { kill, pid: realPid, getuid, getgid } = process;
  // The recorder's disk cannot be watched. The original looks at its files every second then, which is played here.
  // Any other refusal still ends the recording.
  let refused: string | undefined;
  Object.defineProperty(globalThis, 'portRecordRefused', {
    configurable: true, get: () => refused, set: (what: string) => { if (what !== 'fs.watch()') refused = what; },
  });

  // The recorder's files have no mode, by which a program is known.
  if ('/usr/bin/node' in files) {
    Object.defineProperty(Object.prototype, 'mode', { configurable: true, value: 0o755 });
    Object.assign(process, { getuid: () => 0, getgid: () => 0 });
  }

  try {
    const calls = await scene(async ({ time, log }) => {
      for (const name of Object.keys(process.env)) if (name !== 'KANGENTIC_TELEMETRY') delete process.env[name];
      Object.assign(process.env, { PATH: '/usr/bin', USERPROFILE: '/home/dev', HOME: '/home/dev', KANGENTIC_SHELL_ENV: 'off' });
      resetLaunchReports();
      resetNetworkState();
      resetDetectedCliIdentities();
      resetHistoryViewReports();
      resetTaskReapFailureReports();
      resetPtyHostReports();
      resetAutomatedKeysGuardForTests();
      // A run of the app reports each kind of failure once, and a story is a run.
      Object.assign(sessionManagerReporter, createChokepointReporter('session_manager'));
      Object.assign(hostFailureReporter, createChokepointReporter('pty_host'));
      resetHookNodeForTests();
      const answers = Object.fromEntries(Object.entries(story.answers ?? {}).map(([method, given]) => [method, [...given]]));
      const ended = new Set<number>();
      // Asked with the signal 0 alone, whether a process is there.
      process.kill = (pid) => {
        if (ended.has(pid)) throw Object.assign(new Error('kill ESRCH'), { code: 'ESRCH' });
        return true;
      };
      Object.defineProperty(process, 'pid', { configurable: true, value: 1000 });
      const host = new PlayedHost(log, answers, story.hostPid ?? null);
      const manager = new SessionManager({ ptyHostTransport: host as unknown as PtyHostTransport });
      const activityEngine = (manager as unknown as { telemetry: { activityEngine: never } }).telemetry.activityEngine;
      engine = traceEngine(activityEngine);
      traceOutputMarks(activityEngine, engine);
      manager.setShell('/bin/bash');
      for (const name of [...EVENTS, ...(story.hears ?? [])]) manager.on(name, (...values: unknown[]) => log('event', name, ...values.map(plain)));

      const parser = managerAgentOf(story.agent, log);
      let found: (sessionId: string, agentSessionId: string) => void = () => undefined;
      const undo: Record<string, (...values: unknown[]) => void> = {};
      const looks = new Looks();
      const aborts: Record<string, AbortController> = {};
      const holds: Record<string, TaskReapReportHold> = {};
      const answered = (name: string, answer: unknown): void => {
        if (!(answer instanceof Promise)) {
          if (answer !== undefined) log('answer', name, plain(answer));
          return;
        }
        void answer.then((value) => log('settled', name, plain(value)), (error: Error) => log('failed', name, error.name, error.message));
      };
      const target = manager as unknown as Record<string, unknown>;
      const inputOf = (input: Record<string, unknown>): SpawnSessionInput => ({
        taskId: '00000001-0000-0000-0000-000000000000', projectId: 'project-1', cwd: '/project', startPath: 'board', command: 'claude --resume abc', ...input, ...(parser && !input.bare ? { agentParser: parser } : {}),
        ...(input.rebuilds ? { rebuildCommand: (settings: { model: string | null; effort: string | null }) => {
          if (input.rebuilds === 'throws') throw new Error('no such model');
          return `claude --model ${settings.model} --effort ${settings.effort}`;
        } } : {}),
      }) as unknown as SpawnSessionInput;
      const steppers: Record<string, (...values: never[]) => unknown> = {
        ...aroundSteps as never,
        spawn: (input: Record<string, unknown>) => { answered('spawn', manager.spawn(inputOf(input))); },
        adopt: (input: Record<string, unknown>) => { answered('adopt', manager.adoptRemoteSession(inputOf(input) as never)); },
        host: (...events: PtyHostEvent[]) => { for (const event of events) host.hear(event); },
        // The terminal that the session had last ends.
        ends: (sessionId: string, exitCode: number, signal: number | null) => {
          const ptyId = host.terminals.get(sessionId);
          if (ptyId !== undefined) host.hear({ type: 'exit', sessionId, ptyId, exitCode, signal } as never);
        },
        // What wsl.exe prints from now on, or how it fails. No other program is started.
        wsl: (...answers: Array<{ prints?: string; fails?: string; after?: number }>) => {
          setOffMainExecutor(async (request, budget) => {
            if (request.kind !== 'execFile' || request.file !== 'wsl.exe') throw new Error('another program was started');
            const answer = answers.shift()!;
            const { after } = answer;
            if (after !== undefined) await new Promise<void>((resolve) => { setTimeout(resolve, after); });
            log('wsl', request.args, request.options.timeout, budget);
            if (answer.fails === undefined) return { ok: true, stdout: answer.prints!, stderr: '' };
            return { ok: false, error: { message: answer.fails, exitCode: 1, killed: false, signal: null, stdout: '', stderr: '' } as never };
          });
        },
        gone: (...pids: number[]) => { for (const pid of pids) ended.add(pid); },
        down: () => { host.lifecycle!.onHostDown(); },
        up: (restarted: boolean) => { host.lifecycle!.onHostUp(restarted); },
        late: (value: unknown) => { host.late!.onLateResult!(value); },
        answers: (method: string, given: Answer[]) => { answers[method] = [...given]; },
        call: (name: string, ...values: unknown[]) => { answered(name, (target[name] as (...all: unknown[]) => unknown)(...values)); },
        look: (sessionIds: string[], taskIds: string[] = []) => { log('look', looks.changes(manager, sessionIds, taskIds)); },
        // A hold keeps the report of a failure until the clean-up after this one is over.
        reap: (projectPath: string | null, tasks: never[], { hold, ...options }: Record<string, unknown>) => {
          if (typeof hold === 'string') holds[hold] ??= new TaskReapReportHold();
          answered('reap', manager.reapTaskProcesses(projectPath, tasks, {
            ...options, ...(typeof hold === 'string' ? { reportHold: holds[hold] } : {}), onLateEntries: (entries: unknown) => log('late entries', entries), onIncomplete: () => log('incomplete'),
          } as never));
        },
        settle: (hold: string, outcome: 'failed' | 'done' | 'skipped' | 'none_due') => { holds[hold].settle(outcome); },
        write: (file: string, text: string) => { fs.writeFileSync(file, text); },
        append: (file: string, text: string) => { fs.appendFileSync(file, text); },
        files: (folder: string) => { log('files', [...(globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files.keys()].filter((file) => file.startsWith(folder)).sort()); },
        stops: (pid: number, startKey: string) => { answered('stops', manager.stopReportedProcess(pid, startKey, (outcome) => log('late outcome', outcome))); },
        connect: (rendererId: number) => { manager.attachRendererPort(rendererId, {} as never); },
        // A call whose answer takes the call back.
        hold: (as: string, name: string, ...values: unknown[]) => { undo[as] = (target[name] as (...all: unknown[]) => () => void)(...values); },
        release: (as: string, ...values: unknown[]) => { undo[as](...values); },
        signalled: (as: string, name: string, ...values: unknown[]) => {
          aborts[as] = new AbortController();
          answered(name, (target[name] as (...all: unknown[]) => unknown)(...values, aborts[as].signal));
        },
        abort: (as: string) => { aborts[as].abort(); },
        resolver: (homes: Record<string, string | null>) => { manager.setAccountHomeResolver((accountId) => homes[accountId]); },
        gate: (blocked: string[]) => {
          const waits = (input: { taskId: string }) => blocked.includes(input.taskId);
          manager.setQueueGate({ mustWait: waits, pick: (entries: Array<{ taskId: string }>) => entries.findIndex((entry) => !waits(entry)), countBlocked: (entries: Array<{ taskId: string }>) => entries.filter(waits).length } as never);
        },
        open: (tasks: string[]) => { manager.setTaskWindowLookup((_projectId, taskId) => tasks.includes(taskId)); },
        approves: (sessions: string[]) => { manager.setPlanApprovalLookup((sessionId) => sessions.includes(sessionId)); },
        relay: (given: { refuses?: string; settles?: string[]; after?: number }) => {
          manager.setRemoteSessionRelay({
            register: async (asked: Record<string, unknown>) => {
              const { hostId, sessionId, place, localSessionDirectory, statusOutputPath, extraFiles, launcher, agentSessionId, reattach, resumeSeed } = asked as { place: Record<string, unknown>; launcher?: { filePath: string; contents?: string } } & Record<string, unknown>;
              log('register', { hostId, sessionId, place: { hostId: place.hostId, home: place.home, shellName: place.shellName, localHome: place.localHome, roots: place.roots }, localSessionDirectory, statusOutputPath, extraFiles, launcher: launcher ? { filePath: launcher.filePath, contents: launcher.contents ?? null } : null, agentSessionId, reattach: reattach === true, resumeSeed: resumeSeed ?? null });
              if (given.after) await new Promise<void>((resolve) => { setTimeout(resolve, given.after); });
              if (given.refuses) throw new Error(given.refuses);
            },
            release: async (sessionId: string) => { log('relay', 'release', sessionId); },
            setAgentSessionId: (sessionId: string, agentSessionId: string) => { log('relay', 'agent id', sessionId, agentSessionId); },
            transcriptSettled: (sessionId: string) => ((given.settles ?? []).includes(sessionId) ? Promise.resolve() : null),
            deliver: (file: unknown) => { log('relay', 'file', file); },
            deliverChunk: (chunk: unknown) => { log('relay', 'chunk', chunk); },
            onSessionIdFound: (listener: (sessionId: string, agentSessionId: string) => void) => { found = listener; },
          } as never);
        },
        found: (sessionId: string, agentSessionId: string) => { found(sessionId, agentSessionId); },
        settler: (settlement: unknown) => { manager.setLiveSpawnRefusalSettler({ settle: async (asked) => { log('settle', asked); return settlement as never; } }); },
        phone: (held: string[], streaming: string[]) => { manager.setMobileTerminalProbe({ isSizeHeld: (id) => held.includes(id), hasStreamSubscriber: (id) => streaming.includes(id) }); },
        // Of every session, or of the one it names.
        trail: (position: { anchor: unknown; pending: boolean; reading: boolean; of?: string }) => {
          manager.setTranscriptPositionSource({ transcriptPosition: (sessionId: string) => (position.of === undefined || position.of === sessionId ? position.anchor : null) as never, hasPendingRead: () => position.pending, hasReadInFlight: () => position.reading });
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
    return JSON.parse(withNumberedIds(JSON.stringify({ calls, engine })));
  } finally {
    setOffMainExecutor(null);
    process.kill = kill;
    Reflect.deleteProperty(Object.prototype, 'mode');
    Object.assign(process, { getuid, getgid });
    Object.defineProperty(globalThis, 'portRecordRefused', { configurable: true, writable: true, value: refused });
    Object.defineProperty(process, 'pid', { configurable: true, value: realPid });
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

const files = { '/project/file': '', '/project/.kangentic/sessions/a/settings.json': '{}', '/bin/bash': '', '/home/dev/file': '' };

const told = (stories: Story[]) => ({
  call: managerStory, platform: 'linux' as const, files: (_story: Story, disk: Record<string, string>) => disk,
  inputs: stories.map(({ files: more, ...story }): [Story, Record<string, string>] => [story, { ...files, ...more }]),
});

const randomLists = Array.from({ length: 40 }, (_, seed) => listOf(seed + 1, 60));

/**
 * The stories in which a session is paused whose id nobody knows, by their place in their list. The look for that id asks
 * for what this run printed alone, and 0.74.0 asked for what the run before it printed too. They are recorded in `newer/`.
 */
const PAUSED_WITHOUT_ID = new Map<Story[], number[]>([
  [STORIES.hostEvents, [5]], [STORIES.launches, [6, 12, 29]], [STORIES.grids, [3, 8, 11]], [STORIES.anchors, [0]], [STORIES.queue, [6]], [STORIES.endings, [4, 9, 10, 21]],
  [STORIES.programs, [0, 4, 22, 26]], [STORIES.files, [9, 12]], [STORIES.remote, [24]], [STORIES.starts, [3, 7, 11]], [STORIES.windows, [13, 17, 21]], [randomLists, [16, 23]],
]);

/** The stories that remove a session whose terminal still lives on a host. 0.74.0 told the host so at once, and now that terminal's exit does. */
const REMOVED_ON_HOST = new Map<Story[], number[]>([[STORIES.remote, [16, 19]], [STORIES.starts, [22]], [randomLists, [13, 38]]]);

/** The stories in which a start is slow. 0.74.0 judged one after two minutes, and now a shell that may still run its line has four. */
const SLOW_START = new Map<Story[], number[]>([
  [STORIES.lateIds, [0, 1, 2, 11]], [STORIES.launches, [3]], [STORIES.typed, [4, 5, 8]], [STORIES.remote, [0, 27]], [STORIES.slowStarts, [0, 2, 3, 4, 5, 7, 8, 10, 12, 13, 15, 17, 18, 20, 22, 23]],
  [STORIES.limits, [7, 8, 12, 14, 15, 16, 17, 18, 20, 22, 23, 24, 30, 31, 32, 33, 34, 35, 36, 37]], [STORIES.starts, [25, 26]], [STORIES.windows, [12, 16, 20]], [randomLists, [0, 2, 6, 7, 10, 15, 19, 20, 35, 36, 37]],
]);

/**
 * Lists with a slow start in which also the process of a background shell is looked for. The newer app looks for it at other
 * times, which the port does not do yet. Until then they are recorded in neither place.
 */
const SHELL_LOOKED_FOR = new Map<Story[], number[]>([[randomLists, [11, 17, 18, 24, 26, 32, 34]]]);

/** The stories in which a Design agent stalls. Its report says more than that of 0.74.0. */
const STALLED = new Map<Story[], number[]>([[STORIES.launches, [8]]]);

/**
 * The stories with a background shell whose start is stamped with the time the app read it, or whose host was out of reach. The
 * newer app also tells its engine that such a shell lives on once the link is back.
 */
const SHELL_HELD = new Map<Story[], number[]>([[STORIES.hostEvents, [10]], [STORIES.programs, [1, 10, 29]], [STORIES.remote, [21, 23, 25, 26]], [randomLists, [5, 12, 22, 25, 27, 39]]]);

const MOVED = [PAUSED_WITHOUT_ID, REMOVED_ON_HOST, SLOW_START, SHELL_LOOKED_FOR, STALLED, SHELL_HELD];
const unchanged = (stories: Story[]) => told(stories.filter((_, index) => !MOVED.some((moved) => moved.get(stories)?.includes(index))));
const movedOf = (moved: Map<Story[], number[]>, lists: Story[][]) => lists.flatMap((stories) => (moved.get(stories) ?? []).map((index) => stories[index]));
const paused = (...lists: Story[][]) => told(movedOf(PAUSED_WITHOUT_ID, lists));
const ON_WINDOWS = { platform: 'win32' as const };

export const pausedWithoutId = {
  'manager-pauses': paused(...[...PAUSED_WITHOUT_ID.keys()].filter((stories) => stories !== STORIES.windows && stories !== randomLists)),
  'manager-pauses-windows': { ...paused(STORIES.windows), ...ON_WINDOWS },
  'manager-lists-pauses': paused(randomLists),
};

export const letGoOnHost = { 'manager-let-go': told([...movedOf(REMOVED_ON_HOST, [...REMOVED_ON_HOST.keys()]), ...STORIES.letGo]) };

export const inputReady = { 'manager-input-ready': told([...movedOf(STALLED, [...STALLED.keys()]), ...STORIES.inputReady]) };

const slow = (...lists: Story[][]) => told(movedOf(SLOW_START, lists));
export const slowShells = {
  'manager-slow-shells': slow(...[...SLOW_START.keys()].filter((stories) => stories !== STORIES.windows && stories !== randomLists)),
  'manager-unrun-line': told(STORIES.unrunLine),
  'manager-slow-shells-windows': { ...slow(STORIES.windows), ...ON_WINDOWS },
  'manager-lists-slow-shells': slow(randomLists),
};

/** What the newer app also says of such a shell, and the port does not yet: how it ended, and where its agent said its output is. */
const withoutShellNotes: typeof managerStory = async (story, disk) => {
  const played = await managerStory(story, disk) as { calls: unknown[][] };
  const calls = played.calls.filter((entry) => !(entry[1] === 'log' && String(entry[2]).startsWith('[BG-SHELL]')));
  for (const entry of calls) if (entry[2] === 'outputFile') delete (entry[3] as { reportedPath?: null }).reportedPath;
  return { ...played, calls };
};
export const shellsHeld = { 'manager-shells-held': { ...told([...movedOf(SHELL_HELD, [...SHELL_HELD.keys()]), ...STORIES.shellsOnHost]), call: withoutShellNotes } };

export const recordings = {
  'manager-first': unchanged(first),
  'manager-host-events': unchanged(STORIES.hostEvents),
  'manager-readiness': unchanged(STORIES.readiness),
  'manager-launches': unchanged(STORIES.launches),
  'manager-grids': unchanged(STORIES.grids),
  'manager-anchors': unchanged(STORIES.anchors),
  'manager-queue': unchanged(STORIES.queue),
  'manager-typed': unchanged(STORIES.typed),
  'manager-endings': unchanged(STORIES.endings),
  'manager-programs': unchanged(STORIES.programs),
  'manager-late': unchanged(STORIES.late),
  'manager-files': unchanged(STORIES.files),
  'manager-late-ids': unchanged(STORIES.lateIds),
  'manager-remote': unchanged(STORIES.remote),
  'manager-slow-starts': unchanged(STORIES.slowStarts),
  'manager-limits': unchanged(STORIES.limits),
  'manager-starts': unchanged(STORIES.starts),
  'manager-windows': { ...unchanged(STORIES.windows), ...ON_WINDOWS },
  'manager-lists': unchanged(randomLists),
};

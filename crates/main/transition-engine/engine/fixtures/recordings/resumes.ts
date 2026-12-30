// How a session's record ends, and what is checked before a conversation goes on.
import fs from 'node:fs';
import type { ResumeEvidenceSummary, SessionRecord, SessionStartReport, SessionUsage, StoredCliTarget } from '../../../../../../src/shared/types';
import type { AgentAdapter } from '../../../../../../src/main/agent/agent-adapter';
import { placeIdentity, serializeCliTarget, type CliPlace } from '../../../../../../src/main/agent/shared/cli-target';
import { sessionStartOfLine } from '../../../../../../src/main/agent/shared/session-start-hook';
import { setRemoteGitResolver, type RemoteGitRunner } from '../../../../../../src/main/git/remote-git';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { createExpiredRecapSources, readRecapGitState, within } from '../../../../../../src/main/transition-engine/expired-recap-sources';
import {
  assessResumeConversationWithEvidence,
  folderOnlyRecord,
  lineageHadTurns,
  lineageTranscriptsMissing,
  owedPromptOf,
  resolveResumeLineage,
} from '../../../../../../src/main/transition-engine/resume-conversation-guard';
import { migrateResumeCwdIfRenamed } from '../../../../../../src/main/transition-engine/resume-cwd-migration';
import { backgroundSessionHoldingConversation, reconcileReportedId, settleResumeTarget } from '../../../../../../src/main/transition-engine/resume-id-reconcile';
import {
  endKeptFreshStart,
  markRecordExited,
  markRecordSuspended,
  promoteRecord,
  queuedRecordKind,
  recoverStaleSessionId,
  retireRecord,
  settleQueuedRecord,
  suspendQueuedRecord,
} from '../../../../../../src/main/transition-engine/session-lifecycle';
import { projectCalls, session, task as taskRow, type Call } from '../../../../db/repositories/fixtures/record/harness';
import { VirtualTime } from '../../../../activity-engine/tracking/fixtures/record/virtual-time';
import { record } from './rows';

const TASK = 'task-1';
const STATES = ['running', 'queued', 'exited', 'suspended', 'orphaned'] as const;

/** One session in each state, and one that says it never ran. */
const ROWS: Call = ['sql', taskRow(TASK), ...STATES.map((status) => session(status, TASK, {
  status, agent_session_id: `conversation-${status}`, exited_at: status === 'exited' ? 'before' : null,
  agent_never_ran_at: 'mark', queued_at: 'mark', start_blocked_reason: 'column-full',
}))];
const onEach = (method: string, ...values: unknown[]): Call[] => [ROWS, ...STATES.map((state): Call => [method, state, ...values])];
const queued = (fields: Partial<SessionRecord>) => record({ id: 'queued', ...fields });

const lifecycle = projectCalls((db) => {
  const sessions = new SessionRepository(db);
  return {
    exit: (id: string, extra?: Parameters<typeof markRecordExited>[2]) => markRecordExited(sessions, id, extra),
    suspend: (id: string, by: 'user') => markRecordSuspended(sessions, id, by),
    suspendQueued: (id: string, by: 'user') => suspendQueuedRecord(sessions, id, by),
    settle: (of: SessionRecord, by: 'user', fate: 'keep' | 'end') => settleQueuedRecord(sessions, of, by, fate),
    endKept: (of: SessionRecord) => endKeptFreshStart(sessions, of),
    retire: (id: string) => retireRecord(sessions, id),
    promote: (id: string) => promoteRecord(sessions, id),
    recover: (id: string, taskId: string, reported: string) => recoverStaleSessionId(sessions, id, taskId, reported),
  };
}, [
  onEach('exit'),
  onEach('exit', { exit_code: 3, exited_at: 'then' }),
  onEach('exit', { exit_code: 0, agent_session_id: null }),
  [ROWS, ['exit', 'gone']],
  onEach('suspend', 'user'),
  onEach('suspend', 'low_memory'),
  onEach('suspendQueued', 'system'),
  onEach('retire'),
  onEach('promote'),
  ...(['keep', 'end'] as const).flatMap((fate) => [
    { agent_session_id: null }, { agent_session_id: '' }, { agent_session_id: 'c', agent_never_ran_at: 'mark' }, { agent_session_id: 'c', agent_never_ran_at: '' },
  ].map((fields): Call[] => [ROWS, ['settle', queued(fields), 'auto', fate]])),
  ...[
    {}, { status: 'exited' as const }, { launch_failed_at: 'mark' }, { launch_failed_at: '' }, { agent_never_ran_at: null }, { agent_session_id: null },
  ].map((fields): Call[] => [ROWS, ['endKept', record({ id: 'suspended', agent_never_ran_at: 'mark', ...fields })]]),
  [ROWS, ['endKept', record({ id: 'running', agent_never_ran_at: 'mark' })]],
  [ROWS, ['recover', 'running', TASK, 'conversation-running'], ['recover', 'running', TASK, 'conversation-new'], ['recover', 'gone', TASK, 'conversation-new'], ['recover', 'running', 'task-2', 'x']],
  [['sql', taskRow(TASK), session('a', TASK, { status: 'running' }), session('b', TASK, { status: 'running', agent_session_id: '' })], ['recover', 'a', TASK, 'new-a'], ['recover', 'b', TASK, 'new-b']],
]);

const STORED = '11111111-aaaa-4000-8000-000000000001';
const REPORTED = '22222222-aaaa-4000-8000-000000000002';
const BACKGROUND = '33333333-aaaa-4000-8000-000000000003';
const NEWER = '44444444-aaaa-4000-8000-000000000004';

const PROJECT = '/projects/app';
const CWD = '/projects/app/tree';
const TRANSCRIPT = `/home/dev/.claude/${STORED}.jsonl`;

const WSL: CliPlace = {
  kind: 'wsl', distro: 'Ubuntu', linuxCliPath: '/usr/bin/claude',
  facts: { distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env: {}, networkingMode: 'nat' },
};
const SSH: CliPlace = {
  kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: '/mirror/home', roots: [{ local: '/mirror/app', host: '/srv/app' }], linuxCliPath: 'claude',
};
const PLACES = { wsl: WSL, ssh: SSH, 'ssh-files': { ...SSH, files: {} } as unknown as CliPlace, 'ssh-other': { ...SSH, hostId: 'host-2', files: {} } as unknown as CliPlace };
type PlaceName = keyof typeof PLACES;
const placeOf = (name: PlaceName | null): CliPlace | null => (name === null ? null : PLACES[name]);
const identityOf = (place: CliPlace | null | undefined): string | null => (place ? placeIdentity(place) : null);

/** The files of a session. An event that is a text is a line as it is. */
function filesOf(recordId: string, status: string | object | null, events?: Array<object | string>): Record<string, string> {
  const folder = `${PROJECT}/.kangentic/sessions/${recordId}`;
  return {
    ...(status === null ? {} : { [`${folder}/status.json`]: typeof status === 'string' ? status : JSON.stringify(status) }),
    ...(events ? { [`${folder}/events.jsonl`]: events.map((event) => (typeof event === 'string' ? event : `${JSON.stringify(event)}\n`)).join('') } : {}),
  };
}

function usage(fields: Partial<SessionUsage> = {}, tokens: Partial<SessionUsage['contextWindow']> = {}, totalCostUsd = 0): SessionUsage {
  return {
    contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 200_000, ...tokens },
    cost: { totalCostUsd, totalDurationMs: 0 },
    model: { id: 'opus', displayName: 'Opus' },
    ...fields,
  };
}

const parseStatus = (raw: string): SessionUsage | null => {
  try {
    return JSON.parse(raw) as SessionUsage;
  } catch {
    return null;
  }
};

// Which conversation a resume opens.

interface MovingAgent {
  /** Without a status file it reads none. */
  readsStatus: boolean;
  readsStarts: boolean;
  /** The moves it confirms, by where they went. `null` for an agent that cannot tell. */
  confirms: string[] | 'throws' | null;
  /** What it finds when it looks for a conversation. */
  located: string | 'throws' | null;
  /** `null` for an agent that cannot stop a background session. */
  stops: boolean | 'throws' | null;
  /** `null` for an agent that does not look for the conversation behind one. */
  resolves: string | 'throws' | null;
}

const MOVING: MovingAgent = { readsStatus: true, readsStarts: true, confirms: [REPORTED, BACKGROUND, NEWER], located: '/there.jsonl', stops: true, resolves: null };

function movingAdapter(agent: MovingAgent, asked: unknown[]): AgentAdapter {
  const orThrow = <T>(value: T | 'throws'): T => {
    if (value === 'throws') throw new Error('no answer');
    return value as T;
  };
  return {
    name: 'claude',
    runtime: !agent.readsStatus ? {} : {
      statusFile: {
        parseStatus,
        ...(!agent.readsStarts ? {} : { parseSessionStart: (context: string) => JSON.parse(context) as SessionStartReport | null }),
        ...(agent.confirms === null ? {} : {
          confirmsBackgroundMove: async (move: { cwd: string; fromAgentSessionId: string; toAgentSessionId: string; cliTarget?: StoredCliTarget | null }) => {
            asked.push(['confirm', move.cwd, move.fromAgentSessionId, move.toAgentSessionId, move.cliTarget ? serializeCliTarget(move.cliTarget) : null]);
            return orThrow(agent.confirms as string[] | 'throws').includes(move.toAgentSessionId);
          },
        }),
      },
    },
    locateSessionHistoryFile: async (id: string, cwd: string, place: CliPlace | null, reported: string | null) => {
      asked.push(['locate', id, cwd, identityOf(place), reported]);
      return orThrow(agent.located);
    },
    ...(agent.stops === null ? {} : {
      stopBackgroundSession: async (options: { agentSessionId: string; cliPath: string }) => {
        asked.push(['stop', options.agentSessionId, options.cliPath]);
        return orThrow(agent.stops as boolean | 'throws');
      },
    }),
    ...(agent.resolves === null ? {} : {
      resolveResumableSessionId: async (of: { agentSessionId: string; cwd: string; place: CliPlace | null }) => {
        asked.push(['resolve', of.agentSessionId, of.cwd, identityOf(of.place)]);
        return orThrow(agent.resolves as string);
      },
    }),
  } as unknown as AgentAdapter;
}

interface Reconcile {
  agent: MovingAgent;
  files: Record<string, string>;
  recordId: string | null;
  stored: string | null;
  cwd: string | null;
  projectPath: string | null;
  /** `null` for a caller with no database. */
  database: 'works' | 'fails' | null;
  place: PlaceName | null;
  cliPath: string | null;
}

/** The original reads the events with a stream, which the recorder has none of. Its lines end where Node's reader ends them. */
const startsReader = (adapter: AgentAdapter, projectPath: string | null, recordId: string | null) => {
  let read: SessionStartReport[] | null = null;
  return async (): Promise<SessionStartReport[]> => {
    const hook = adapter.runtime?.statusFile;
    if (!hook?.parseSessionStart || !projectPath || !recordId) return [];
    const file = `${projectPath}/.kangentic/sessions/${recordId}/events.jsonl`;
    if (!fs.existsSync(file)) return [];
    read ??= String(fs.readFileSync(file, 'utf8')).split(/\r\n|[\n\r\u2028\u2029]/).flatMap((line) => sessionStartOfLine(hook, line) ?? []);
    return read;
  };
};

async function reconcileStory(input: Reconcile): Promise<unknown> {
  const asked: unknown[] = [];
  const adapter = movingAdapter(input.agent, asked);
  const params = {
    adapter, recordId: input.recordId, storedAgentSessionId: input.stored, cwd: input.cwd, projectPath: input.projectPath,
    sessionRepo: input.database === null ? null : {
      updateAgentSessionId: (recordId: string, id: string) => {
        asked.push(['write', recordId, id]);
        if (input.database === 'fails') throw new Error('database is locked');
      },
    },
    place: placeOf(input.place), cliPath: input.cliPath,
  };
  const starts = startsReader(adapter, input.projectPath, input.recordId);
  const reconciled = await reconcileReportedId(params as Parameters<typeof reconcileReportedId>[0], starts);
  const answer = reconciled ? await settleResumeTarget(params as Parameters<typeof settleResumeTarget>[0], reconciled, starts) : reconciled;
  return { answer, asked };
}

const start = (agentSessionId: string, fields: Partial<SessionStartReport> = {}) => ({
  ts: 1, type: 'session_start', hookContext: JSON.stringify({ agentSessionId, movesConversation: true, inBackgroundSession: false, ...fields }),
});
const inBackground = (id: string, movesConversation = true) => start(id, { inBackgroundSession: true, movesConversation });
const reports = (sessionId?: string, transcriptPath?: string) => usage({ sessionId, transcriptPath });
const reconcile = (files: Record<string, string>, fields: Partial<Reconcile> = {}, agent: Partial<MovingAgent> = {}): Reconcile => ({
  agent: { ...MOVING, ...agent }, files, recordId: 'record-1', stored: STORED, cwd: CWD, projectPath: PROJECT, database: 'works', place: null, cliPath: '/bin/claude', ...fields,
});
const MOVED = filesOf('record-1', reports(REPORTED, '/new.jsonl'), [start(REPORTED)]);
const MOVED_TO_BACKGROUND = filesOf('record-1', reports(REPORTED), [inBackground(REPORTED)]);
const HELD = filesOf('record-1', null, [start(STORED), inBackground(BACKGROUND)]);

const RECONCILES: Reconcile[] = [
  reconcile(MOVED),
  reconcile(MOVED, { place: 'wsl' }),
  reconcile(MOVED, { database: null }),
  reconcile(MOVED, { database: 'fails' }),
  ...([{ recordId: null }, { recordId: '' }, { stored: null }, { stored: '' }, { cwd: null }, { cwd: '' }, { projectPath: null }, { projectPath: '' }] as const).map((fields) => reconcile(MOVED, fields)),
  reconcile({}),
  reconcile(filesOf('record-1', '{"sess', [start(REPORTED)])),
  reconcile(filesOf('record-1', reports(), [start(REPORTED)])),
  reconcile(filesOf('record-1', reports(STORED), [start(STORED)])),
  reconcile(filesOf('record-1', reports('../../etc'), [start('../../etc')])),
  reconcile(filesOf('record-1', reports(REPORTED))),
  reconcile(filesOf('record-1', reports(REPORTED), [start(REPORTED, { movesConversation: false }), start(NEWER)])),
  reconcile(MOVED, {}, { located: null }),
  reconcile(MOVED, {}, { located: '' }),
  reconcile(MOVED, {}, { located: 'throws' }),
  reconcile(MOVED, {}, { readsStatus: false }),
  reconcile(filesOf('record-1', reports(REPORTED)), {}, { readsStarts: false }),
  // The status names a conversation that went into the background.
  reconcile(MOVED_TO_BACKGROUND),
  reconcile(MOVED_TO_BACKGROUND, { place: 'ssh' }),
  reconcile(MOVED_TO_BACKGROUND, {}, { confirms: [] }),
  reconcile(MOVED_TO_BACKGROUND, {}, { confirms: null }),
  reconcile(MOVED_TO_BACKGROUND, {}, { confirms: 'throws' }),
  // The hooks name another one, in the background.
  ...([{ confirms: 'throws' }, { stops: 'throws' }, {}] as const).map((agent) => reconcile(filesOf('record-1', reports(REPORTED, '/new.jsonl'), [start(REPORTED), inBackground(BACKGROUND)]), {}, agent)),
  // Only the hooks do.
  reconcile(HELD),
  reconcile(HELD, { place: 'wsl' }),
  reconcile(HELD, { stored: BACKGROUND }),
  reconcile(HELD, { stored: BACKGROUND, cwd: null }, { resolves: STORED }),
  reconcile(HELD, { stored: BACKGROUND }, { resolves: STORED }),
  reconcile(HELD, { cwd: null }),
  reconcile(HELD, { cliPath: null }),
  reconcile(HELD, { cliPath: '' }),
  reconcile(HELD, { database: 'fails' }),
  reconcile(HELD, {}, { confirms: [] }),
  reconcile(HELD, {}, { confirms: null }),
  reconcile(HELD, {}, { confirms: 'throws' }),
  reconcile(HELD, {}, { stops: null }),
  reconcile(HELD, {}, { stops: false }),
  reconcile(HELD, {}, { stops: 'throws' }),
  reconcile(HELD, {}, { readsStarts: false }),
  reconcile(HELD, {}, { resolves: STORED }),
  reconcile(HELD, { place: 'wsl' }, { resolves: BACKGROUND }),
  reconcile(HELD, {}, { resolves: 'not an id' }),
  reconcile(HELD, {}, { resolves: 'throws' }),
  reconcile(filesOf('record-1', null, [inBackground(BACKGROUND), inBackground(NEWER), inBackground(BACKGROUND), inBackground('no id')])),
  reconcile(filesOf('record-1', null, [inBackground(BACKGROUND), inBackground(NEWER)]), {}, { confirms: [BACKGROUND] }),
  // The lines of the file.
  reconcile(filesOf('record-1', null, ['torn {"type":"session_start"\r\n', `${JSON.stringify(inBackground(BACKGROUND))}\r`, JSON.stringify(inBackground(NEWER))]), {}, { confirms: [NEWER] }),
  reconcile(filesOf('record-1', null, [{ type: 'tool', detail: 'session_start' }, { type: 'session_start' }, { ...inBackground(BACKGROUND), detail: 'one\u2028two' }, { ...inBackground(NEWER), detail: 'one\u0085two' }])),
];

// A worktree that got another name.

interface RenamedAgent {
  /** Left out for an agent that resumes from each place it reads. */
  locatesForResume?: string | null;
  located: string | null;
  /** Left out for an agent that keeps nothing by folder. */
  relocates?: 'moves' | 'throws';
}

interface Renamed {
  agent: RenamedAgent;
  agentSessionId: string | null;
  oldCwd: string | null;
  newCwd: string;
  projectPath: string | null;
  place: PlaceName | null;
}

async function renamedStory(input: Renamed): Promise<unknown> {
  const { agent } = input;
  const asked: unknown[] = [];
  const locate = (step: string, answer: string | null) => async (id: string, cwd: string, place: CliPlace | null, ...more: unknown[]) => {
    asked.push([step, id, cwd, placeIdentity(place), ...more]);
    if (answer === 'throws') throw new Error('no answer');
    return answer;
  };
  const { locatesForResume, relocates } = agent;
  const adapter = {
    locateSessionHistoryFile: locate('locate', agent.located),
    ...(locatesForResume === undefined ? {} : { locateResumeHistoryFile: locate('locate for a resume', locatesForResume) }),
    ...(relocates === undefined ? {} : {
      onProjectRelocated: async (from: string, to: string) => {
        asked.push(['relocate', from, to]);
        if (relocates === 'throws') throw new Error('no answer');
      },
    }),
  } as unknown as AgentAdapter;
  const { agentSessionId, oldCwd, newCwd, projectPath } = input;
  await migrateResumeCwdIfRenamed({ adapter, agentSessionId, canResume: true, oldCwd, newCwd, projectPath, place: placeOf(input.place) });
  return asked;
}

const renamed = (fields: Partial<Renamed> = {}, agent: Partial<RenamedAgent> = {}): Renamed => ({
  agent: { located: null, relocates: 'moves', ...agent }, agentSessionId: STORED, oldCwd: '/projects/app/.kangentic/worktrees/old-name-6eb72164',
  newCwd: '/projects/app/.kangentic/worktrees/new-name-6eb72164', projectPath: '/projects/app', place: null, ...fields,
});
const RENAMES: Renamed[] = [
  renamed(),
  ...([{ agentSessionId: null }, { agentSessionId: '' }, { oldCwd: null }, { oldCwd: '' }, { projectPath: null }, { projectPath: '' }] as const).map((fields) => renamed(fields)),
  // What the agent finds from the new folder.
  renamed({}, { located: '/somewhere/a.jsonl' }),
  renamed({}, { located: '' }),
  renamed({}, { located: 'throws' }),
  renamed({}, { located: '/somewhere/a.jsonl', locatesForResume: null }),
  renamed({}, { locatesForResume: '/somewhere/a.jsonl' }),
  renamed({}, { locatesForResume: 'throws' }),
  renamed({}, { relocates: undefined }),
  renamed({}, { relocates: 'throws' }),
  renamed({ place: 'wsl' }),
  renamed({ place: 'ssh' }),
  renamed({ place: 'ssh' }, { located: '/somewhere/a.jsonl' }),
  // Which folder it last ran in.
  ...[
    '/projects/app', '/projects/app/.kangentic/worktrees', '/projects/app/.kangentic/worktrees-more/x', '/projects/app/.kangentic/worktrees/a/src', '/projects/app/.kangentic/worktrees/..x',
    '/projects/app/.kangentic/worktrees/new-name-6eb72164/', '/projects/app/.kangentic/worktrees/NEW-name-6eb72164', '/projects/app/src/../.kangentic/worktrees/old', '/elsewhere',
  ].map((oldCwd) => renamed({ oldCwd })),
  renamed({ projectPath: '/projects/app/' }),
];
const windowsRenamed = (oldCwd: string, newCwd = 'C:\\Projects\\App\\.kangentic\\worktrees\\7') => renamed({ oldCwd, newCwd, projectPath: 'C:\\Projects\\App' });

interface Holding {
  agent: MovingAgent;
  files: Record<string, string>;
  agentSessionId: string;
  cwd: string | null;
  place: PlaceName | null;
}

async function holdingStory(input: Holding): Promise<unknown> {
  const asked: unknown[] = [];
  const adapter = movingAdapter(input.agent, asked);
  const target = serializeCliTarget(placeOf(input.place));
  const answer = await backgroundSessionHoldingConversation({
    adapter, projectPath: PROJECT, recordId: 'record-1', agentSessionId: input.agentSessionId, cwd: input.cwd,
    cliTarget: target === null ? null : JSON.parse(target) as StoredCliTarget, sessionStarts: startsReader(adapter, PROJECT, 'record-1'),
  });
  return { answer, asked };
}
const holding = (fields: Partial<Holding> = {}, agent: Partial<MovingAgent> = {}): Holding =>
  ({ agent: { ...MOVING, ...agent }, files: HELD, agentSessionId: STORED, cwd: CWD, place: null, ...fields });

// Whether the conversation is still there.

interface GuardAgent {
  readsStatus?: boolean;
  /** Left out for an agent that cannot prove a conversation gone. */
  gone?: boolean | { gone: false; refusedBy: string } | { gone: true } | 'throws';
  goneWithoutPath?: boolean;
  goneOnHost?: boolean | 'throws';
  facts?: { folder: string; messages: string } | 'throws';
}

interface Guard {
  agent: GuardAgent;
  files: Record<string, string>;
  /** A text is a session whose row is gone. */
  records: Array<SessionRecord | string>;
  agentSessionId: string;
  projectPath: string | null;
  /** Left out by a caller that cannot say. */
  place?: PlaceName | null;
  resumeFromCwd: string | null;
}

function guardAdapter(agent: GuardAgent, asked: unknown[]): AgentAdapter {
  const answer = async <T>(value: T | 'throws'): Promise<T> => {
    if (value === 'throws') throw new Error('no answer');
    return value as T;
  };
  return {
    runtime: agent.readsStatus === false ? {} : { statusFile: { parseStatus } },
    provesConversationGoneWithoutReportedPath: agent.goneWithoutPath,
    ...(agent.gone === undefined ? {} : {
      proveConversationGone: (of: { agentSessionId: string; reportedPaths: readonly string[]; cwd: string; place: CliPlace | null }) => {
        asked.push(['gone', of.agentSessionId, of.reportedPaths, of.cwd, identityOf(of.place)]);
        return answer(agent.gone);
      },
    }),
    ...(agent.goneOnHost === undefined ? {} : {
      proveConversationGoneOnHost: (of: { agentSessionId: string; reportedHostPaths: readonly string[]; place: CliPlace }) => {
        asked.push(['gone on host', of.agentSessionId, of.reportedHostPaths, identityOf(of.place)]);
        return answer(agent.goneOnHost);
      },
    }),
    ...(agent.facts === undefined ? {} : {
      describeResumeTranscript: (of: { transcriptPath: string; cwd: string; place: CliPlace | null }) => {
        asked.push(['facts', of.transcriptPath, of.cwd, identityOf(of.place)]);
        return answer(agent.facts);
      },
    }),
  } as unknown as AgentAdapter;
}

/** The keys in the order the port's type has, which `shared-types` fixes. */
const ordered = (evidence: ResumeEvidenceSummary | null) => (evidence === null ? null : Object.fromEntries(
  (['turns', 'agentReport', 'transcript', 'cwd', 'account', 'transcriptFolder', 'transcriptMessages', 'goneCheck', 'previousEnd'] as const)
    .filter((key) => evidence[key] !== undefined).map((key) => [key, evidence[key]]),
));

async function guardStory(input: Guard): Promise<unknown> {
  const asked: unknown[] = [];
  const adapter = guardAdapter(input.agent, asked);
  const records = input.records.map((of) => (typeof of === 'string' ? folderOnlyRecord(of) : of));
  const { verdict, evidence, promptOwed } = await assessResumeConversationWithEvidence({
    adapter, agentSessionId: input.agentSessionId, records, cwd: CWD, projectPath: input.projectPath, resumeFromCwd: input.resumeFromCwd,
    ...(input.place === undefined ? {} : { place: placeOf(input.place) }),
  });
  const lineage = { adapter, agentSessionId: input.agentSessionId, records, projectPath: input.projectPath ?? '' };
  return {
    assessment: { verdict, evidence: ordered(evidence), ...(promptOwed ? { promptOwed } : {}) },
    asked,
    hadTurns: lineageHadTurns(lineage),
    transcriptsMissing: await lineageTranscriptsMissing(lineage),
    owedPrompt: owedPromptOf(records),
  };
}

const row = (fields: Partial<SessionRecord> = {}) => record({ agent_session_id: STORED, prompt: 'Do it', ...fields });
const guard = (files: Record<string, string>, records: Array<SessionRecord | string> = ['record-1'], agent: GuardAgent = {}, fields: Partial<Guard> = {}): Guard =>
  ({ agent: { gone: true, ...agent }, files, records, agentSessionId: STORED, projectPath: PROJECT, resumeFromCwd: null, ...fields });
const reported = (tokens: Partial<SessionUsage['contextWindow']> = {}, cost = 0, fields: Partial<SessionUsage> = { sessionId: STORED, transcriptPath: TRANSCRIPT }) =>
  filesOf('record-1', usage(fields, tokens, cost));
const NO_TURN = reported();
const TURN = reported({ totalOutputTokens: 5 });
const THERE = { [TRANSCRIPT]: '{}' };
const hook = (transcriptPath: unknown) => ({ type: 'session_start', hookContext: JSON.stringify({ transcript_path: transcriptPath }) });
const events = (...lines: Array<object | string>) => filesOf('record-1', null, lines);
const REFUSED = { gone: false, refusedBy: 'other_home' } as const;
const onSsh = (fields: Partial<SessionRecord> = {}) => row({ cli_target: serializeCliTarget(SSH), ...fields });

const GUARDS: Guard[] = [
  guard(NO_TURN),
  guard({ ...NO_TURN, ...THERE }),
  guard(NO_TURN, ['record-1'], {}, { projectPath: null }),
  guard(NO_TURN, ['record-1'], {}, { projectPath: '' }),
  guard(NO_TURN, []),
  guard(NO_TURN, ['record-1'], { readsStatus: false }),
  guard(reported({}, 0, { sessionId: REPORTED, transcriptPath: TRANSCRIPT })),
  guard(reported({}, 0, { transcriptPath: TRANSCRIPT })),
  guard(reported({ usedTokens: 1 }, 0, { sessionId: STORED, transcriptPath: '' })),
  guard(filesOf('record-1', '{"torn')),
  // A turn, by each number.
  guard(TURN),
  guard(reported({ usedTokens: 1 })),
  guard(reported({ totalInputTokens: 1 })),
  guard(reported({}, 0.01)),
  ...(['total_input_tokens', 'total_output_tokens', 'total_cost_usd'] as const).flatMap((column) => [guard({}, [row({ [column]: 1 })]), guard({}, [row({ [column]: 0 })])]),
  // Proof that it is gone.
  guard(TURN, ['record-1'], { gone: undefined }),
  guard(TURN, ['record-1'], { gone: false }),
  guard(TURN, ['record-1'], { gone: { gone: true } }),
  guard(TURN, ['record-1'], { gone: REFUSED }),
  guard(TURN, ['record-1'], { gone: 'throws' }),
  guard({}, [row({ total_cost_usd: 1 })], { goneWithoutPath: true }),
  // The row alone names the transcript.
  guard({}, [row({ transcript_path: TRANSCRIPT })]),
  guard({}, [row({ transcript_path: TRANSCRIPT })], { gone: REFUSED }),
  guard({}, [row({ transcript_path: TRANSCRIPT })], { gone: undefined }),
  guard({}, [row({ transcript_path: TRANSCRIPT })], { gone: 'throws' }),
  guard(THERE, [row({ transcript_path: TRANSCRIPT })]),
  guard({}, [row({ transcript_path: '' })]),
  // The agent reported no transcript, and the row names one that is not there.
  guard(reported({}, 0, { sessionId: STORED, transcriptPath: '' }), [row({ transcript_path: TRANSCRIPT })]),
  // Several sessions, and each path once.
  guard({ ...reported({}, 0, { transcriptPath: '/b.jsonl' }), ...filesOf('record-2', usage({ transcriptPath: '/c.jsonl' }, { usedTokens: 9 })) }, [
    row({ transcript_path: '/a.jsonl' }), row({ id: 'record-2', transcript_path: '/b.jsonl', prompt: null }), row({ id: 'record-3', transcript_path: '/a.jsonl', prompt: 'First' }),
  ]),
  guard(filesOf('record-2', usage({ sessionId: STORED, transcriptPath: TRANSCRIPT })), [row(), 'record-2']),
  // The marks of a launch.
  guard({}, [row({ launch_failed_at: 'mark' })]),
  guard({ ...NO_TURN, ...THERE }, [row({ launch_failed_at: 'mark', agent_never_ran_at: 'mark' })]),
  guard(TURN, [row({ launch_failed_at: 'mark' })]),
  guard({}, [row(), row({ id: 'record-2', launch_failed_at: 'mark' })]),
  guard({}, [row({ agent_never_ran_at: 'mark' })]),
  guard({}, [row({ agent_never_ran_at: '' })]),
  guard({}, [row({ agent_never_ran_at: 'mark', agent_session_id: REPORTED })]),
  guard({}, [row({ started_at: 'b' }), row({ id: 'record-2', started_at: 'a', agent_never_ran_at: 'mark' })]),
  guard({}, [row({ started_at: 'a' }), row({ id: 'record-2', started_at: 'b', agent_never_ran_at: 'mark' })]),
  guard({}, [row({ started_at: 'a' }), row({ id: 'record-2', started_at: 'a', agent_never_ran_at: 'mark' })]),
  guard({}, [row({ started_at: 'a' }), row({ id: 'record-2', started_at: '', agent_never_ran_at: 'mark' })]),
  // The CLI said that there is no such conversation.
  guard(TURN, [row({ conversation_missing_at: 'mark' })], { gone: false }),
  guard({ ...TURN, ...THERE }, [row({ conversation_missing_at: 'mark' })], { gone: false }),
  guard(TURN, [row({ conversation_missing_at: 'mark', agent_session_id: REPORTED })], { gone: false }),
  guard(TURN, [row(), row({ id: 'record-2', conversation_missing_at: 'mark' })], { gone: false }),
  guard(TURN, ['record-1', row({ id: 'record-2', conversation_missing_at: 'mark' })], { gone: false }),
  guard(reported({ usedTokens: 1 }, 0, { transcriptPath: 'relative.jsonl' }), [row({ conversation_missing_at: 'mark' })], { gone: false }),
  guard({ '/a.jsonl': '', ...TURN }, [row({ conversation_missing_at: 'mark', transcript_path: '/a.jsonl' })], { gone: false }),
  guard({}, [row({ conversation_missing_at: 'mark', total_cost_usd: 1 })], { goneWithoutPath: true, gone: false }),
  // The hooks.
  guard(events(hook(TRANSCRIPT), { type: 'session_end' })),
  guard({ ...events(hook(TRANSCRIPT)), ...THERE }),
  guard(events(hook(TRANSCRIPT), { type: 'tool_start' })),
  guard(events({ type: 'tool_start' }, hook(TRANSCRIPT))),
  guard(events({ type: 'session_end' })),
  guard(events(hook('/a.jsonl'), hook('/b.jsonl'))),
  guard(events(hook(''), hook(7), { type: 'session_start', hookContext: 'null' }, { type: 'session_start', hookContext: '{to' }, { type: 'session_start', hookContext: 5 }, { type: 'session_start' }, hook('/b.jsonl'))),
  guard(events('\n \t\r\n', hook(TRANSCRIPT), '{"type":"tool')),
  guard(events(hook(TRANSCRIPT), 'null\n')),
  guard(events({ type: 'tool_start' }, 'null\n')),
  guard(events(hook(TRANSCRIPT), '[]\n')),
  guard(events(hook(TRANSCRIPT), '5\n')),
  guard(events(hook(TRANSCRIPT), { type: 7 })),
  guard(events(hook(TRANSCRIPT), { type: 'tool_start', detail: 'half \ud83d' })),
  guard(events(hook(TRANSCRIPT), { type: 'tool_start', detail: 'C:\\ud83d and \\\ude00 "\u{1F680}"' })),
  guard(events(hook('/half \ud83d.jsonl'))),
  guard({ ...events(hook('/other.jsonl')), ...NO_TURN }),
  guard({ ...events(hook('/other.jsonl')), ...reported({}, 0, { sessionId: REPORTED, transcriptPath: TRANSCRIPT }) }),
  // What the transcript holds.
  guard({ ...TURN, ...THERE }, ['record-1'], { gone: false, facts: { folder: 'cwd', messages: 'yes' } }),
  guard({ ...TURN, ...THERE }, ['record-1'], { gone: REFUSED, facts: { folder: 'other', messages: 'unknown' } }),
  guard({ ...NO_TURN, ...THERE }, ['record-1'], { facts: 'throws' }),
  guard(TURN, ['record-1'], { facts: { folder: 'cwd', messages: 'yes' } }),
  // Where it ran before.
  guard(NO_TURN, ['record-1'], {}, { resumeFromCwd: `${CWD}/` }),
  guard(NO_TURN, ['record-1'], {}, { resumeFromCwd: PROJECT }),
  guard(NO_TURN, ['record-1'], {}, { resumeFromCwd: '' }),
  // How the last session ended.
  ...([
    { status: 'suspended', suspended_by: 'user' }, { status: 'suspended', suspended_by: 'system' }, { status: 'suspended', suspended_by: 'auto' }, { status: 'suspended', suspended_by: 'low_memory' }, { status: 'suspended', suspended_by: null },
    { status: 'suspended', suspended_by: 'later' as 'user' }, { status: 'exited', exit_code: null }, { status: 'exited', exit_code: 0 }, { status: 'exited', exit_code: 1 }, { status: 'orphaned' }, { status: 'running' }, { status: 'queued' }, { status: 'later' as 'queued' },
  ] satisfies Array<Partial<SessionRecord>>).map((fields) => guard({}, [row(fields)])),
  // Another computer or distro.
  guard(NO_TURN, ['record-1'], {}, { place: 'wsl' }),
  guard(TURN, ['record-1', row({ id: 'record-2' })], {}, { place: 'wsl' }),
  guard(NO_TURN, [row()], {}, { place: 'wsl', resumeFromCwd: CWD }),
  guard(NO_TURN, [row()], {}, { place: null }),
  guard(TURN, [row({ cli_target: serializeCliTarget(WSL) })], {}, { place: null }),
  guard(TURN, [row({ cli_target: serializeCliTarget(WSL) })], { facts: { folder: 'cwd', messages: 'yes' } }, { place: 'wsl' }),
  guard(TURN, [row({ cli_target: serializeCliTarget(WSL) })]),
  guard(TURN, [row({ cli_target: '{"kind":"other"}' })], {}, { place: null }),
  // A host.
  guard(TURN, [onSsh()], { goneOnHost: true }, { place: 'ssh-files' }),
  guard(NO_TURN, [onSsh()], { goneOnHost: true }, { place: 'ssh-files' }),
  guard(TURN, [onSsh()], { goneOnHost: false }, { place: 'ssh-files' }),
  guard(TURN, [onSsh()], { goneOnHost: 'throws' }, { place: 'ssh-files' }),
  guard(TURN, [onSsh()], {}, { place: 'ssh-files' }),
  guard(TURN, [onSsh()], { goneOnHost: true }, { place: 'ssh' }),
  guard(TURN, [onSsh()], { goneOnHost: true }, { place: 'ssh-other' }),
  guard(TURN, [onSsh()], { goneOnHost: true }),
  guard({}, [onSsh({ total_cost_usd: 1 })], { goneOnHost: true }, { place: 'ssh-files' }),
  guard({}, [onSsh({ total_cost_usd: 1, transcript_path: '/srv/app/a.jsonl' }), onSsh({ id: 'record-2', transcript_path: '/home/dev/b.jsonl' }), onSsh({ id: 'record-3', transcript_path: '/srv/app/a.jsonl' })], { goneOnHost: true }, { place: 'ssh-files' }),
  guard(events(hook('/home/dev/c.jsonl')), [onSsh()], { goneOnHost: true }, { place: 'ssh-files' }),
  guard({}, [onSsh({ launch_failed_at: 'mark' })], { goneOnHost: true }, { place: 'ssh-files' }),
  guard({}, [onSsh({ agent_never_ran_at: 'mark' })], { goneOnHost: true }, { place: 'ssh-files' }),
  guard(TURN, [onSsh({ agent_never_ran_at: 'mark' })], { goneOnHost: false }, { place: 'ssh-files' }),
  guard(TURN, [row()], { goneOnHost: true }, { place: 'ssh-files' }),
  guard(TURN, [row(), onSsh({ id: 'record-2' })], { goneOnHost: true }, { place: 'ssh-files' }),
  guard(TURN, [onSsh(), row({ id: 'record-2' })], { goneOnHost: true }, { place: null }),
  guard(TURN, ['record-1', onSsh({ id: 'record-2' })], { goneOnHost: true }),
  // A report that names no path, over a row that does.
  ...[{}, THERE].map((there) => guard({ ...reported({}, 0, { sessionId: STORED, transcriptPath: '' }), ...there }, [row({ transcript_path: TRANSCRIPT })])),
  // Marks that are empty.
  guard({}, [row({ launch_failed_at: '' })]),
  guard(TURN, [row({ conversation_missing_at: '' })], { gone: false }),
  guard({}, [row({ started_at: '', agent_never_ran_at: 'mark' }), row({ id: 'record-2', started_at: 'a' })]),
  guard({}, [row({ started_at: '', agent_never_ran_at: 'mark' })]),
];

const WINDOWS_TRANSCRIPT = 'C:\\Users\\dev\\.claude\\a.jsonl';
const windowsGuard = (path: string, records: Array<SessionRecord | string>, fields: Partial<Guard> = {}) =>
  guard(filesOf('record-1', usage({ sessionId: STORED, transcriptPath: path }, { usedTokens: 1 })), records, { gone: false }, fields);

const lineageRow = (id: string, fields: Partial<SessionRecord> = {}) => record({ id, agent_session_id: STORED, started_at: `started-${id}`, ...fields });
const lineage = (records: SessionRecord[], retiring: string | null, resumed: string) => {
  const found = resolveResumeLineage({ taskRecords: records, retiringRecordId: retiring, resumedAgentSessionId: resumed });
  // Nothing reads the place of a session that is not there.
  return { ...found, lineage: found.lineage.filter((of) => of !== null).map((of) => ('task_id' in of ? of : of.id)) };
};
const LINEAGE = [lineageRow('a', { agent_session_id: REPORTED }), lineageRow('b', { suspended_at: 'paused', exited_at: 'ended' }), lineageRow('c', { exited_at: 'ended' }), lineageRow('d')];

// What a recap is made of.

interface GitAnswers {
  [args: string]: string | null;
}

/** The original's git state on answers of our own. A `null` is a git that fails. */
async function gitStory(baseBranch: string, answers: GitAnswers): Promise<unknown> {
  const asked: unknown[] = [];
  setRemoteGitResolver((directory) => ({
    run: async (args: readonly string[]) => {
      asked.push([directory, ...args]);
      const answer = answers[args.join(' ')];
      if (typeof answer !== 'string') throw new Error('fatal: no');
      return { code: 0, stdout: Buffer.from(answer), stderr: '' };
    },
  }) as unknown as RemoteGitRunner);
  try {
    return { state: await readRecapGitState(CWD, baseBranch), asked };
  } finally {
    setRemoteGitResolver(null);
  }
}
const HEAD = { 'rev-parse --abbrev-ref HEAD': 'fix-login\n' };
const verify = (base: string, answer: string | null = 'abc\n') => ({ [`rev-parse --verify --quiet ${base}`]: answer });
const log = (base: string, answer: string | null) => ({ [`log --oneline --no-decorate -n20 ${base}..HEAD`]: answer });
const changes = (answer: string | null) => ({ '--no-optional-locks status --short': answer });

/** When a read that takes `after` is given up at `wait`. */
async function withinStory(after: number, wait: number, fails: boolean): Promise<unknown> {
  const time = new VirtualTime();
  const restore = time.install();
  let answer: unknown = null;
  try {
    const read = new Promise<string | null>((resolve, reject) => {
      setTimeout(() => (fails ? reject(new Error('no worker')) : resolve('read')), after);
    });
    void within(read, wait).then((outcome) => { answer = [time.now, outcome.value]; });
    await time.advanceAsync(10_000);
  } finally {
    restore();
  }
  return answer;
}

/** What the search worker is asked for a summary, a tail and a summary again, when it answers each after a while. */
async function workerStory(after: number, answer: string | null, fails: boolean): Promise<unknown> {
  const time = new VirtualTime();
  const restore = time.install();
  const askWorker = retrievalClient.call;
  const asked: unknown[] = [];
  const answers: unknown[] = [];
  retrievalClient.call = ((method: string, params: unknown, options?: unknown) => new Promise((resolve, reject) => {
    asked.push([method, params, options ?? null]);
    setTimeout(() => (fails ? reject(new Error('no worker')) : resolve(answer)), after);
  })) as typeof retrievalClient.call;
  try {
    const sources = createExpiredRecapSources('project-1');
    void (async () => {
      answers.push(await sources.readTaskSummary('task-1'));
      answers.push(await sources.readConversationTail('conversation-1', 40));
      answers.push(await sources.readTaskSummary('task-2'));
    })();
    await time.advanceAsync(10_000);
  } finally {
    retrievalClient.call = askWorker;
    restore();
  }
  return { asked, answers };
}

export const recordings = {
  'session-lifecycle': lifecycle,
  'queued-record-kind': {
    call: queuedRecordKind,
    inputs: [{}, { agent_session_id: null }, { agent_session_id: '' }, { agent_never_ran_at: 'mark' }, { agent_never_ran_at: '' }].map((fields) => [record(fields)]),
  },
  'resume-id': { call: reconcileStory, inputs: RECONCILES.map((input) => [input]), files: (input: Reconcile) => input.files, platform: 'linux' },
  'background-session': {
    call: holdingStory,
    inputs: [
      holding(), holding({ place: 'wsl' }), holding({ agentSessionId: BACKGROUND }), holding({ cwd: null }), holding({ cwd: '' }), holding({ files: {} }),
      holding({}, { confirms: 'throws' }), holding({}, { stops: null }), holding({}, { readsStatus: false }), holding({}, { readsStarts: false }),
    ].map((input) => [input]),
    files: (input: Holding) => input.files,
    platform: 'linux',
  },
  'resume-folder': { call: renamedStory, inputs: RENAMES.map((input) => [input]), platform: 'linux' },
  'resume-folder-on-windows': {
    call: renamedStory,
    inputs: [
      'C:\\Projects\\App\\.kangentic\\worktrees\\old', 'c:\\projects\\app\\.kangentic\\worktrees\\old', 'C:/Projects/App/.kangentic/worktrees/old', 'c:\\projects\\app\\.KANGENTIC\\worktrees\\7',
      'D:\\Projects\\App\\.kangentic\\worktrees\\old', 'C:\\Projects\\App', 'C:\\Projects\\App\\.kangentic\\worktrees\\old\\src',
    ].map((oldCwd) => [windowsRenamed(oldCwd)]),
    platform: 'win32',
  },
  'resume-guard': { call: guardStory, inputs: GUARDS.map((input) => [input]), files: (input: Guard) => input.files, platform: 'linux' },
  'resume-guard-on-windows': {
    call: guardStory,
    inputs: [
      windowsGuard(WINDOWS_TRANSCRIPT, [row({ conversation_missing_at: 'mark' })]),
      windowsGuard('/home/dev/a.jsonl', [row({ conversation_missing_at: 'mark' })]),
      windowsGuard('/home/dev/a.jsonl', [row({ conversation_missing_at: 'mark', cli_target: serializeCliTarget(WSL) })]),
      windowsGuard('/mnt/c/a.jsonl', [row({ conversation_missing_at: 'mark', cli_target: serializeCliTarget(WSL) })], { place: 'wsl' }),
      windowsGuard(WINDOWS_TRANSCRIPT, ['record-1'], { resumeFromCwd: '\\Projects\\APP\\tree' }),
    ].map((input) => [input]),
    files: (input: Guard) => input.files,
    platform: 'win32',
  },
  'resume-lineage': {
    call: lineage,
    inputs: [
      [LINEAGE, 'b', STORED], [LINEAGE, 'c', STORED], [LINEAGE, 'd', REPORTED], [LINEAGE, 'a', STORED], [LINEAGE, 'gone', STORED], [LINEAGE, null, STORED], [LINEAGE, '', STORED], [[], 'gone', STORED], [[], null, STORED],
    ],
  },
  'recap-git-state': {
    call: gitStory,
    inputs: [
      ['main', { ...HEAD, ...verify('origin/main'), ...log('origin/main', 'a one \r\n\n b two\n'), ...changes(' M a.ts\n?? b.ts  \n') }],
      ['main', { ...HEAD, ...verify('origin/main', null), ...verify('main'), ...log('main', 'a one'), ...changes('') }],
      ['main', { ...HEAD, ...verify('origin/main', ' \n'), ...verify('main'), ...log('main', ''), ...changes(null) }],
      ['main', { ...HEAD, ...verify('origin/main'), ...log('origin/main', null), ...verify('main'), ...log('main', 'a one'), ...changes('') }],
      ['main', { ...HEAD, ...verify('origin/main'), ...log('origin/main', ''), ...verify('main'), ...log('main', 'a one'), ...changes('') }],
      ['main', { ...HEAD, ...verify('origin/main', null), ...verify('main', null), ...changes(Array.from({ length: 31 }, (_, index) => ` M ${index}.ts`).join('\n')) }],
      ['main', { 'rev-parse --abbrev-ref HEAD': ' \n', ...changes('') }],
      ['main', {}],
    ],
  },
  'recap-worker': {
    call: workerStory,
    inputs: [[1, 'read', false], [1, null, false], [1_499, 'read', false], [1_501, 'read', false], [5, null, true], [1_501, null, true]],
  },
  'recap-wait': {
    call: withinStory,
    inputs: [[1, 1_500, false], [1_499, 1_500, false], [1_500, 1_500, false], [1_501, 1_500, false], [5, 1_500, true], [1_501, 1_500, true], [2_999, 3_000, false], [3_001, 3_000, false]],
  },
};

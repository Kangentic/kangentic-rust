// Runs a list of commands of the original with a made-up app around it: real tables in memory, and a list of what the
// commands asked of everything else. `src/tests/world.rs` has the same for the port.
import { createHash } from 'node:crypto';
import { promises } from 'node:fs';
import Database from 'better-sqlite3';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { renderStructuredTranscript, type StructuredTranscriptRequest } from '../../../../../../src/main/agent/commands/structured-transcript';
import type { AgentSlotsReading, CommandContext, CommandResponse, TaskKnowledgeRead, TaskRunningWork } from '../../../../../../src/main/agent/commands/types';
import { handleMoveTaskToProject } from '../../../../../../src/main/agent/commands/task-commands';
import { artifactToolsReporter, localArtifactsMoveRefusal } from '../../../../../../src/main/agent/commands/artifact-commands';
import { resetArtifactBuilds } from '../../../../../../src/main/artifacts/local/artifact-builds';
import { localArtifactEvents } from '../../../../../../src/main/artifacts/local/local-artifact-service';
import { LocalArtifactStore } from '../../../../../../src/main/artifacts/local/local-artifact-store';
import { records as servedRecords, setDesignServeDeps } from '../../../../../../src/main/design-serve/design-serve';
import { PATHS } from '../../../../../../src/main/config/paths';
import { projectDbs, resetGlobalDb } from '../../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { attachmentFromBytes } from '../../../../../../src/main/db/repositories/attachment-utils';
import { WorkflowRepository } from '../../../../../../src/main/db/repositories/workflow-repository';
import { WorkflowRequestError } from '../../../../../../src/main/workflows/workflow-requests';
import { RemoteGitUnavailableError, setRemoteGitResolver } from '../../../../../../src/main/git/remote-git';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import { RefusalError } from '../../../../../../src/shared/error-reporting/refusal';
import type { OwnerApproval } from '../../../../../../src/main/running-work-approval/owner-approval';
import { setTaskAccountSwitcher, type TaskAccountSwitchResult } from '../../../../../../src/main/accounts/account-task-switch';
import { setBoardPriorityLevelLookup } from '../../../../../../src/main/config/board-config/priority-levels';
import { agentPathsForProject } from '../../../../../../src/main/remote/host-paths';
import { PortForwardPlan, setPortForwardPlan } from '../../../../../../src/main/remote/port-forward-plan';
import type { PortForwardStatus } from '../../../../../../src/main/remote/protocol/messages';
import type { CliPlace } from '../../../../../../src/main/agent/shared/cli-target';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { usageStatsService } from '../../../../../../src/main/usage-stats/usage-stats-service';
import { DEFAULT_DESIGN_GUIDE_RULES } from '../../../../../../src/shared/artifacts/design-guide';
import { applyGuideChanges } from '../../../../../../src/shared/artifacts/design-guide-changes';
import { applyBoardPromptChange, normalizeBoardPromptEntries, type BoardPromptFiles } from '../../../../../../src/shared/board/board-prompts';
import { englishText } from '../../../../../../src/shared/i18n/english';
import type { RunGroup } from '../../../../../../src/shared/sessions/column-run-order';
import type { AutomationRunAgainResult, BoardProfile, DesignGuideChange, GitTaskChangesResult, PlanApproval, PRLinkStatus, ProjectRemote, ResolveIssueLinkResult, SessionSummary, SubagentUsageTotals, Swimlane, Task, TaskFanOut, TaskMoveInput, TaskReport, TranscriptEntry, UsageDashboardStats } from '../../../../../../src/shared/types';

export const NOW = '2026-12-24T09:08:07.654Z';
export const id = (number: number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;
export const [TO_DO, PLANNING, EXECUTING, CODE_REVIEW, TESTING, MERGE, DONE] = [1, 2, 3, 4, 5, 6, 7].map(id);
export const [B_TO_DO, , B_EXECUTING, , , , B_DONE] = [8, 9, 10, 11, 12, 13, 14].map(id);

export type Values = Record<string, unknown>;

/** Everything a step can change, too. */
export interface World {
  /** SQL that fills the tables of a project, `a` or `b`. */
  rows?: { a?: string[]; b?: string[] };
  priorities?: Array<{ label: string; color: string }>;
  labelColors?: Record<string, string>;
  /** What the agent of a task does. None unless given. */
  states?: Record<string, 'running' | 'starting' | 'queued' | 'suspended' | 'none' | 'unreadable'>;
  groups?: Record<string, RunGroup>;
  work?: Record<string, TaskRunningWork>;
  /** The tasks with an agent, or with one that starts. */
  live?: string[];
  approval?: OwnerApproval;
  knowledge?: { indexOn: false } | { indexOn: true; summariesOn: boolean; byTask: Record<string, unknown> };
  /** The folder of project a. `/a` unless given. */
  path?: string;
  remote?: ProjectRemote;
  gitlab?: string[];
  profiles?: BoardProfile[];
  prompts?: { team: unknown; local: unknown };
  /** Why a board's file cannot be written. */
  fileRefusal?: string;
  /** Why a changed column is not in the board's file. */
  notSaved?: string;
  /** What running an automation again gives. */
  run?: AutomationRunAgainResult;
  account?: TaskAccountSwitchResult;
  ports?: { range?: { rangeStart?: number; rangeEnd?: number }; leases?: Lease[]; busy?: number[] };
  /** The host of the project, when it can be reached. A text is why its ports cannot be read. */
  host?: { listening: number[] | string; forwards?: PortForwardStatus[] | string; files?: Record<string, HostFile>; presence?: Array<'present' | 'absent'> | string; answers?: string[][] } | null;
  /** The files on this computer, with their text. A long one is a text repeated before its end. */
  disk?: Record<string, string | { text: string; times: number; end: string }>;
  /** The files agents keep their conversations in, by the agent's own id. An error is why the search failed. */
  located?: Record<string, string | { error: string }>;
  /** What the file of a conversation says, and what the app kept of one whose file is gone. */
  conversation?: { entries: TranscriptEntry[]; path?: string | null; saved?: { entries: TranscriptEntry[]; source: 'archive' | 'index' }; error?: string };
  /** Why the search worker does not answer. */
  noWorker?: string;
  summaries?: Record<string, SessionSummary>;
  subagents?: { bySubagentType: SubagentUsageTotals[]; fanOuts: TaskFanOut[] };
  /** What these are, or why they cannot be read. */
  usage?: UsageDashboardStats | string;
  report?: TaskReport | string;
  taskChanges?: GitTaskChangesResult | string;
  slots?: AgentSlotsReading;
  /** Files a phone sent with the call. */
  staged?: Array<{ path: string; name?: string; text: string }>;
  baseBranch?: string;
  /** When the turn of a session began. */
  turns?: Record<string, number>;
  /** Why a note about an edit cannot be kept. */
  noteError?: string;
  /** Why a move that was started fails. */
  moveError?: string;
  /** Why a task's automations cannot be paused, why it cannot move, and which tasks are in a workflow. */
  holdRefusals?: Record<string, string>;
  moveRefusals?: Record<string, string>;
  inWorkflow?: string[];
  planRefusal?: string;
  noGit?: boolean;
  /** Which folder has a branch, or why that is not known. */
  holders?: Record<string, string>;
  branchError?: { host: boolean; message: string };
  issues?: Record<string, ResolveIssueLinkResult>;
  /** What a pull request lookup answers, and the statements that write what it found. */
  pullRequest?: { status: PRLinkStatus; message?: string; sql?: string[]; noTask?: boolean } | { error: string };
  /** The same for the pull request of a promoted item. Nothing is linked unless given. */
  promoted?: { sql: string } | { error: string };
  /** Statements that run once, while a command waits for something else. */
  during?: string[];
  caller?: { callerTaskId?: string | null; callerSessionId?: string | null; callerKind?: 'agent'; via?: 'phone'; ownBoardTaskId?: string | null; designRole?: 'drawer' | 'task_agent' | 'outside' | 'unset' };
  /** What each call about workflows answers, and the tasks and the summary of each workflow by its id. */
  flow?: Values & { tasks?: Record<string, unknown[]>; summary?: Record<string, Values> };
  /** Why a call about workflows fails: a refusal, or a text for any other failure. */
  flowFails?: Record<string, { refused: string } | { failed: string }>;
  notReady?: boolean;
  /** What comes of drawing a picture, and the files of a draft the page asks for. Null is a page with no picture. */
  picture?: {
    width: number; height: number; failedFrames?: string[]; reads?: string[];
    frames?: Array<{ label: string; width: number; height: number; lateMs?: number }>;
    shown?: { base64: string; mimeType: string; width: number; height: number } | null;
    fails?: { selector: 'invalid' | 'missing' } | { step: number; reason: 'invalid' | 'missing' | 'left_board' } | { capture: string } | { other: string };
  } | null;
  /** Where the pictures for the agent go. Without it the caller cannot save one. */
  captures?: { location: 'local' | 'host'; local?: string; fails?: string };
  /** The page that the caller's browser shows, as an Original and as a design kit. */
  original?: Values & { files: Array<{ path: string; text: string }> };
  kit?: { url: string; sheets: string[]; page: string; fragments: Array<string | null>; assets: Record<string, string> } | { detail: string };
  /** The builds that are served, by their task, and whether the project names a command for it. */
  served?: Record<string, Values>;
  serves?: boolean;
  /** The commits that the checkout holds. */
  ancestors?: string[];
  /** The file that cannot be written. */
  noWrite?: string;
  /** What comes of notes for a Design agent. */
  relay?: 'sent' | 'starting' | { refused: string } | { failed: string };
  guide?: { changes: DesignGuideChange[]; source: 'owner' | 'not_owner' | 'unreadable' | 'not_terminal'; lost?: boolean };
}

/** A file on the host: its text, or the lines that its shell answers. */
export type HostFile = string | { lines: string[] } | { error: string };
export interface Lease { port: number; projectId: string; taskId: string }

/** What the files in `stand-ins` answer from. */
declare global { var recordedWorld: World; var recordedCalls: ReturnType<typeof callsOf>; var recordedCommand: string; }

/**
 * A command with its arguments and what changes in the world before it. Or `sql`, with statements for project a, or
 * `files`, with the files to write. One of null goes, and so does all in a folder of null.
 */
export type Step = [command: string, params?: Values, changes?: World] | ['sql', ...string[]] | ['files', Record<string, string | null>];

const literal = (value: unknown) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
export const row = (table: string, values: Values) =>
  `INSERT INTO ${table} (${Object.keys(values).join(', ')}) VALUES (${Object.values(values).map(literal).join(', ')})`;
export const task = (taskId: string, number: number, values: Values = {}) =>
  row('tasks', { id: taskId, title: `Task ${taskId}`, display_id: number, swimlane_id: TO_DO, position: number, created_at: 't', updated_at: 't', ...values });
export const session = (sessionId: string, taskId: string, values: Values = {}) =>
  row('sessions', { id: sessionId, task_id: taskId, session_type: 'claude_agent', command: 'claude', cwd: '/a', started_at: 't', ...values });
export const issueLink = (taskId: string, position: number, values: Values) =>
  row('task_issue_links', { id: `${taskId}-${position}`, task_id: taskId, tracker: 'github', issue_id: String(position), repository: 'a/b', position, created_at: 't', ...values });
export const automation = (automationId: string, columnId: string, values: Values = {}) =>
  row('column_automations', { id: automationId, swimlane_id: columnId, name: `Row ${automationId}`, type: 'move_to_column', trigger: 'turn_end', position: 0, config_json: '{"targetColumn":"Next"}', created_at: 't', updated_at: 't', ...values });

/** An automation's settings and an artifact's members go by name, so their order shows nowhere. */
const inNameOrder = (values: object) => Object.fromEntries(Object.entries(values).sort(([left], [right]) => (left < right ? -1 : 1)));
function readByName(table: string, columns: Values): Values {
  if (table === 'column_automations') return { ...columns, config_json: JSON.stringify(inNameOrder(JSON.parse(String(columns.config_json)) as Values)) };
  if (table === 'tasks') return { ...columns, artifacts: JSON.stringify((JSON.parse(String(columns.artifacts)) as Values[]).map(inNameOrder)) };
  return columns;
}

type Tables = Map<string, Map<number, Values>>;
function tables(db: Database.Database): Tables {
  const names = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%' ORDER BY name").all() as Array<{ name: string }>;
  return new Map(names.map(({ name }) => {
    const rows = db.prepare(`SELECT rowid AS row_number, * FROM "${name}"`).all() as Array<Values & { row_number: number }>;
    return [name, new Map(rows.map(({ row_number, ...columns }) => [row_number, readByName(name, columns)]))];
  }));
}

/** Per table, each row's number with its changed columns. A new row has every column that is not null. */
function changes(before: Tables, after: Tables): Values {
  const changed: Values = {};
  for (const [table, rows] of after) {
    const old = before.get(table) ?? new Map<number, Values>();
    const list = [...new Set([...old.keys(), ...rows.keys()])].sort((left, right) => left - right).flatMap((number) => {
      const is = rows.get(number);
      if (!is) return [[number, null]];
      const columns = Object.entries(is).filter(([column, value]) => JSON.stringify(value) !== JSON.stringify(old.get(number)?.[column] ?? null));
      return columns.length > 0 ? [[number, Object.fromEntries(columns)]] : [];
    });
    if (list.length > 0) changed[table] = list;
  }
  return changed;
}

export const seen = (shown: Task) => [shown.id, shown.title, shown.swimlane_id, shown.updated_at];
export const seenColumn = (column: Swimlane) => [column.id, column.name];

const seenTask = (shown: Task) => [...seen(shown), shown.attachment_count];

/** The original opens the global database by itself when a task is deleted. */
Object.defineProperty(PATHS, 'globalDb', { value: ':memory:' });

/** What the files in `stand-ins` call. */
function callsOf(world: World, note: (...entry: unknown[]) => void) {
  const database = () => projectDbs.get('a') as Database.Database;
  const run = (statements: string[]) => { for (const statement of statements) database().exec(statement); };
  const taskNow = (taskId: string) => new TaskRepository(database()).getById(taskId) ?? null;
  return {
    note,
    forgetVersion: (key: string, version: number) => { if (globalThis.recordedCommand === 'artifact_save') note('forget-version', key, version); },
    mayWrite: (file: string) => { if (world.noWrite && file.endsWith(world.noWrite)) throw new Error('ENOSPC: no space left on device, write'); },
    ready: () => { if (world.notReady) throw new RefusalError('Workflows are not ready yet. Try again in a moment.'); },
    /** Notes a call about workflows, and what the world says to it. */
    flow: (call: string, ...given: unknown[]) => {
      if (call !== 'read' && call !== 'summarize') note(call, ...given);
      const fails = world.flowFails?.[call];
      if (fails) throw 'refused' in fails ? new WorkflowRequestError(fails.refused) : new Error(fails.failed);
      return structuredClone(world.flow?.[call]) as never;
    },
    workflowNow: (workflowId: string, changed: object = {}) => ({ ...new WorkflowRepository(database()).getById(workflowId), ...changed }),
    taskNow,
    /** What happens while a command waits. */
    during: () => { run(world.during ?? []); world.during = []; },
    holdRefusal: (task: { id: string }) => world.holdRefusals?.[task.id] ?? null,
    moveRefusal: (projectId: string, task: { id: string }, toSwimlaneId: string, moverIsTaskAgent: boolean) => {
      note('move-check', projectId, task.id, toSwimlaneId, moverIsTaskAgent);
      return world.moveRefusals?.[task.id] ?? null;
    },
    isInWorkflow: (task: { id: string }) => (world.inWorkflow ?? []).includes(task.id),
    setPlanApproval: (homeProjectId: string, workflowId: string, task: { projectId: string; taskId: string }, value: PlanApproval | null) => {
      note('plan-approval', homeProjectId, workflowId, task.projectId, task.taskId, value);
      if (world.planRefusal) throw new RefusalError(world.planRefusal);
      new TaskRepository(database()).setPlanApproval(task.taskId, value);
      return taskNow(task.taskId);
    },
    linkPullRequest: async (taskId: string, options: { preserveLinkOnNotFound?: boolean; resolveOptions?: { lookupCaller?: string }; onLinked?: (task: Task) => void }) => {
      note('link-pr', taskId, options.resolveOptions?.lookupCaller, options.preserveLinkOnNotFound === true);
      const answer = world.pullRequest ?? { status: 'not-found' as const };
      if ('error' in answer) throw new Error(answer.error);
      run(answer.sql ?? []);
      const found = taskNow(taskId);
      if (answer.sql && found) options.onLinked?.(found);
      return { status: answer.status, task: answer.noTask ? null : found, message: answer.message };
    },
    linkPromoted: async (taskId: string, externalUrl: string, projectPath: string) => {
      note('link-promoted', taskId, externalUrl, projectPath);
      if (!world.promoted) return null;
      if ('error' in world.promoted) throw new Error(world.promoted.error);
      run([world.promoted.sql]);
      return taskNow(taskId);
    },
    resolveIssue: async (text: string, projectPath: string, ownPullRequest: string | null) => {
      note('issue', text, projectPath, ownPullRequest);
      globalThis.recordedCalls.during();
      return world.issues?.[text] ?? { ok: false, refusal: 'not-an-issue', message: `No issue ${text}.` };
    },
    branchHolder: async (projectPath: string, branch: string) => {
      note('branch', projectPath, branch);
      const failed = world.branchError;
      if (failed) throw failed.host ? new RemoteGitUnavailableError(failed.message) : new Error(failed.message);
      return world.holders?.[branch] ?? null;
    },
    report: (error: unknown, { tags, level }: { tags: { command: string; stage: string }; level?: string }) => { note('reported', (error as Error).message, tags.command, tags.stage, level === 'warning'); },
  };
}

const seenPlace = (place: CliPlace | null | undefined) => (place ? [place.kind, place.kind === 'ssh' ? place.hostId : place.distro] : null);
const orThrow = <Value>(value: Value | string | undefined, what: string): Value => {
  if (value === undefined || typeof value === 'string') throw new Error(value ?? `No ${what}.`);
  return structuredClone(value);
};

const adapterOf = agentRegistry.getBySessionType.bind(agentRegistry);
/** The agents, with their files and what those say from the world. */
function answerForAgents(world: World, note: (...entry: unknown[]) => void) {
  agentRegistry.getBySessionType = (sessionType) => {
    const adapter = adapterOf(sessionType);
    if (!adapter) return undefined;
    const read: typeof adapter.parseTranscript = async (agentSessionId, cwd, place, reportedPath) => {
      note('parse', sessionType, agentSessionId, cwd, seenPlace(place), reportedPath ?? null);
      const { entries = [], path = null, error } = world.conversation ?? {};
      if (error) throw new Error(error);
      return { entries: structuredClone(entries), sourcePath: path };
    };
    return Object.assign(Object.create(adapter) as typeof adapter, {
      locateSessionHistoryFile: async (agentSessionId: string, cwd: string, place?: CliPlace | null, reportedPath?: string | null) => {
        note('locate', sessionType, agentSessionId, cwd, seenPlace(place), reportedPath ?? null);
        globalThis.recordedCalls.during();
        const located = world.located?.[agentSessionId] ?? null;
        if (located && typeof located !== 'string') throw new Error(located.error);
        return located;
      },
      parseTranscript: adapter.parseTranscript && read,
    });
  };
  const ask = (method: string, params: unknown) => {
    note('ask', method, JSON.parse(JSON.stringify(params)));
    globalThis.recordedCalls.during();
    if (world.noWorker) throw new Error(world.noWorker);
  };
  const call = async (method: string, params: unknown) => {
    ask(method, params);
    if (method === 'usage.taskSubagents') return world.subagents ?? { bySubagentType: [], fanOuts: [] };
    return await renderStructuredTranscript((params as { request: StructuredTranscriptRequest }).request, async (agentSessionId) => {
      note('saved', agentSessionId);
      return world.conversation?.saved ?? null;
    });
  };
  retrievalClient.call = call as typeof retrievalClient.call;
  usageStatsService.getDashboardStats = async (scope, period) => {
    note('usage', scope, period);
    return orThrow(world.usage, 'usage');
  };
  return {
    listSessionSummaries: async () => {
      ask('sessions.summaries', { projectId: 'a' });
      return structuredClone(world.summaries ?? {});
    },
    readAgentSlots: () => world.slots ?? { running: 0, queued: 0, cap: 8 },
    readTaskReport: async (taskId, options) => {
      note('report', taskId, options.commitLimit ?? null, options.includeLedger === false, options.includeIndex === false);
      return orThrow(world.report, 'report');
    },
    readTaskChanges: async (taskId) => {
      note('changes', taskId);
      return orThrow(world.taskChanges, 'changes');
    },
  } satisfies Partial<CommandContext>;
}

/** The answer of the host's shell to the script that reads a file. */
function hostRead(files: Record<string, HostFile>, [, , , path, offset, , most]: string[]) {
  const file = files[path] ?? { lines: ['missing'] };
  if (typeof file !== 'string' && 'error' in file) throw new Error(file.error);
  const bytes = typeof file === 'string' ? Buffer.from(file) : null;
  const lines = typeof file !== 'string' ? file.lines
    : [`size:${bytes?.length}`, (bytes?.length ?? 0) > Number(most) ? 'toobig' : `out:${bytes?.subarray(Number(offset)).toString('base64')}`];
  return { code: 0, stdout: lines.map((line) => `KG:${line}\n`).join(''), stderr: '', timedOut: false, error: null };
}

/** What the caller's browser and the design guide give a command. */
function answerForArtifacts(world: World, note: (...entry: unknown[]) => void) {
  const { original, kit, captures } = world;
  let saved = 0;
  return {
    capturedOriginal: original && { ...original, files: original.files.map(({ path, text }) => ({ path, bytes: Buffer.from(text) })) } as unknown as CommandContext['capturedOriginal'],
    capturedKit: kit && ('detail' in kit ? { ok: false, detail: kit.detail } : { ok: true, url: kit.url, kit: { ...kit, assets: new Map(Object.entries(kit.assets).map(([name, text]) => [name, Buffer.from(text)])) } }),
    savePicture: captures && (async (png) => {
      note('save-picture', png.toString());
      if (captures.fails) throw new Error(captures.fails);
      saved += 1;
      return { filePath: `/captures/${saved}.png`, fileUri: '', bytes: png.length, location: captures.location, ...(captures.local ? { localFilePath: captures.local } : {}) };
    }),
    relayArtifactNotes: async (of, relay) => {
      note('relay', of.id, relay);
      const answer = world.relay ?? 'sent';
      if (typeof answer === 'string') return answer;
      throw 'refused' in answer ? new RefusalError(answer.refused) : new Error(answer.failed);
    },
    designGuide: {
      changes: () => structuredClone(world.guide?.changes ?? []),
      save: (summary, change, taskId) => {
        const changes = change(structuredClone(world.guide?.changes ?? []));
        note('guide', summary, changes, taskId ?? null);
        world.guide = { ...world.guide, source: world.guide?.source ?? 'not_terminal', changes };
        return !world.guide.lost;
      },
      sourceOf: async (sessionId) => {
        note('guide-source', sessionId);
        return world.guide?.source ?? 'not_terminal';
      },
    },
  } satisfies Partial<CommandContext>;
}

/** Connects what the modules around artifacts hold for the whole app to this world. */
function connectArtifacts(world: World, note: (...entry: unknown[]) => void) {
  artifactToolsReporter.report = (error: Error, { tags, level }: { tags: { stage: string; capture_cause?: string }; level?: string }) => { note('reported-artifacts', error.message, tags.stage, level === 'warning', ...(tags.capture_cause ? [tags.capture_cause] : [])); };
  localArtifactEvents.removeAllListeners();
  localArtifactEvents.on('changed', (event) => note('artifacts-changed', event));
  LocalArtifactStore.prototype.deleteTask = async function (this: { fileSystem: { root: string } }, taskId: string) {
    note('remove-artifacts', this.fileSystem.root.replaceAll('\\', '/').replace('/.kangentic/artifacts', ''), taskId);
  } as unknown as typeof LocalArtifactStore.prototype.deleteTask;
  setRemoteGitResolver((checkout) => ({ run: async ([, commit]: string[]) => {
    note('ancestor', checkout, commit);
    return { code: 0, stdout: Buffer.from((world.ancestors ?? []).includes(commit) ? commit : 'other'), stderr: '' };
  } }) as unknown as ReturnType<Parameters<typeof setRemoteGitResolver>[0] & object>);
  resetArtifactBuilds();
}

/** The builds are the ones of the step. */
function serveBuilds(world: World) {
  setDesignServeDeps({ serveFor: () => (world.serves ? {} : null) } as unknown as Parameters<typeof setDesignServeDeps>[0]);
  servedRecords.clear();
  for (const [taskId, build] of Object.entries(world.served ?? {})) servedRecords.set(taskId, { build: { taskId, ...build } });
}

/** What a group of commands adds to the context. */
export type Extend = (world: World, log: (...entry: unknown[]) => void) => Partial<CommandContext>;

const promptFiles = (world: World): BoardPromptFiles => ({ team: normalizeBoardPromptEntries(world.prompts?.team), local: normalizeBoardPromptEntries(world.prompts?.local) });

export function contextOf(world: World, note: (...entry: unknown[]) => void, extend: Extend[], projectId: 'a' | 'b'): CommandContext {
  const failsWithout = <Value>(value: Value | undefined, what: string): Value => {
    if (value === undefined) throw new Error(`No ${what}.`);
    return value;
  };
  return {
    projectId,
    getProjectDb: () => failsWithout(projectDbs.get(projectId), 'database'),
    getProjectPath: () => (projectId === 'a' ? world.path : undefined) ?? `/${projectId}`,
    agentPaths: () => agentPathsForProject({ path: world.path ?? '/a', remote: world.remote }),
    hostAccess: () => {
      const { host } = world;
      if (!host) return null;
      return { listeningPorts: async () => {
        note('listening-ports');
        if (typeof host.listening === 'string') throw new Error(host.listening);
        return host.listening;
      }, runCommand: async ({ args }: { args: string[] }) => {
        if (args[2] !== 'kangentic-transfer') {
          note('host-run', ...args.slice(2));
          return { code: 0, stdout: (host.answers?.shift() ?? ['missing', 'ok']).map((line) => `KG:${line}\n`).join(''), stderr: '', timedOut: false, error: null };
        }
        note('host-read', ...args.slice(3));
        return hostRead(host.files ?? {}, args);
      }, pathPresence: async (paths: string[]) => {
        note('path-presence', paths);
        return typeof host.presence === 'string' ? orThrow(host.presence, '') : host.presence ?? paths.map(() => 'absent');
      } } as unknown as ReturnType<NonNullable<CommandContext['hostAccess']>>;
    },
    getDevServerPortRange: () => world.ports?.range ?? {},
    getBoardProfiles: () => structuredClone(world.profiles ?? []),
    setBoardProfiles: (profiles) => {
      if (world.fileRefusal) throw new RefusalError(world.fileRefusal);
      note('profiles', profiles);
      world.profiles = structuredClone(profiles).map((profile) => ({ ...profile, id: profile.id || crypto.randomUUID() }));
    },
    getBoardPromptFiles: () => promptFiles(world),
    applyBoardPromptChange: (change) => {
      note('prompt', change);
      const result = applyBoardPromptChange(promptFiles(world), change, englishText);
      if (result.ok && world.fileRefusal) throw new RefusalError(world.fileRefusal);
      if (result.ok) world.prompts = structuredClone(result.files);
      return result;
    },
    getBacklogDisplayConfig: () => ({ priorities: world.priorities ?? [], labelColors: world.labelColors ?? {} }),
    getDefaultBaseBranch: () => world.baseBranch,
    onTaskCreated: (task, columnName, columnId) => note('task-created', projectId, seenTask(task), columnName, columnId),
    onTaskUpdated: (task) => note('task-updated', projectId, seenTask(task)),
    onTaskPrLinkChanged: (task) => note('pr-link-changed', projectId, seenTask(task)),
    onTaskSettingsChanged: (task, moved) => note('settings-changed', projectId, task.id, moved),
    onTaskDeleted: (task, sessionIds) => note('task-deleted', projectId, seenTask(task), sessionIds),
    onTasksReordered: (column, taskIds) => note('tasks-reordered', seenColumn(column), taskIds),
    onTaskMove: async (input: TaskMoveInput, options = {}) => {
      note('move-task', input, options.message ?? null, options.moverIsTaskAgent ?? false, options.moverSessionId ?? null, options.callerSessionId ?? null);
      if (world.moveError) throw new Error(world.moveError);
    },
    onBacklogChanged: () => note('backlog-changed'),
    onLabelColorsChanged: (colors) => note('label-colors', colors),
    notifyTaskAgentOfEdit: (of, words) => {
      note('edit-note', of.id, words);
      if (world.noteError) throw new Error(world.noteError);
      const state = world.states?.[of.id] ?? 'none';
      if (state === 'unreadable') throw new Error('The session cannot be read');
      return state;
    },
    getSessionTurnStartedAt: (sessionId) => world.turns?.[sessionId] ?? null,
    stagedAttachments: world.staged?.map(({ path, name, text }) => ({ filePath: path, read: () => attachmentFromBytes(Buffer.from(text), path, name) })),
    onSwimlaneUpdated: (column, previous) => {
      note('column-updated', column, previous ? seenColumn(previous) : null);
      return world.notSaved ?? null;
    },
    onSwimlaneDeleted: (column) => {
      note('column-deleted', seenColumn(column));
      return world.notSaved ?? null;
    },
    onRunAutomation: async (automationId, taskId) => {
      note('run-automation', automationId, taskId);
      return failsWithout(world.run, 'run');
    },
    readTaskAgentState: (of) => {
      const state = world.states?.[of.id] ?? 'none';
      if (state === 'unreadable') throw new Error('The session cannot be read');
      return state;
    },
    readRunGroups: () => (taskId: string) => world.groups?.[taskId] ?? 'parked',
    readTaskRunningWork: async (of, owner) => {
      note('running-work', of.id, owner);
      globalThis.recordedCalls.during();
      return failsWithout(world.work?.[of.id], 'running work');
    },
    resolveOwnerApproval: async (sessionId, tasks) => {
      note('approval', sessionId, tasks);
      return failsWithout(world.approval, 'approval');
    },
    readTaskKnowledge: async (taskIds) => {
      note('knowledge', taskIds);
      const known = world.knowledge ?? { indexOn: true, summariesOn: true, byTask: {} };
      return (known.indexOn ? { ...known, byTask: new Map(Object.entries(known.byTask)) } : known) as TaskKnowledgeRead;
    },
    ...world.caller,
    ...answerForAgents(world, note),
    ...answerForArtifacts(world, note),
    ...Object.assign({}, ...extend.map((more) => more(world, note))),
  } as CommandContext;
}

/** Each command writes the members of its answer in an order of its own. Nothing shows it: every caller reads them by name. */
const inOrder = ({ success, data, error, message, ...rest }: CommandResponse) => ({ success, data: withArtifactsInOrder(data), error, message, ...rest });
const withArtifactsInOrder = (data: unknown) => {
  const artifacts = (data as { artifacts?: object[] } | undefined)?.artifacts;
  return Array.isArray(artifacts) ? { ...(data as Values), artifacts: artifacts.map(inNameOrder) } : data;
};

const isOurs = (error: unknown) => !(error instanceof Error) || error instanceof TypeError || error instanceof ReferenceError;

/** A longer file is told by its size. */
const MAX_SHOWN_BYTES = 6000;
/** A file as a recording shows it. The record of an artifact goes by name: the original adds a member at the end, and moves it when it next reads the file. */
function shownFile(path: string, bytes: Buffer): unknown {
  if (bytes.length > MAX_SHOWN_BYTES) return bytes.length;
  if (path.endsWith('/artifact.json') && bytes.toString().startsWith('{')) return allInNameOrder(JSON.parse(bytes.toString()));
  return bytes.toString('base64');
}
const allInNameOrder = (value: unknown): unknown => (Array.isArray(value) ? value.map(allInNameOrder) : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([name, member]) => [name, allInNameOrder(member)])) : value);

function runner(extend: Extend[]) {
  return async (asked: World, steps: Step[]) => {
    // A world changes as it goes, and its input is what the recording keeps.
    const world = structuredClone(asked);
    globalThis.recordedWorld = world;
    let log: unknown[] = [];
    const note = (...entry: unknown[]) => { log.push(structuredClone(entry)); };
    globalThis.recordedCalls = callsOf(world, note);
    resetGlobalDb();
    const disk = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer>; folders: Set<string> } }).portRecordFiles;
    for (const [path, content] of Object.entries(world.disk ?? {})) disk.files.set(path, Buffer.from(typeof content === 'string' ? content : content.text.repeat(content.times) + content.end));
    // The recorder's disk opens no files, and the original reads the end of a long one from an open file.
    Object.assign(promises, { open: async (path: string) => ({
      read: async (into: Buffer, offset: number, length: number, position: number) => disk.files.get(path.replaceAll('\\', '/'))?.copy(into, offset, position, position + length),
      close: async () => {},
    }) });
    // The global database makes the app's own folders as it opens.
    const onDisk = () => JSON.stringify([[...disk.files].map(([path, bytes]) => [path, shownFile(path, bytes)]).sort(([left], [right]) => (left < right ? -1 : 1)), [...disk.folders].filter((folder) => folder.startsWith('/')).sort()]);
    setTaskAccountSwitcher(async (taskId, account) => {
      note('switch-account', taskId, account);
      return world.account ?? { ok: false, reason: 'unavailable', runnable: [], current: null };
    });
    setBoardPriorityLevelLookup(() => world.priorities);
    setPortForwardPlan(new PortForwardPlan({
      leases: () => world.ports?.leases ?? [],
      projects: () => [{ id: 'a', remote: world.remote }, { id: 'b' }],
      send: async (request) => {
        note('link', request);
        if (request.op !== 'listForwards') return undefined;
        if (typeof world.host?.forwards === 'string') throw new Error(world.host.forwards);
        return world.host?.forwards ?? [];
      },
      log: (line) => { note('log', line); },
    }));
    connectArtifacts(world, note);
    projectDbs.clear();
    for (const projectId of ['a', 'b'] as const) {
      const db = new Database(':memory:');
      runProjectMigrations(db);
      for (const statement of world.rows?.[projectId] ?? []) db.exec(statement);
      projectDbs.set(projectId, db);
    }
    const look = () => new Map([...projectDbs].map(([projectId, db]) => [projectId, tables(db)]));
    let before = look();
    let filesBefore = onDisk();
    const recorded: unknown[] = [];
    for (const step of steps) {
      if (step[0] === 'sql') {
        for (const statement of step.slice(1)) projectDbs.get('a')?.exec(String(statement));
        before = look();
        continue;
      }
      if (step[0] === 'files') {
        for (const [path, content] of Object.entries(step[1] as Record<string, string | null>)) {
          if (content !== null) disk.files.set(path, Buffer.from(content));
          else for (const held of [disk.files, disk.folders]) for (const entry of [...held.keys()]) if (entry === path || entry.startsWith(`${path}/`)) held.delete(entry);
        }
        filesBefore = onDisk();
        continue;
      }
      const [command, given = {}, changed = {}] = step as [string, Values?, World?];
      Object.assign(world, structuredClone(changed));
      // The version that is in effect then, which the steps cannot write down ahead.
      const params = given.guideVersion === 'now' ? { ...given, guideVersion: createHash('sha256').update(applyGuideChanges(DEFAULT_DESIGN_GUIDE_RULES, world.guide?.changes ?? []).trim()).digest('hex').slice(0, 8) } : given;
      log = [];
      const entry: Values = {};
      globalThis.recordedCommand = command;
      serveBuilds(world);
      try {
        const context = contextOf(world, note, extend, 'a');
        const answer = command === 'move_task_to_project'
          ? handleMoveTaskToProject(structuredClone(params) as Parameters<typeof handleMoveTaskToProject>[0], context, contextOf(world, note, extend, 'b'))
          : command === 'local_artifacts_move_refusal' ? await localArtifactsMoveRefusal(String(params.taskId), context)
          : await commandHandlers[command](structuredClone(params), context);
        entry.answer = typeof answer === 'object' && answer ? inOrder(answer) : answer;
      } catch (error) {
        if (isOurs(error)) throw error;
        entry.threw = (error as Error).message;
      }
      // What a command starts and does not wait for.
      for (let turn = 0; turn < 12; turn += 1) await new Promise((resolve) => { setImmediate(resolve); });
      if (log.length > 0) entry.asked = log;
      const after = look();
      for (const [projectId, was] of after) {
        const rows = changes(before.get(projectId) ?? new Map(), was);
        if (Object.keys(rows).length > 0) entry.changed = { ...(entry.changed as Values), [projectId]: rows };
      }
      before = after;
      const filesNow = onDisk();
      if (filesNow !== filesBefore) entry.disk = JSON.parse(filesNow);
      filesBefore = filesNow;
      recorded.push(JSON.parse(JSON.stringify(entry)));
    }
    projectDbs.clear();
    for (const [path, content] of Object.entries(world.disk ?? {})) if (typeof content !== 'string') disk.files.delete(path);
    return recorded;
  };
}

/** A recording of lists of commands, each in a world of its own. */
export const scenarios = (inputs: Array<[World, Step[]]>, ...extend: Extend[]) => ({ call: runner(extend), inputs, now: NOW, files: {}, platform: 'win32' });

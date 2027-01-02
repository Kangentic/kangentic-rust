// A made-up app for the tools to run in. `tests/recordings/world.rs` builds the same one from the same data.
import Database from 'better-sqlite3';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { WebStandardStreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js';
import type { IpcContext } from '../../../../../../src/main/ipc/ipc-context';
import type { AgentCapabilities, Project, ProjectGroup } from '../../../../../../src/shared/types';
import { invalidateAgentListCache } from '../../../../../../src/main/agent/agent-list';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { LocalArtifactRefusal, LocalArtifactStore } from '../../../../../../src/main/artifacts/local/local-artifact-store';
import { DevPortRepository } from '../../../../../../src/main/db/repositories/dev-port-repository';
import { projectDbs } from '../../../../../../src/main/db/database';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import { isExpectedFailure } from '../../../../../../src/main/analytics/handled-report';
import { commandHandlers, type CommandContext, type CommandResponse } from '../../../../../../src/main/agent/commands';
import { buildCommandContextForProject } from '../../../../../../src/main/agent/mcp-project-context';
import { RequestResolver } from '../../../../../../src/main/agent/mcp-http/project-resolver';
import { mcpCommandReporter, mcpToolReporter, runReportedTool } from '../../../../../../src/main/agent/mcp-http/tool-reporting';

export type Answer = Partial<CommandResponse> | { throws: string };

/** An agent the app knows, and what its installed CLI can do. */
export interface AgentFacts { name: string; capabilities?: AgentCapabilities }

export interface World {
  /** Without it: the caller's own project and one other. */
  projects?: Partial<Project>[];
  projectsFail?: string;
  /** The groups of the left panel. */
  groups?: ProjectGroup[];
  /** Projects that are listed, and gone when their context is built. */
  gone?: string[];
  /** `null` when the settings cannot be read. */
  config?: Record<string, unknown> | null;
  baseBranch?: string | null;
  /** What each command answers. A command that is not named answers `<name> done`. */
  answers?: Record<string, Answer>;
  /** Rows of a project's database, as SQL. */
  sql?: Record<string, string[]>;
  /** Without it: `claude` and `codex`. */
  agents?: AgentFacts[];
  listing?: 'answers' | 'fails' | 'hangs';
  /** How many artifacts every task has, or why nobody can say. */
  artifacts?: number | { refused: string } | { throws: string };
  /** What is found before a task goes to another project, one answer for each look, and what the move answers. Only the port's app reads these, because the original's own code runs here. */
  described?: ({ error: string } | { throws: string } | { deed: string } | null)[];
  moved?: Partial<CommandResponse>;
  /** Why no board is found. Only the port's app reads it, as above. */
  boardRefusal?: string;
  /** `artifact_picture` saves a picture of these bytes. */
  savesPicture?: string;
}

export const OWN = 'aaaaaaaa-0000-4000-8000-000000000001';
export const OTHER = 'bbbbbbbb-0000-4000-8000-000000000002';
const PROJECTS: Partial<Project>[] = [
  { id: OWN, name: 'Kangentic', path: '/repos/kangentic' },
  { id: OTHER, name: 'Website', path: '/repos/website', default_agent: 'codex' },
];
const AGENTS: AgentFacts[] = [
  { name: 'claude', capabilities: { models: ['claude-opus-4-8'], effortLevels: ['low', 'high', 'max'] } },
  { name: 'codex', capabilities: { models: ['gpt-5.2'], effortLevels: ['low', 'high', 'xhigh'] } },
];

function useAgents({ agents = AGENTS, listing }: World, log: Log): void {
  const adapterOf = ({ name, capabilities }: AgentFacts): unknown => ({
    name, displayName: name, permissions: [], defaultPermission: 'default', runtime: {},
    detect: (overridePath: string | null) => {
      if (overridePath) log.push({ detect: name, path: overridePath });
      if (listing === 'hangs') return new Promise(() => undefined);
      return listing === 'fails' ? Promise.reject(new Error('no such CLI')) : Promise.resolve({ found: true, path: `/bin/${name}`, version: '1' });
    },
    discoverCapabilities: async () => capabilities,
  });
  Object.assign(agentRegistry, {
    list: () => agents.map(({ name }) => name),
    has: (name: string) => agents.some((agent) => agent.name === name),
    getOrThrow: (name: string) => adapterOf(agents.find((agent) => agent.name === name)!),
  });
  invalidateAgentListCache();
}

function useArtifacts({ artifacts = 0 }: World): void {
  Object.assign(LocalArtifactStore.prototype, {
    list: async () => {
      if (typeof artifacts === 'number') return Array.from({ length: artifacts }, () => ({}));
      throw 'refused' in artifacts ? new LocalArtifactRefusal(artifacts.refused) : new Error(artifacts.throws);
    },
  });
}

export type Log = Record<string, unknown>[];
/** JSON, so `undefined` is a missing key. */
export const plain = <Value>(value: Value): Value => (value === undefined ? value : JSON.parse(JSON.stringify(value)));

export function projectRow(project: Partial<Project>): Project {
  return {
    id: 'p', name: 'P', path: '/repos/p', github_url: null, default_agent: 'claude', default_model: null, default_effort: null,
    group_id: null, position: 0, last_opened: '2026-01-01T00:00:00.000Z', created_at: '2026-01-01T00:00:00.000Z', ...project,
  } as Project;
}

/** The parts a tool adds to a context for one call. */
/** The server tells the resolver whose agent calls. 0.74.0 does not. */
export function knowCaller(resolver: unknown, taskId: string | null | undefined): void {
  (resolver as { setCallerTask?(taskId: string | null): void }).setCallerTask?.(taskId ?? null);
}

function factsOf(context: CommandContext): Record<string, unknown> {
  const { callerKind, callerTaskId, callerSessionId, designRole, capturedOriginal, capturedKit, savePicture } = context;
  const { ownBoardTaskId } = context as { ownBoardTaskId?: string | null };
  return {
    callerKind: callerKind ?? null, callerTaskId: callerTaskId ?? null, callerSessionId: callerSessionId ?? null, designRole: designRole ?? null,
    ...(ownBoardTaskId ? { ownBoardTaskId } : {}),
    ...(capturedOriginal ? { original: [capturedOriginal.name, capturedOriginal.kind, capturedOriginal.url] } : {}),
    ...(capturedKit ? { kit: capturedKit.ok ? { url: capturedKit.url } : { detail: capturedKit.detail } } : {}),
    ...(savePicture ? { savesPictures: true } : {}),
  };
}

/** Setting one up is slow, and nothing here writes to a project that has no rows of its own. */
let untouched: Database.Database | undefined;
function newDatabase(): Database.Database {
  const database = new Database(':memory:');
  runProjectMigrations(database);
  return database;
}

/** A new project's database, with the rows the world has for it. */
export function openDatabase(world: World, projectId: string): void {
  const statements = world.sql?.[projectId];
  const database = statements ? newDatabase() : (untouched ??= newDatabase());
  for (const statement of statements ?? []) database.exec(statement);
  projectDbs.set(projectId, database);
}

/** What the app does for a new or deleted task, in its windows and to its sessions, is not a tool's work. */
const withoutWindows = (context: CommandContext): CommandContext => Object.assign(context, {
  onTaskCreated: () => undefined, onTaskDeleted: () => undefined, hasLiveOrStartingSession: () => false, readTaskRunningWork: async () => ({ liveAgent: false, worktree: null }),
});

export function open(world: World): { resolver: RequestResolver; ipcContext: IpcContext; projects: Project[]; log: Log } {
  const log: Log = [];
  const projects = (world.projects ?? PROJECTS).map(projectRow);
  const failing = <Value>(read: () => Value): (() => Value) => () => {
    if (world.projectsFail) throw new Error(world.projectsFail);
    return read();
  };
  const readConfig = (): Record<string, unknown> => {
    if (world.config === null) throw new Error('settings are broken');
    return world.config ?? {};
  };
  const ipcContext = {
    projectRepo: {
      list: () => { log.push({ read: 'projects' }); return failing(() => projects)(); },
      getById: (id: string) => (world.gone?.includes(id) ? undefined : projects.find((project) => project.id === id)),
    },
    projectGroupRepo: { list: () => world.groups ?? [] },
    configManager: { load: readConfig, getEffectiveConfig: () => ({ git: {}, ...readConfig() }) },
    boardConfigManager: { getDefaultBaseBranchForPath: () => world.baseBranch ?? null },
  } as unknown as IpcContext;
  projectDbs.clear();
  Object.assign(DevPortRepository.prototype, { releaseByTaskId: () => 0 });
  useAgents(world, log);
  useArtifacts(world);
  for (const project of projects) openDatabase(world, project.id);
  for (const command of Object.keys(commandHandlers)) {
    commandHandlers[command] = async (params, context) => {
      log.push({ command, project: context.projectId, params: plain(params), facts: factsOf(context) });
      if (world.savesPicture && context.savePicture) {
        const saved = await context.savePicture(Buffer.from(world.savesPicture));
        // Without the drive of the computer that records.
        log.push({ saved: { ...saved, fileUri: saved.fileUri.replace(/^file:\/\/\/[A-Z]:/, 'file://') } });
      }
      const answer = world.answers?.[command] ?? { success: true, message: `${command} done` };
      if ('throws' in answer) throw new Error(answer.throws);
      return { success: true, ...answer } as CommandResponse;
    };
  }
  const reported = (reporter: string) => (error: unknown, details?: { tags?: unknown; detailTags?: unknown }): void => {
    if (isExpectedFailure(error)) return;
    log.push({ reporter, error: (error as Error).name, tags: plain(details?.tags ?? {}), detailTags: plain(details?.detailTags ?? {}) });
  };
  Object.assign(mcpCommandReporter, { report: reported('mcp_command') });
  Object.assign(mcpToolReporter, { report: reported('mcp_tool') });
  const own = projects.find((project) => project.id === OWN) ?? projects[0];
  const defaultProjectId = own?.id ?? OWN;
  const defaultContext = withoutWindows(buildCommandContextForProject(ipcContext, defaultProjectId) ?? ({ projectId: defaultProjectId } as CommandContext));
  const resolver = new RequestResolver({
    ipcContext,
    defaultContext,
    defaultProjectId,
    defaultProjectName: own?.name ?? 'Kangentic',
  });
  const resolveProject = resolver.resolveProject.bind(resolver);
  resolver.resolveProject = (selector) => {
    const resolved = resolveProject(selector);
    if ('context' in resolved) withoutWindows(resolved.context);
    return resolved;
  };
  return { resolver, ipcContext, projects, log };
}

type Callback = (args: Record<string, unknown>, extra?: unknown) => Promise<unknown>;
interface Registered { config: { inputSchema?: { parse(value: unknown): Record<string, unknown> } }; callback: Callback }

/** Registers tools on a server that keeps them. */
export function collect(register: (server: never) => void): Map<string, Registered> {
  const tools = new Map<string, Registered>();
  register({ registerTool: (name: string, config: Registered['config'], callback: Callback) => { tools.set(name, { config, callback }); } } as never);
  return tools;
}

/** Calls one tool the way the server does: the arguments are checked first, and a failure is reported. */
export async function callTool(tools: Map<string, Registered>, name: string, args: Record<string, unknown>): Promise<unknown> {
  const tool = tools.get(name);
  if (!tool) throw new Error(`no tool ${name}`);
  const parsed = tool.config.inputSchema ? tool.config.inputSchema.parse(args) : args;
  try {
    return plain(await runReportedTool(name, tool.callback as never, [parsed, {}]));
  } catch (error) {
    return { content: [{ type: 'text', text: error instanceof Error ? error.message : String(error) }], isError: true };
  }
}

/** The tools as an agent reads them. */
export async function listTools(register: (server: never) => void): Promise<unknown> {
  const server = new McpServer({ name: 'kangentic', version: '1' });
  register(server as never);
  const transport = new WebStandardStreamableHTTPServerTransport({ sessionIdGenerator: undefined, enableJsonResponse: true });
  await server.connect(transport);
  const headers = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };
  const parsedBody = { jsonrpc: '2.0', id: 1, method: 'tools/list' };
  const response = await transport.handleRequest(new Request('http://127.0.0.1:4000/mcp/project', { method: 'POST', headers }), { parsedBody });
  const { result } = await response.json() as { result: { tools: unknown } };
  await server.close();
  return result.tools;
}

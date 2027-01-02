/** What each caller of the app's own server gets. The app is the made-up one of `agent-mcp-http`. */
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { StreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/streamableHttp.js';
import { WebStandardStreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js';
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { startMcpHttpServer } from '../../../../../../src/main/agent/mcp-http-server';
import { mcpRequestReporter } from '../../../../../../src/main/agent/mcp-http/tool-reporting';
import { browserPaneRegistry, type BrowserPaneEntry, type BrowserPaneStatus } from '../../../../../../src/main/browser/browser-pane-registry';
import { browserOwnerKind, commandTerminalBrowserOwner, designAgentBrowserOwner, parseCommandTerminalBrowserOwner } from '../../../../../../src/shared/browser/browser-owner';
import { open, OWN, type World } from '../../../mcp-http/fixtures/record/world';
import { answer } from '../http-listener';

/** What the app knows of a running session. */
interface Session {
  task?: string; slot?: string; designs?: string; project?: string; state?: string;
  /** Whether its agent says which commands it runs in the background. */
  reports?: boolean;
}

export interface Scene {
  /** Missing while the app starts. */
  sessions?: Record<string, Session>;
  /** The project has a Design agent. */
  design?: boolean;
  /** Agents may not use the browser. */
  noBrowser?: boolean;
  /** The owner of each open pane, which is also in its address. */
  panes?: string[];
  world?: World;
  posts: Post[];
}
/** The end of the address, the message, and how often it is sent. */
type Post = [address: string, message: Message, times?: number];
type Message = { method: string; params?: unknown };

type Written = { status: number; body: string };
type Connect = (transport: unknown) => Promise<void>;
/** The time on the desk of `browser-sessions`. */
const OPENED = Date.parse('2026-01-01T00:00:00.000Z');
const TOOLS_OF_A_ROLE = ['kangentic_artifact_save', 'kangentic_send_session_message'];

/** The library writes to a real connection only. So its server answers over the transport for web servers. */
const connect = McpServer.prototype.connect as Connect;
let server: McpServer;
McpServer.prototype.connect = async function () { server = this; };
StreamableHTTPServerTransport.prototype.handleRequest = async (_request, response, parsedBody) => {
  const transport = new WebStandardStreamableHTTPServerTransport({ sessionIdGenerator: undefined, enableJsonResponse: true });
  await connect.call(server, transport);
  const headers = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };
  const given = await transport.handleRequest(new Request('http://127.0.0.1:4000/mcp', { method: 'POST', headers }), { parsedBody });
  response.statusCode = given.status;
  response.end(await given.text());
};

function ask(token: string, address: string, message: Message): Promise<Written> {
  return new Promise((resolve) => {
    const response = {
      headersSent: false, statusCode: 200, setHeader: () => undefined,
      end: (body = '') => { resolve({ status: response.statusCode, body }); },
    };
    const listeners: Record<string, (part?: Buffer) => void> = {};
    const request = {
      method: 'POST', url: `/mcp/${address}`, headers: { 'x-kangentic-token': token }, socket: { localPort: 4000 },
      on: (event: string, listener: (part?: Buffer) => void) => {
        listeners[event] = listener;
        if (event === 'end') queueMicrotask(() => { listeners.data(Buffer.from(JSON.stringify({ jsonrpc: '2.0', id: 1, ...message }))); listeners.end(); });
        return request;
      },
    };
    answer(request, response);
  });
}

/** Tools are compared by name, and in full where the caller changes their words. `agent-mcp-http` compares the rest. */
function short({ status, body }: Written, words: (instructions: string) => unknown): unknown {
  if (!body) return { status };
  const { result } = JSON.parse(body) as { result: { instructions?: string; tools?: { name: string }[] } };
  // fixtures/newer has the words, which are newer than 0.74.0.
  if (result.instructions !== undefined) return { status, instructions: words(result.instructions) };
  if (!result.tools) return { status, result };
  return { status, names: result.tools.map(({ name }) => name), tools: result.tools.filter(({ name }) => TOOLS_OF_A_ROLE.includes(name)) };
}

export async function served({ sessions, design, noBrowser, panes = [], world = {}, posts }: Scene, words: (instructions: string) => unknown): Promise<unknown> {
  const { resolver, log } = open(world);
  const refuse = async (): Promise<never> => { throw new Error('no case gets here'); };
  const sessionManager = Object.assign(new EventEmitter(), {
    isWritable: (id: string) => id in sessions!,
    getActivityCache: () => Object.fromEntries(Object.entries(sessions!).flatMap(([id, { state }]) => (state ? [[id, state]] : []))),
    getActivityStatsSnapshot: () => null,
    automatedKeysBlocker: () => null,
    findLiveSessionByTaskId: () => undefined,
    getSessionTaskId: (id: string) => sessions![id]?.task,
    getSessionProjectId: (id: string) => sessions![id]?.project,
    getCommandTerminalSlot: (id: string) => sessions![id]?.slot,
    getCommandTerminalName: () => undefined,
    getDesignAgentFor: (id: string) => sessions![id]?.designs,
    getSessionCommandCwd: () => undefined,
    reportsBackgroundCommands: (id: string) => sessions![id]?.reports ?? false,
    markBackgroundShellsAsServices: (id: string, shells: string[]) => { log.push({ session: id, shells }); return shells.map((shellId) => ({ shellId, outcome: 'marked' })); },
    findLiveShellPane: (project: string, owner: unknown) => { log.push({ find: project, owner }); return undefined; },
    getRawScrollback: refuse,
  });
  const app = sessions && {
    sessionManager,
    terminalSubmit: { submitContent: async (id: string, text: string, options?: { onEntered?: () => void }) => { log.push({ paste: id, text }); options?.onEntered?.(); } },
    holdTaskMessage: refuse, resumeTask: refuse,
    designAgent: { isSet: (project: string) => project === OWN && design === true },
  };
  const { panes: entries } = browserPaneRegistry as unknown as { panes: Map<string, BrowserPaneEntry> };
  for (const [index, owner] of panes.entries()) {
    browserPaneRegistry.register({ handle: `pane_${index}`, ownerSessionId: null, taskId: owner, projectId: OWN, webContentsId: index + 1, url: `http://localhost:3000/${owner}`, kind: 'pane', visibility: 'showing' });
  }
  mock.method(browserPaneRegistry, 'list', (): BrowserPaneStatus[] => [...entries.values()].map((entry) => ({
    ...entry, registeredAt: OPENED, lastUsedAt: OPENED, alive: true, debuggerAttached: false,
    owner: browserOwnerKind(entry.taskId), commandTerminalSlot: parseCommandTerminalBrowserOwner(entry.taskId)?.slot ?? null,
  })));
  Object.assign(mcpRequestReporter, { report: (error: Error, details: { tags: unknown }) => { log.push({ reporter: 'mcp_request', error: error.name, tags: details.tags, detailTags: {} }); } });
  const real = console.error;
  console.error = () => undefined;
  try {
    const allows = { allowInteraction: true, allowNavigation: true, allowEval: true, restrictNavigationToLocalhost: false };
    const handle = await startMcpHttpServer(
      (project) => (project === OWN ? resolver : null), () => ({ enabled: !noBrowser, ...allows }) as never,
      { bindAddress: '127.0.0.1' }, () => (app ?? null) as never,
    );
    const answers = [];
    for (const [address, message, times = 1] of posts) {
      let written: Written | undefined;
      for (let time = 0; time < times; time += 1) { log.length = 0; written = await ask(handle.token, address, message); }
      answers.push({ ...short(written!, words) as object, log: log.filter((entry) => !('read' in entry)) });
    }
    handle.close();
    return { answers, listeners: sessionManager.listenerCount('activity') };
  } finally {
    console.error = real;
    mock.restoreAll();
    for (const handle of [...entries.keys()]) browserPaneRegistry.unregister(handle);
  }
}

const TASK = '11111111-0000-4000-8000-000000000001';
export const HELLO: Message = { method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'trial', version: '1' } } };
export const LIST: Message = { method: 'tools/list' };
const tool = (name: string, args: object = {}): Message => ({ method: 'tools/call', params: { name: `kangentic_${name}`, arguments: args } });
const at = (session?: string): string => (session ? `${OWN}/${session}` : OWN);

const SESSIONS: Record<string, Session> = {
  own: { task: TASK, project: OWN, reports: true },
  quiet: { task: TASK, project: OWN },
  mate: { project: OWN, state: 'idle' },
  terminal: { task: 'made-up', slot: 'slot-2', project: OWN, reports: true },
  designer: { task: 'made-up', designs: TASK, project: OWN },
};
const CALLERS = [undefined, 'own', 'quiet', 'terminal', 'designer', 'gone', 'answer-1', 'answer-', 'workflow-w-1', 'workflow-'].map(at);
const both = (addresses: string[]): Post[] => addresses.flatMap((address): Post[] => [[address, HELLO], [address, LIST]]);
const PANES = [TASK, designAgentBrowserOwner(TASK), commandTerminalBrowserOwner(OWN, 'slot-2'), 'other-task'];

export const SCENES: Scene[] = [
  { sessions: SESSIONS, posts: both(CALLERS) },
  { sessions: SESSIONS, design: true, posts: both(CALLERS) },
  { sessions: SESSIONS, noBrowser: true, panes: PANES, posts: both([at('own')]) },
  { posts: both([at(), at('own'), at('answer-1'), at('workflow-w-1')]) },
  { sessions: SESSIONS, panes: PANES, posts: [undefined, 'own', 'terminal', 'designer'].flatMap((session): Post[] => [[at(session), HELLO], [at(session), tool('browser_list_panes')]]) },
  {
    sessions: SESSIONS, posts: ['own', 'terminal', 'designer', undefined, 'workflow-w-1'].flatMap((session): Post[] => [
      [at(session), tool('move_task', { taskId: '7', column: 'Done' })],
      [at(session), tool('get_current_task')],
      [at(session), tool('get_workflow')],
      [at(session), tool('get_shell_output')],
      [at(session), tool('mark_background_service', { shellIds: ['shell-1'] })],
      // One tool of each family that tells its command who calls.
      [at(session), tool('run_automation', { column: 'Done', automation: 'Tell', task: '7' })],
      [at(session), tool('start_workflow', { workflow: 'Release' })],
      [at(session), tool('check_dev_ports')],
      [at(session), tool('artifact_save', { path: '/tmp/page.html', name: 'Page' })],
    ]),
  },
  { sessions: SESSIONS, posts: [[at('own'), tool('create_task', { title: 'A task', description: 'word '.repeat(400) })], [at('own'), tool('create_task', { title: 'A task', labels: [], description: 'word '.repeat(400) })]] },
  // Each request has tools of its own, and all of them count together.
  { sessions: SESSIONS, posts: [[at('own'), tool('send_session_message', { sessionId: 'mate', message: 'Go.' })], [at('own'), tool('send_session_message', { sessionId: 'mate', message: 'Go.' }), 30]] },
  { sessions: SESSIONS, posts: [['bbbbbbbb-0000-4000-8000-000000000002/own', LIST], ['nobody', LIST]] },
  // One each, because the app's reporter sends the same failure once.
  ...['own', 'answer-1', 'workflow-w-1'].map((session): Scene => ({ sessions: SESSIONS, world: { projectsFail: 'the disk is gone' }, posts: [[at(session), LIST]] })),
];

export const recordings = {
  'server-callers': { call: (scene: Scene) => served(scene, () => 'told'), now: '2026-08-04T12:00:00.000Z', inputs: SCENES.map((scene): [Scene] => [scene]) },
  'command-names': { call: () => Object.keys(commandHandlers), inputs: [[]] },
};

// Every tool: how it is listed, and what it hands to its command and back.
import { z } from 'zod/v4';
import { makeTaskCounter } from '../../../../../../src/main/agent/mcp-http/handler-helpers';
import { registerAutomationTools } from '../../../../../../src/main/agent/mcp-http/automation-tools';
import { registerBackgroundShellTools } from '../../../../../../src/main/agent/mcp-http/background-shell-tools';
import type { McpCaller } from '../../../../../../src/main/agent/mcp-http/caller-task';
import { registerDiagnosticsTools } from '../../../../../../src/main/agent/mcp-http/diagnostics-tools';
import { registerProfileTools } from '../../../../../../src/main/agent/mcp-http/profile-tools';
import type { RequestResolver } from '../../../../../../src/main/agent/mcp-http/project-resolver';
import { registerProjectTools } from '../../../../../../src/main/agent/mcp-http/project-tools';
import { registerPromptTools } from '../../../../../../src/main/agent/mcp-http/prompt-tools';
import { registerSearchTools } from '../../../../../../src/main/agent/mcp-http/search-tools';
import { registerSessionTools } from '../../../../../../src/main/agent/mcp-http/session-tools';
import { registerShellPaneTools, shellOwnerOfCaller, tailShellOutput } from '../../../../../../src/main/agent/mcp-http/shell-pane-tools';
import { registerTaskTools } from '../../../../../../src/main/agent/mcp-http/task-tools';
import { registerUsageTools } from '../../../../../../src/main/agent/mcp-http/usage-tools';
import { registerWorkflowTools } from '../../../../../../src/main/agent/mcp-http/workflow-tools';
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { callTool, collect, knowCaller, listTools, open, OWN, type Answer, type World } from './world';
import { isNewer, PLANNING_TOOLS } from './newer-tools';

interface Caller { taskId: string | null; sessionId: string | null }
type Register = (server: never, resolver: RequestResolver, caller: Caller) => void;

const SETS: Record<string, Register> = {
  automation: (server, resolver, { taskId }) => registerAutomationTools(server, resolver, taskId),
  profile: (server, resolver) => registerProfileTools(server, resolver),
  prompt: (server, resolver) => registerPromptTools(server, resolver),
  session: (server, resolver, { taskId }) => registerSessionTools(server, resolver, taskId),
  task: (server, resolver, { taskId, sessionId }) => registerTaskTools(server, resolver, makeTaskCounter(), undefined, taskId, sessionId),
  usage: (server, resolver) => registerUsageTools(server, resolver),
  workflow: (server, resolver, caller) => registerWorkflowTools(server, resolver, caller),
};
export const NOBODY: Caller = { taskId: null, sessionId: null };
const TASK: Caller = { taskId: 'task-1', sessionId: 'session-1' };
export const nothing = <Value>(): Value => ({}) as Value;

/** What these print depends on what the command found. `tasks.ts` records them. */
const READERS = ['kangentic_list_columns', 'kangentic_list_tasks', 'kangentic_search_tasks', 'kangentic_move_task_to_project'];

/** The sets whose calls are recorded elsewhere. */
export const LISTED: Record<string, Register> = {
  ...SETS,
  background: (server) => registerBackgroundShellTools(server, nothing()),
  diagnostics: (server, resolver) => registerDiagnosticsTools(server, resolver),
  project: (server, resolver) => registerProjectTools(server, resolver),
  search: (server, resolver) => registerSearchTools(server, resolver),
  shell: (server) => registerShellPaneTools(server, nothing(), nothing()),
};

interface Shape {
  type?: string | string[]; enum?: unknown[]; const?: unknown; anyOf?: Shape[]; items?: Shape; minItems?: number; properties?: Record<string, Shape>; required?: string[];
  additionalProperties?: Shape | boolean; minimum?: number; exclusiveMinimum?: number; minLength?: number; pattern?: string; format?: string;
}
type Want = 'least' | 'all' | 'empty';

/** A value the schema takes: only what it asks for, everything it knows, or everything as empty as it may be. */
function sample(shape: Shape, want: Want, name = ''): unknown {
  if (shape.const !== undefined) return shape.const;
  if (shape.enum) return shape.enum[want === 'all' ? shape.enum.length - 1 : 0];
  if (shape.anyOf) {
    const isNull = (option: Shape): boolean => option.type === 'null';
    if (want === 'empty' && shape.anyOf.some(isNull)) return null;
    return sample(shape.anyOf.filter((option) => !isNull(option))[0], want, name);
  }
  if (Array.isArray(shape.type)) {
    if (want === 'empty' && shape.type.includes('null')) return null;
    return sample({ ...shape, type: shape.type.find((type) => type !== 'null') }, want, name);
  }
  switch (shape.type) {
    case 'string':
      if (shape.pattern) return '#a1b2c3';
      if (shape.format === 'uri') return 'https://a.example/x';
      if (name === 'project') return want === 'all' ? 'Website' : '';
      return want === 'empty' && !shape.minLength ? '' : `the ${name}`.padEnd(shape.minLength ?? 0, 'x');
    case 'number': case 'integer': return Math.max(shape.minimum ?? 1, (shape.exclusiveMinimum ?? 0) + 1);
    case 'boolean': return want === 'all';
    case 'array': return want === 'empty' && !shape.minItems ? [] : Array.from({ length: Math.max(1, shape.minItems ?? 0) }, () => sample(shape.items ?? {}, want, name));
    case 'object': {
      const members = Object.entries(shape.properties ?? {}).filter(([key]) => want !== 'least' || shape.required?.includes(key));
      const extra = typeof shape.additionalProperties === 'object' && want !== 'empty' ? { key: sample(shape.additionalProperties, want, 'key') } : {};
      return { ...Object.fromEntries(members.map(([key, member]) => [key, sample(member, want, key)])), ...extra };
    }
    default: return want === 'all' ? { any: [1, 'x'] } : 'x';
  }
}

const toolsOf = (set: string): string[] => [...collect((server) => SETS[set](server, nothing(), NOBODY)).keys()];
export function argumentsOf(set: string, name: string, want: Want): Record<string, unknown> {
  const schema = collect((server) => SETS[set](server, nothing(), NOBODY)).get(name)?.config.inputSchema;
  return sample(z.toJSONSchema(schema as unknown as z.ZodType, { io: 'input', target: 'draft-7' }) as Shape, want) as Record<string, unknown>;
}

export async function called(set: string, name: string, args: Record<string, unknown>, world: World, caller: Caller): Promise<unknown> {
  const { resolver, log } = open(world);
  knowCaller(resolver, caller.taskId);
  const result = await callTool(collect((server) => SETS[set](server, resolver, caller)), name, args);
  return { result, log };
}

const every = (answer: Answer): World => ({ answers: Object.fromEntries(Object.keys(commandHandlers).map((command) => [command, answer])) });
/** These commands always answer with data. */
const USUAL: World = { answers: { list_board_profiles: { data: [{ name: 'Night', columns: {} }] }, get_session_files: { data: { 'events.jsonl': { path: '/e', exists: true } } }, get_session_events: { data: [] }, get_activity_intervals: { data: { intervals: [], total: 1.5 } } } };
const REMOTE: World = { projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: '/srv/r' } }] };
export type Input = [string, string, Record<string, unknown>, World, Caller];
const CALLS: Input[] = Object.keys(SETS).flatMap((set) => toolsOf(set).filter((name) => !READERS.includes(name)).flatMap((name): Input[] => {
  const least = argumentsOf(set, name, 'least');
  return [
    [set, name, least, USUAL, NOBODY], [set, name, argumentsOf(set, name, 'all'), USUAL, TASK], [set, name, argumentsOf(set, name, 'empty'), USUAL, NOBODY],
    [set, name, least, every({ success: false, error: 'It is not there.' }), TASK], [set, name, least, every({ success: false }), NOBODY],
    [set, name, least, every({ data: { b: 1, a: [null] }, message: '' }), NOBODY], [set, name, { ...least, project: 'nope' }, {}, NOBODY],
    [set, name, { ...least, project: 'website' }, every({ data: [], message: 'Done.' }), NOBODY],
  ];
}));
const MORE: Input[] = [
  ['profile', 'kangentic_list_board_profiles', {}, every({ data: [] }), NOBODY],
  ['profile', 'kangentic_list_board_profiles', {}, every({ throws: 'boom' }), NOBODY],
  ['profile', 'kangentic_update_board_profile', { profile: 'p' }, {}, NOBODY], ['profile', 'kangentic_update_board_profile', { profile: 'p', description: '' }, {}, NOBODY],
  ['usage', 'kangentic_get_usage_stats', { allProjects: true, project: 'nope' }, {}, NOBODY], ['usage', 'kangentic_get_usage_stats', { allProjects: false }, every({ data: null }), NOBODY],
  ['usage', 'kangentic_get_usage_stats', {}, every({ success: false, error: '' }), NOBODY], ['usage', 'kangentic_get_usage_stats', { allProjects: true }, every({ throws: 'boom' }), NOBODY],
  ['session', 'kangentic_query_db', { sql: 'SELECT 1' }, REMOTE, NOBODY], ['session', 'kangentic_query_db', { sql: 'SELECT 1' }, { ...REMOTE, ...every({ success: false, error: 'no such table: x' }) }, NOBODY],
  ['session', 'kangentic_get_session_events', { taskId: '1' }, every({ throws: 'boom' }), TASK], ['session', 'kangentic_get_session_history', { taskId: '1' }, every({ data: {} }), NOBODY],
  ['workflow', 'kangentic_add_workflow_task', { workflow: 'w', title: 't', waitsFor: [{ task: '2', project: 'Website', extra: 1 }] }, {}, NOBODY],
  ['profile', 'kangentic_update_board_profile', { profile: 'p', name: 'n' }, every({ success: false }), NOBODY], ['profile', 'kangentic_update_board_profile', { profile: 'p', columns: {} }, USUAL, NOBODY],
  ['profile', 'kangentic_update_board_profile', { profile: 'p', name: 'n', project: 'nope' }, {}, NOBODY],
];

/** The calls of the tools that plan, which hand over a board since 0.74.0. */
export const PLANNING_CALLS = [...CALLS, ...MORE].filter(([, name]) => PLANNING_TOOLS.includes(name));

interface Pane { found?: boolean; raw?: string; fails?: string }
async function shellOutput(caller: McpCaller, pane: Pane, args: Record<string, unknown>): Promise<unknown> {
  const log: unknown[] = [];
  open({});
  const sessions = {
    findLiveShellPane: (projectId: string, owner: unknown) => { log.push({ find: projectId, owner }); return pane.found === false ? undefined : { id: 'shell-1' }; },
    getRawScrollback: async (id: string, options?: { tailChars?: number }) => { log.push({ read: id, tail: options?.tailChars }); if (pane.fails) throw new Error(pane.fails); return pane.raw ?? ''; },
  };
  const tools = collect((server) => registerShellPaneTools(server, { projectId: OWN, sessions } as never, caller));
  return { result: await callTool(tools, 'kangentic_get_shell_output', args), log };
}

export type Marks = { shellId: string; outcome: string }[] | null;
export async function marked(sessionId: string | undefined, outcomes: Marks, shellIds: string[]): Promise<unknown> {
  const log: unknown[] = [];
  open({});
  const sessions = { markBackgroundShellsAsServices: (id: string, ids: string[]) => { log.push({ session: id, shells: ids }); return outcomes; } };
  const tools = collect((server) => registerBackgroundShellTools(server, { sessions, callerSessionId: sessionId } as never));
  return { result: await callTool(tools, 'kangentic_mark_background_service', { shellIds }), log };
}

const ESC = '\u001b';
export default {
  // Without the ones that changed since 0.74.0. `newer/record.ts` has them.
  'tool-lists': { call: async (set: string) => (await listTools((server) => LISTED[set](server, nothing(), NOBODY)) as { name: string }[]).filter(({ name }) => !isNewer(name)), inputs: Object.keys(LISTED).map((set) => [set]) },
  'tool-calls': { call: called, inputs: [...CALLS, ...MORE].filter(([, name]) => !PLANNING_TOOLS.includes(name)) },
  'shell-owners': {
    call: (caller: McpCaller) => shellOwnerOfCaller(caller),
    inputs: [[{}], [{ taskId: 't' }], [{ commandTerminalSlot: 's' }], [{ taskId: 't', commandTerminalSlot: 's' }], [{ designAgentFor: 't' }]],
  },
  'shell-tails': {
    call: (raw: string, lines: number, truncated: boolean) => tailShellOutput(raw, lines, { truncated }),
    inputs: [
      ['', 5, false], ['', 5, true], ['a\nb\nc', 2, false], ['a\nb\nc', 3, true], ['only', 3, true], ['a  \r\nb\t\r\n\r\n  \r\n', 9, false],
      ['10%\r100%\r\ndone', 9, false], ['longer line\rshort\n', 9, false], ['abc\r\rxy\r', 9, false], [`${ESC}[31mred${ESC}[0m ${ESC}]0;title\u0007x\n`, 9, false],
      ['\u{1F600}\u{1F600}\ra\n', 9, false], ['a\n\nb', 2, false], ['\u00a0x\u00a0\n', 9, false],
    ],
  },
  'shell-outputs': {
    call: shellOutput,
    inputs: [
      [{}, {}, {}], [{ taskId: 't' }, { found: false }, {}], [{ taskId: 't' }, {}, {}], [{ taskId: 't' }, { raw: 'a\nb\n' }, { lines: 1 }], [{ commandTerminalSlot: 's' }, { raw: `${'x\n'.repeat(200)}` }, { lines: 1 }],
      [{ taskId: 't' }, { raw: 'x\ny' }, {}], [{ taskId: 't' }, { fails: 'gone' }, {}], [{ taskId: 't' }, { raw: `cut\n${'y'.repeat(396)}` }, { lines: 1 }], [{ taskId: 't' }, { raw: `cut\n${'y'.repeat(395)}` }, { lines: 2 }],
      [{ taskId: 't' }, { raw: `cut\n${'y'.repeat(796)}` }, { lines: 2 }], [{ taskId: 't' }, { raw: `cut\n${'\u{1F600}'.repeat(398)}` }, { lines: 2 }],
    ],
  },
  'background-marks': {
    call: marked,
    inputs: [
      [undefined, null, ['a1']], ['', null, ['a1']], ['s', null, ['a1']], ['s', [], ['bad id', 'ok', 'x"y']],
      ['s', [{ shellId: 'a1', outcome: 'marked' }, { shellId: 'b2', outcome: 'already-marked' }], ['a1', 'b2', 'a1']],
    ],
  },
};

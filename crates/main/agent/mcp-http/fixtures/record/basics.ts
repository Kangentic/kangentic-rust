// The parts every tool shares: callers, projects, answers, instructions and reports.
import {
  answerSearchProjects, claimAnswerSearch, isAnswerSearchWatched, publishAnswerSearch, searchDocKeys, watchAnswerSearches,
  type AnswerSearchEvent,
} from '../../../../../../src/main/agent/mcp-http/answer-search-trace';
import { callerBrowserOwner, resolveCallerTaskId, resolveMcpCaller } from '../../../../../../src/main/agent/mcp-http/caller-task';
import {
  appendAnswerCaller, appendCallerSession, appendWorkflowAgentCaller, isAnswerCaller, urlNamesTaskSessionCaller, workflowIdOfCaller,
} from '../../../../../../src/main/agent/mcp-http/caller-url';
import {
  appendNoticeLine, callHandler, detectCrossProjectMention, makeTaskCounter, sanitizeProjectName, withProject, type McpToolResult,
} from '../../../../../../src/main/agent/mcp-http/handler-helpers';
import { findProjectMentions, isCommonWordName, type MentionCandidate } from '../../../../../../src/main/agent/mcp-http/project-mention';
import { buildServerInstructions } from '../../../../../../src/main/agent/mcp-http/server-instructions';
import { createToolArgumentNotices, logMcpToolArguments } from '../../../../../../src/main/agent/mcp-http/tool-call-logging';
import { mcpToolCallerOf, runReportedTool, type McpToolCaller } from '../../../../../../src/main/agent/mcp-http/tool-reporting';
import { scopeServerToWorkflowAgent, workflowAgentMayUse } from '../../../../../../src/main/agent/mcp-http/workflow-agent-scope';
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { browserPaneRegistry } from '../../../../../../src/main/browser/browser-pane-registry';
import type { DesignRole } from '../../../../../../src/main/artifacts/design-roles';
import type { WorktreeBaseRefInput } from '../../../../../../src/main/git/worktree-list';
import { z } from 'zod/v4';
import { callTool, collect, open, OTHER, OWN, plain, type World } from './world';

const other = (name: string): MentionCandidate => ({ name, isActive: false });
const mentions = (names: (string | MentionCandidate)[], title: string, description = ''): [MentionCandidate[], string, string] =>
  [names.map((name) => (typeof name === 'string' ? other(name) : name)), title, description];

const MENTIONS = [
  mentions([], ''),
  mentions(['kangentic.com'], 'Fix kangentic.com-notes.md', 'see docs/kangentic.com/readme and kangentic.com.md'),
  mentions(['kangentic.com'], 'Deploy', "It is on kangentic.com. kangentic.com's page"),
  mentions(['kangentic-relay', 'Website'], 'Fix the thing', 'Run `kangentic-relay start` and ``a ` kangentic-relay`` then `Website'),
  mentions(['Website'], 'x', '```\nWebsite\n```\nthen Website'),
  mentions(['Website'], 'x', 'a\r\n~~~ts\r\nWebsite\r\n~~~\r\nthe Website board\r\n'),
  mentions(['Website'], 'x', '````\n```\nWebsite\n````\nWebsite'),
  mentions(['Website'], 'x', '```\n~~~\nWebsite'),
  mentions(['Website'], 'x', '  ```\nWebsite\n  `````  \nin Website'),
  // A path that starts the text is blanked like any other.
  mentions(['Website'], '/srv/x in the Website board', ''), mentions(['Website'], 'x', 'C:\\repos\\app: add it to Website'),
  mentions(['Website'], 'x', 'https://a.example/Website and www.Website.example, x://Website'),
  mentions(['Personal', 'orbit-api'], 'a personal note', 'ORBIT-API and personal'),
  mentions(['Personal'], 'Personal notes'),
  mentions(['Personal'], 'in Personal'),
  mentions(['Personal'], 'Add to the Personal board'),
  mentions(['Personal'], 'Notes', 'the Personal to do'),
  mentions(['Personal'], 'Personal notes', "put it on Personal's backlog"),
  mentions(['Personal'], 'Personal notes', 'Personal is named'),
  mentions(['my-app'], 'Do my-app things'),
  ...['in my-app', 'in the my-app board', "on my-app's board", 'the my-app to do', "my-app's backlog", 'add it to my-app', 'my-app\u2019s todo',
    'create a card in my-app', 'move the bug in my-app', 'Put this big task in my-app', 'add one two three four to my-app',
    'add one two three to my-app', 'add a file in my-app', 'move. Then to my-app', 'readd to my-app', 'MOVE INTO MY-APP', 'add tasks in my-app',
    'my-app boards', 'my-app Backlog.', 'the my-app TODO', 'bathe my-app todo', 'create\tnew\u00a0task\nunder my-app'].map((text) => mentions(['my-app'], 'x', text)),
  mentions(['my-app'], 'x', 'my-app here, and then add it to my-app'),
  mentions(['\u00c9cole', 'caf\u00e9-app', 'ab1'], '\u00c9cole and \u00e9cole', 'CAF\u00c9-APP, ab1\u0905, ab12, xab1, \u00c9coles'),
  mentions(['My   Site\t2', 'My Site 2'], 'my site 2'),
  mentions([{ name: 'kangentic', isActive: true }, 'ab', '  abc  ', 'zed'], 'kangentic zed ab abc'),
  mentions(['a.b*c'], 'about a.b*c. and a.b*c.d, aab*c'),
  mentions(['app'], '\u{1F600}app\u{1F600} app@x @app .app app_ app/x C:\\app app-x'),
  mentions(['web site'], 'x', `${'\u{1F600}'.repeat(45)} add to web site ${'\u{1F600}'.repeat(12)}`),
  mentions(['abcabc'], 'abcabcabc abcabc'),
  mentions(['stra\u00dfe-1'], 'STRA\u1e9eE-1'),
  mentions(['kit-1'], '\u212Ait-1 the kit-1 to do'),
];

function traceSearches(): unknown[] {
  const log: unknown[] = [];
  const seen = (label: string) => (event: AnswerSearchEvent): void => { log.push({ label, event }); };
  log.push(claimAnswerSearch('a'), isAnswerSearchWatched('a'), answerSearchProjects('a'));
  publishAnswerSearch('a', { query: 'nobody', sessionIds: [] });
  const stopFirst = watchAnswerSearches('a', seen('first'));
  log.push(isAnswerSearchWatched('a'), answerSearchProjects('a'));
  publishAnswerSearch('a', { query: 'q', sessionIds: ['s'], taskIds: ['t'] });
  for (let index = 0; index < 5; index += 1) log.push(claimAnswerSearch('a'));
  const stopSecond = watchAnswerSearches('a', seen('second'), ['p1', 'p2']);
  stopFirst();
  log.push(isAnswerSearchWatched('a'), [...(answerSearchProjects('a') ?? [])], claimAnswerSearch('a'));
  publishAnswerSearch('a', { query: 'r', sessionIds: [], taskIds: [] });
  stopSecond();
  log.push(isAnswerSearchWatched('a'));
  return log;
}

const URLS = [undefined, '', 'http://127.0.0.1:1/mcp/p'];
const call = (name: string, args: unknown): unknown => ({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } });
const long = 'd'.repeat(999);

function logged(body: unknown): unknown {
  const lines: unknown[] = [];
  const real = { log: console.log, warn: console.warn };
  console.log = (line: unknown) => { lines.push(['info', line]); };
  console.warn = (line: unknown) => { lines.push(['warn', line]); };
  const notices = createToolArgumentNotices();
  try { logMcpToolArguments(body, notices); } finally { Object.assign(console, real); }
  return { lines, notices: notices.labelsAbsentWithLargeDescription };
}

interface CallerInput { session?: string; sessions?: { tasks?: Record<string, string>; slots?: Record<string, string>; designers?: Record<string, string> } | null }
function caller({ session, sessions }: CallerInput): unknown {
  const lookup = {
    callerSessionId: session,
    sessions: sessions && {
      getSessionTaskId: (id: string) => sessions.tasks?.[id],
      getCommandTerminalSlot: (id: string) => sessions.slots?.[id],
      getDesignAgentFor: (id: string) => sessions.designers?.[id],
    },
  } as Parameters<typeof resolveMcpCaller>[0];
  const found = resolveMcpCaller(lookup);
  return { caller: found, taskId: resolveCallerTaskId(lookup), owner: callerBrowserOwner('project-1', found), kind: mcpToolCallerOf(found) };
}

async function resolve(world: World, selector: string | null | undefined): Promise<unknown> {
  const { resolver, log } = open(world);
  const result = await callTool(new Map([['t', {
    config: {},
    callback: () => withProject(resolver, selector, async (context, resolved) => ({
      content: [{ type: 'text', text: `${context.projectId} ${resolved.projectId} ${resolved.projectName} ${resolved.isDefault}` }],
    })),
  }]]), 't', {});
  return { result, log };
}

async function handled(world: World, command: string, selector: string | undefined, always: boolean): Promise<unknown> {
  const { resolver, log } = open(world);
  const result = await withProject(resolver, selector, (context) => callHandler(command, { a: 1, b: undefined, c: null }, context, 'It failed'), { alwaysAnnotate: always });
  return { result: plain(result), log };
}

const image = { type: 'image' as const, data: 'aGk=', mimeType: 'image/png' };

interface Panes { taskId: string; projectId: string | null; url: string | null; alive: boolean }
function instructions(world: World, browser: { owner?: string; panes?: Panes[] } | null, role: DesignRole): string {
  browserPaneRegistry.list = () => (browser?.panes ?? []) as unknown as ReturnType<typeof browserPaneRegistry.list>;
  return buildServerInstructions(open(world).resolver, browser !== null, role, browser?.owner);
}
const pane = (taskId: string, url: string | null, projectId: string | null = OWN, alive = true): Panes => ({ taskId, url, projectId, alive });
const many = (count: number, name: (index: number) => string): World => ({
  projects: Array.from({ length: count }, (_, index) => ({ id: index === 1 ? OWN : `id-${index}`, name: name(index) })),
});

const WORKFLOW_TOOLS: [string, boolean, string[]][] = [
  ['kangentic_save_workflow', false, ['workflow', 'project', 'title']],
  ['kangentic_link_workflow_tasks', false, ['title']],
  ['kangentic_request_project_access', false, []],
  ['kangentic_get_workflow', true, ['workflow', 'project']],
  ['kangentic_list_tasks', true, ['project']],
  ['kangentic_delete_task', false, ['project']],
  ['kangentic_browser_console', true, ['project']],
];

async function scoped(args: Record<string, unknown>): Promise<unknown> {
  const calls: unknown[] = [];
  const tools = collect((server) => {
    const target = scopeServerToWorkflowAgent(server, 'workflow-1');
    for (const [name, readOnlyHint, fields] of WORKFLOW_TOOLS) {
      const inputSchema = z.object(Object.fromEntries(fields.map((field) => [field, z.string().optional().describe(`The ${field}`)])));
      target.registerTool(name, { inputSchema, annotations: { readOnlyHint } }, async (given: unknown) => {
        calls.push({ name, args: plain(given) });
        return { content: [] };
      });
    }
  });
  for (const name of tools.keys()) await callTool(tools, name, args);
  const schemas = [...tools].map(([name, { config }]) => [name, plain(z.toJSONSchema(config.inputSchema as unknown as z.ZodType, { target: 'draft-7', io: 'input' }).properties)]);
  return { calls, schemas };
}

const TASK = (id: string, number: number, fields: Record<string, string>): string => {
  const named = { title: id, description: '', swimlane_id: 'lane', position: '0', created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z', ...fields };
  return `INSERT INTO tasks (id, display_id, ${Object.keys(named).join(', ')}) VALUES ('${id}', ${number}, ${Object.values(named).map((value) => `'${value}'`).join(', ')})`;
};
const LANE = "INSERT INTO swimlanes (id, name, position, color, created_at) VALUES ('lane', 'Lane', 0, '#000000', '2026-01-01T00:00:00.000Z')";
const TREES: World = {
  baseBranch: 'develop',
  sql: { [OWN]: [
    LANE,
    TASK('t1', 1, { worktree_path: '/repos/kangentic/.kangentic/worktrees/1', base_branch: 'release' }),
    TASK('t2', 2, { worktree_path: '/repos/kangentic/.kangentic/worktrees/2', resolved_base_branch: 'next' }),
    TASK('t3', 3, { worktree_path: '/repos/kangentic/.kangentic/worktrees/3' }),
    TASK('t4', 4, { branch_name: 'feature', base_branch: 'old' }),
  ] },
};
const tree = (worktreePath: string, branch: string | null = null, isMainCheckout = false): WorktreeBaseRefInput =>
  ({ projectId: OWN, projectPath: '/repos/kangentic', worktreePath, branch, isMainCheckout }) as WorktreeBaseRefInput;

export default {
  'command-names': { call: () => Object.keys(commandHandlers), inputs: [[]] },
  'project-mentions': { call: findProjectMentions, inputs: MENTIONS },
  'common-word-names': { call: isCommonWordName, inputs: [['Personal'], ['Field Notes'], ['QXV'], ['orbit-api'], [''], ['\u00c9cole'], ['A'], ['My  App'], ['App2']] },
  'answer-searches': { call: traceSearches, inputs: [[]] },
  'search-doc-keys': {
    call: (event: AnswerSearchEvent, sessions: [string, string[]][], tasks: [string, string[]][]) => searchDocKeys(event, new Map(sessions), new Map(tasks)),
    inputs: [
      [{ query: '', sessionIds: [] }, [], []],
      [{ query: 'q', sessionIds: ['s2', 's1', 'none'], taskIds: ['t1', 't1'] }, [['s1', ['a', 'b']], ['s2', ['c', 'a']]], [['t1', ['d', 'c']]]],
    ],
  },
  'caller-urls': {
    call: (url: string | undefined, id: string) => ({
      session: appendCallerSession(url, id), answer: appendAnswerCaller(url ?? '', id), workflow: appendWorkflowAgentCaller(url, id),
    }),
    inputs: URLS.flatMap((url) => [[url, 'id-1'], [url, '']]),
  },
  'caller-ids': {
    call: (id: string | undefined) => ({ isAnswer: isAnswerCaller(id), workflow: workflowIdOfCaller(id) }),
    inputs: [[undefined], [''], ['answer-1'], ['answer-'], ['workflow-'], ['workflow-9'], ['session']],
  },
  'task-session-urls': {
    call: urlNamesTaskSessionCaller,
    inputs: [[undefined], [''], ['nonsense'], ['http://h/mcp/p'], ['http://h/mcp/p/s'], ['http://h//mcp//p/s?x=1'], ['http://h/other/p/s'], ['http://h/mcp/p/answer-1'], ['http://h/mcp/p/workflow-1'], ['http://h/mcp/p/workflow-']],
  },
  callers: {
    call: caller,
    inputs: [
      [{}], [{ session: 's' }], [{ session: '', sessions: {} }], [{ session: 's', sessions: null }], [{ session: 's', sessions: {} }],
      [{ session: 's', sessions: { tasks: { s: 't' } } }], [{ session: 's', sessions: { tasks: { s: 't' }, designers: { s: 't' } } }],
      [{ session: 's', sessions: { designers: { s: 't' } } }], [{ session: 's', sessions: { tasks: { s: 't' }, slots: { s: 'command-terminal-2' } } }],
      [{ session: 's', sessions: { tasks: { s: 't' }, slots: { s: '' } } }], [{ session: 's', sessions: { tasks: { s: '' } } }], [{ session: 's', sessions: { tasks: { s: 't' }, designers: { s: '' } } }],
    ],
  },
  'tool-call-logs': {
    call: logged,
    inputs: [
      [null], ['text'], [[]], [[null, 1, [call('kangentic_create_task', {})]]], [{ method: 'tools/list' }], [{ method: 'tools/call' }], [{ method: 'tools/call', params: 'x' }],
      [call('kangentic_find_task', { labels: [] })], [call('kangentic_create_task', undefined)], [call('kangentic_create_task', null)], [call('kangentic_create_task', 'x')],
      [call('kangentic_create_task', ['a', 'b'])], [call('kangentic_create_task', { title: 'x', description: long, 2: 'b', 1: 'a' })],
      [call('kangentic_create_task', { title: 'x', description: `${long}d` })], [call('kangentic_update_task', { description: `${long.slice(1)}\u{1F600}`, taskId: '1' })],
      [call('kangentic_update_task', { description: `${long}d`, labels: null })],
      [[call('kangentic_create_task', { description: `${long}dd` }), call('kangentic_update_task', { description: `${long}ddd` }), call('kangentic_create_task', { description: 7 })]],
    ],
  },
  'reported-tools': {
    now: '2026-01-01T00:00:00.000Z',
    call: async (message: string, kind: McpToolCaller | undefined, tookMs = 0) => {
      const { log } = open({});
      const now = Date.now;
      const fails = async (): Promise<never> => { Date.now = () => now() + tookMs; throw new Error(message); };
      try {
        const outcome = await runReportedTool('kangentic_x', fails, [], kind).catch((error: Error) => error.message);
        return { outcome, log };
      } finally { Date.now = now; }
    },
    inputs: [['boom', undefined], ['', 'task'], ['a', 'command_terminal'], ['a', 'workflow_agent'], ['a', 'answer_agent'], ['a', 'task', 1200]],
  },
  'resolved-projects': {
    call: resolve,
    inputs: [
      [{}, undefined], [{}, null], [{}, '  '], [{}, 'WEBSITE '], [{}, 'kangentic'], [{}, OTHER.toUpperCase()], [{}, OWN], [{}, 'nope'],
      [{ projects: [] }, 'nope'], [{ gone: [OTHER] }, 'website'], [{ gone: [OTHER] }, OTHER], [{ projectsFail: 'disk I/O error' }, 'website'], [{ projectsFail: 'disk I/O error' }, ''],
      [{ projects: [{ id: OWN, name: 'Kangentic' }, { id: 'b', name: 'Same' }, { id: 'c', name: 'same' }] }, 'SAME'],
      [{ projects: [{ id: OWN, name: 'Kangentic' }, { id: 'b', name: OTHER }] }, OTHER],
      [{ projects: [{ id: OWN, name: 'Kangentic' }, { id: 'b', name: `A]\r\nB${'\u{1F600}'.repeat(40)}` }] }, `a]\r\nb${'\u{1F600}'.repeat(40)}`],
    ],
  },
  'project-summaries': {
    call: (world: World) => open(world).resolver.listProjects(),
    inputs: [[{}], [{ projects: [] }], [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: '/srv/r' } }, { id: 'n', name: 'Null', remote: null }] }]],
  },
  'resolver-settings': {
    call: (world: World, projectId: string) => {
      const { resolver } = open(world);
      return { indexing: resolver.isMemoryIndexingEnabled(), agent: resolver.getProjectDefaultAgent(projectId), validation: resolver.getAgentValidationConfig() };
    },
    inputs: [
      [{ config: null }, OWN], [{ config: {} }, OTHER], [{ config: { knowledgeGraph: { indexingEnabled: false } } }, 'none'],
      [{ config: { knowledgeGraph: { indexingEnabled: true }, agent: { cliPaths: { claude: null, codex: '/bin/codex' } }, discoveredModelsByAgent: { claude: ['opus'] } } }, OWN],
    ],
  },
  'worktree-base-refs': {
    call: (world: World, inputs: WorktreeBaseRefInput[]) => { const { resolver } = open(world); return inputs.map((input) => resolver.resolveWorktreeBaseRef(input)); },
    inputs: [
      [TREES, [
        tree('/repos/kangentic', 'main', true), tree('/repos/kangentic/.kangentic/worktrees/1'), tree('/repos/kangentic/.kangentic/worktrees/2/'), tree('/repos/kangentic/.kangentic/worktrees/3'),
        tree('/elsewhere', 'feature'), tree('/elsewhere', 'unknown'), tree('/elsewhere', ''),
        tree('/repos/kangentic', 'feature', true), tree('/repos/kangentic/.kangentic/worktrees/3', 'feature'), tree('/repos/kangentic/.kangentic/worktrees/1', 'feature'),
      ]],
      [{ ...TREES, sql: { [OWN]: ['DROP TABLE tasks'] } }, [tree('/x'), tree('/x', 'feature')]],
      [{ config: { git: { defaultBaseBranch: 'trunk' } } }, [tree('/x')]], [{ config: null }, [tree('/x')]], [{}, [tree('/x')]],
    ],
  },
  'handled-commands': {
    call: handled,
    inputs: [
      [{}, 'list_columns', undefined, false], [{}, 'list_columns', undefined, true], [{}, 'list_columns', 'Website', false], [{}, 'no_such_command', undefined, false],
      [{ answers: { list_columns: { throws: 'boom' } } }, 'list_columns', 'Website', false],
      [{ answers: { list_columns: { success: false } } }, 'list_columns', undefined, false],
      [{ answers: { list_columns: { success: false, error: '' } } }, 'list_columns', undefined, false],
      [{ answers: { list_columns: { data: { b: 1.0, 2: [null], a: '\u00e9' } } } }, 'list_columns', undefined, false],
      [{ answers: { list_columns: {} } }, 'list_columns', undefined, false], [{ answers: { list_columns: { data: null, message: '' } } }, 'list_columns', undefined, false],
      [{ answers: { list_columns: { message: 'See', picture: { base64: 'aGk=', mimeType: 'image/jpeg' } } } }, 'list_columns', 'Website', false],
    ],
  },
  'notice-lines': {
    call: (result: McpToolResult) => appendNoticeLine(result, 'Note.'),
    inputs: [[{ content: [] }], [{ content: [{ type: 'text', text: 'a' }, image] }], [{ content: [image, { type: 'text', text: 'a' }] }], [{ content: [{ type: 'text', text: 'a' }], isError: true }]],
  },
  'sanitized-project-names': {
    call: sanitizeProjectName,
    inputs: [[''], ['a]b\r\nc'], ['x'.repeat(60)], ['x'.repeat(61)], ['\u{1F600}'.repeat(30)], ['\u{1F600}'.repeat(31)]],
  },
  'cross-project-mentions': {
    call: (title: string, description: string) => detectCrossProjectMention(open({}).resolver, title, description),
    inputs: [['Fix the website', ''], ['Website', 'add it to Website'], ['Kangentic', '']],
  },
  'task-counters': {
    call: (limit: number | undefined, count: number) => { const counter = makeTaskCounter(limit); return [Array.from({ length: count }, () => counter.tryReserve()).filter(Boolean).length, counter.limit()]; },
    inputs: [[2, 4], [0, 1], [undefined, 501]],
  },
  'server-instructions': {
    call: instructions,
    inputs: [
      [{}, null, 'unset'], [{ projects: [] }, null, 'unset'], [{ projects: [] }, { panes: [pane('t', 'http://a', 'x')] }, 'outside'],
      [{}, {}, 'drawer'], [{}, {}, 'task_agent'],
      [{}, { owner: 't1', panes: [pane('t1', 'http://localhost:1'), pane('t2', null, OTHER), pane('t3', 'x', OWN, false)] }, 'unset'],
      [{}, { panes: [pane('t1', null)] }, 'unset'], [{}, { panes: [pane('t1', `http://a/${'b'.repeat(80)}`), pane('t2', '')] }, 'unset'],
      [{}, { panes: Array.from({ length: 7 }, (_, index) => pane(`t${index}`, `http://a/${index}`)) }, 'unset'],
      [{}, { panes: [pane('t1', `${'a'.repeat(76)}\u{1F600}${'b'.repeat(9)}`)] }, 'unset'],
      [{}, { owner: 't1', panes: [pane('design-agent::t1', 'http://hidden'), pane('t1', 'http://shown')] }, 'unset'],
      [{}, { owner: 'design-agent::t1', panes: [pane('design-agent::t1', 'http://hidden')] }, 'drawer'],
      [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: '/srv/r' } }] }, {}, 'unset'],
      [many(20, (index) => `Project ${index}`), null, 'unset'], [many(21, (index) => `Project ${index}`), null, 'unset'], [many(25, (index) => `${index} ${'long name '.repeat(8)}`), {}, 'unset'],
      [many(2, () => 'Bad]\r\nname'), null, 'unset'], [{}, { panes: [pane('t1', `http://a/${'b'.repeat(71)}`)] }, 'unset'],
      [{ projects: [{ id: OWN, name: 'Remote', path: 'C:\\shell\\r', remote: { hostId: 'h1', path: `/srv/${'r'.repeat(4000)}` } }, { id: OTHER, name: 'Website', path: '/repos/website' }] }, {}, 'unset'],
    ],
  },
  'workflow-agent-tools': { call: scoped, inputs: [[{}], [{ workflow: ' ', project: 'P', title: 'T' }], [{ workflow: 'mine', project: 'P' }]] },
  'workflow-agent-use': { call: workflowAgentMayUse, inputs: [['kangentic_x', true], ['kangentic_x', false], ['kangentic_save_workflow', false], ['kangentic_browser_x', true]] },
};

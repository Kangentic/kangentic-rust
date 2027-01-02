// A workflow's own agent: what it is told, its start, its pauses and what it says while it runs.
import fs from 'node:fs';
import { WorkflowRepository } from '../../../../../src/main/db/repositories/workflow-repository';
import * as agent from '../../../../../src/main/workflows/workflow-agent';
import { workflowAgentEffort } from '../../../../../src/main/workflows/workflow-agent-effort';
import {
  WORKFLOW_AGENT_VARIABLE_NAMES, briefXmlOf, buildWorkflowAgentContinueMessage, buildWorkflowAgentFirstMessage, describeColumnsForPlanning,
} from '../../../../../src/main/workflows/workflow-agent-prompt';
import { readWorkflow } from '../../../../../src/main/workflows/workflow-service';
import type { Session } from '../../../../../src/shared/types';
import {
  type App, type Call, type Methods, type World, B_PLANNING, B_TO_DO, CODE_REVIEW, DONE, EXECUTING, MERGE, PLANNING, TESTING, TO_DO,
  automation, link, liveSession, row, scenarios, task, workflow,
} from './app';

const id = (number: number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;
const read = (app: App, projectId: string, workflowId: string) => {
  const found = new WorkflowRepository(app.db(projectId)).getById(workflowId);
  if (!found) throw new Error(`The recording has no workflow ${workflowId}.`);
  return found;
};

export const told: Methods = {
  columns: (_app, projectId: string) => describeColumnsForPlanning(projectId),
  brief: (app, projectId: string, workflowId: string) => briefXmlOf(projectId, read(app, projectId, workflowId)),
  variables: () => WORKFLOW_AGENT_VARIABLE_NAMES,
  first: (app, projectId: string, workflowId: string, template: string, reserved?: number) =>
    buildWorkflowAgentFirstMessage(app.context, projectId, read(app, projectId, workflowId), template, reserved),
  continue: (app, projectId: string, workflowId: string, template: string, reason: 'not-resumed' | 'saved-elsewhere') =>
    buildWorkflowAgentContinueMessage(app.context, projectId, read(app, projectId, workflowId), template, reason),
  view: (app, projectId: string, workflowId: string) => readWorkflow(app.context, projectId, workflowId),
};

export const TEMPLATE = 'Plan {{projectName}} in {{projectPath}} from {{baseBranch}}.\n{{columns}}\n{{brief_xml}}';
const planned = (key: string, values: Record<string, unknown> = {}) => ({
  key, title: `Planned ${key}`, description: '', project_id: null, existing_task_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null,
  skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: [], priority: 0, base_branch: null, use_worktree: null, run_mode: null, profile_id: null,
  agent_override: null, model_override: null, effort_override: null, permission_mode: null, plan_approval: null, canvas_x: null, canvas_y: null, ...values,
});
const draft = (tasks: unknown[], links: unknown[] = []) => JSON.stringify({ tasks, links });
const moved = (moveId: string, taskId: string, from: string | null, to: string, at: string) =>
  row('task_moves', { id: moveId, task_id: taskId, from_swimlane_id: from, to_swimlane_id: to, origin: 'person', at });

const stalled = (taskId: string, column: string) => row('automation_runs', {
  id: `stall-${taskId}`, automation_id: 'x', automation_name: 'x', type: 'workflow_stalled', task_id: taskId, swimlane_id: column, trigger: 'turn_end', status: 'skipped', condition_reason: 'it stopped.', started_at: '2026-12-23T08:00:00.000Z',
});

const MIXED = 'Say "hi" to \'Zoë\' and `you`.\r\nIt costs 100% of $HOME & {{title}} \\ 日本語 🚀';

const prompts: Array<[World, Call[]]> = [
  [
    {
      projects: [{ id: 'a' }, { id: 'b' }, { id: 'c', at: 'gone' }],
      config: { baseBranch: 'develop' },
      rows: {
        a: [
          workflow('brief', { state: 'draft', brief: '  Sign in with <keys>\n\nUse a passkey & a code.  ', source_task_id: 'source' }),
          workflow('line', { state: 'draft', brief: 'One line', source_task_id: 'nobody' }),
          workflow('bare', { state: 'draft', brief: '  ' }),
          workflow('wide', { state: 'draft', brief: 'Wide', draft_json: draft([planned('t1', { project_id: 'b' }), planned('t2', { project_id: 'c' }), planned('t3', { project_id: 'nowhere' })]) }),
          task('source'),
          `UPDATE swimlanes SET description = 'Look at <the diff>.' || char(10) || 'Say why.', auto_command = ' /code-review <now> ' WHERE id = '${CODE_REVIEW}'`,
          `UPDATE swimlanes SET session_target = 'isolated', auto_command = '  ' WHERE id = '${TESTING}'`,
          `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${MERGE}'`,
          automation('next', EXECUTING, { name: 'Move <on>' }),
          automation('off', EXECUTING, { name: 'Off', enabled: 0 }),
          automation('back', CODE_REVIEW, { name: 'Back', config_json: '{"targetColumn":"Executing"}', final_line: 'Verdict: Blocked' }),
          automation('tell', TESTING, { name: 'Tell', type: 'send_message', trigger: 'enter', config_json: '{"message":"Go"}' }),
          automation('leave', TESTING, { name: 'Leave', type: 'notify', trigger: 'exit', position: 1, config_json: '{}' }),
          ...['one', 'two'].flatMap((name) => [
            task(name, { swimlane_id: DONE }),
            moved(`${name}-1`, name, TO_DO, EXECUTING, '2026-12-01T00:00:00.000Z'),
            moved(`${name}-2`, name, EXECUTING, DONE, '2026-12-02T00:00:00.000Z'),
          ]),
          moved('one-3', 'one', DONE, TESTING, '2026-12-03T00:00:00.000Z'),
          moved('one-4', 'one', TESTING, DONE, '2026-12-04T00:00:00.000Z'),
        ],
        b: [`UPDATE swimlanes SET plan_approval = 'automatic', permission_mode = 'plan' WHERE id = '${B_PLANNING}'`],
      },
    },
    [
      ['columns', 'a'], ['columns', 'b'], ['variables'],
      ['brief', 'a', 'brief'], ['brief', 'a', 'line'], ['brief', 'a', 'bare'],
      ['first', 'a', 'brief', TEMPLATE], ['first', 'a', 'wide', TEMPLATE], ['first', 'a', 'wide', TEMPLATE, 6_000], ['first', 'a', 'bare', 'No variables, {{unknown}}'],
      ['continue', 'a', 'bare', TEMPLATE, 'not-resumed'], ['continue', 'a', 'wide', TEMPLATE, 'not-resumed'], ['continue', 'a', 'wide', TEMPLATE, 'saved-elsewhere'],
      ['continue', 'a', 'wide', `${TEMPLATE}${'%'.repeat(2_000)}`, 'saved-elsewhere'],
      ['sql', 'a', `UPDATE workflows SET draft_json = '{' WHERE id = 'wide'`],
      ['continue', 'a', 'wide', TEMPLATE, 'not-resumed'],
    ],
  ],
  [
    { projects: [{ id: 'a', remote: { hostId: 'h', path: '/srv/<a>' } }], unlisted: [], rows: { a: [workflow('w', { state: 'draft', brief: 'B', source_task_id: 's' }), 'DROP TABLE column_automations', 'DROP TABLE tasks'] } },
    [['columns', 'a'], ['brief', 'a', 'w'], ['first', 'a', 'w', TEMPLATE], ['continue', 'a', 'w', TEMPLATE, 'not-resumed'], ['sql', 'a', 'DROP TABLE swimlanes'], ['columns', 'a']],
  ],
  [
    { projects: [{ id: 'a' }], unlisted: ['a'], rows: { a: [workflow('w', { state: 'draft', brief: 'B' })] } },
    [['first', 'a', 'w', TEMPLATE]],
  ],
  // Columns whose names a reader could take for tags, on both boards, and one with many automations.
  [
    {
      projects: [{ id: 'a' }, { id: 'b' }],
      rows: {
        a: [
          workflow('w', { state: 'draft', brief: 'B', draft_json: draft([planned('t1', { project_id: 'b' })]) }),
          `UPDATE swimlanes SET name = 'QA <fast> & "loose"' WHERE id = '${TESTING}'`,
          ...Array.from({ length: 60 }, (_, index) => automation(`many-${index}`, CODE_REVIEW, { name: `Rule ${index} <${index}>`, position: index, enabled: index % 7 === 6 ? 0 : 1 })),
        ],
        b: [`UPDATE swimlanes SET name = '</board> <b>' WHERE id = '${B_PLANNING}'`],
      },
    },
    [['columns', 'a'], ['columns', 'b'], ['first', 'a', 'w', TEMPLATE], ['continue', 'a', 'w', TEMPLATE, 'not-resumed']],
  ],
  // The saved plan is there and cannot be read.
  [
    { projects: [{ id: 'a' }], rows: { a: [workflow('w', { state: 'running', brief: 'B' }), task('t', { workflow_id: 'w' }), 'DROP TABLE task_links'] } },
    [['continue', 'a', 'w', TEMPLATE, 'not-resumed'], ['continue', 'a', 'w', TEMPLATE, 'saved-elsewhere']],
  ],
  // Quotes, what a shell reads, and other alphabets.
  [
    { projects: [{ id: 'a' }], rows: { a: [workflow('w', { state: 'draft', brief: MIXED })] } },
    [['brief', 'a', 'w'], ['first', 'a', 'w', TEMPLATE], ['continue', 'a', 'w', TEMPLATE, 'not-resumed']],
  ],
];

/** A task of the workflow with a number of its own, so that the numbers of all other tasks stay. */
const B_TESTING = id(12);
const numbered = (taskId: string, number: number, values: Record<string, unknown>) =>
  row('tasks', { id: taskId, title: `Task ${taskId}`, display_id: number, swimlane_id: TO_DO, position: 0, created_at: 't', updated_at: 't', workflow_id: 'w', ...values });
const views: Array<[World, Call[]]> = [
  [
    {
      projects: [{ id: 'a' }, { id: 'b' }, { id: 'h', hidden: true }],
      profiles: [{ id: 'fast', name: 'Fast', columns: {} } as never],
      rows: {
        a: [
          `UPDATE swimlanes SET description = 'A person merges it.', session_target = 'isolated' WHERE id = '${MERGE}'`,
          automation('back', MERGE, { config_json: '{"targetColumn":"Executing"}', final_line: 'Blocked' }),
          workflow('w', { plan_approval: 'automatic' }),
          workflow('d', {
            state: 'draft',
            draft_json: draft([
              planned('t1', { wait_swimlane_ids: [PLANNING, TESTING], profile_id: 'fast', plan_approval: 'manual', run_mode: 'bypass', model_override: 'big' }),
              planned('t2', { existing_task_id: 'joins', route_start_swimlane_id: EXECUTING, skipped_swimlane_ids: [TESTING] }),
              planned('t3', { existing_task_id: 'nobody', project_id: 'b', profile_id: 'gone' }),
              planned('t4', { project_id: 'nowhere' }),
            ], [{ blocker: 't1', blocked: 't2' }, { blocker: 't3', blocked: 't2' }]),
          }),
          workflow('empty', { state: 'draft' }),
          task('joins', { swimlane_id: PLANNING }),
          task('todo', { workflow_id: 'w', wait_swimlane_ids: JSON.stringify([PLANNING, CODE_REVIEW]), profile_id: 'fast', plan_approval: 'manual' }),
          task('works', { workflow_id: 'w', swimlane_id: EXECUTING, base_branch: 'next', effort_override: 'high' }),
          task('merges', { workflow_id: 'w', swimlane_id: MERGE }),
          task('done', { workflow_id: 'w', swimlane_id: DONE }),
          task('archived', { workflow_id: 'w', swimlane_id: DONE, archived_at: 't' }),
          link(['a', 'done'], ['a', 'todo']), link(['b', 'far'], ['a', 'todo']), link(['a', 'gone'], ['a', 'todo']), link(['h', 'hidden'], ['a', 'todo']),
          link(['a', 'todo'], ['b', 'far']),
          row('automation_runs', { id: 'r', task_id: 'works', swimlane_id: EXECUTING, automation_id: 'auto', automation_name: 'Tests', type: 'run_script', trigger: 'turn_end', status: 'failed', detail: 'It failed.', started_at: 't' }),
        ],
        b: [task('far', { workflow_id: 'w', workflow_project_id: 'a', swimlane_id: B_TO_DO })],
        h: [task('hidden', { workflow_id: 'w', workflow_project_id: 'a', swimlane_id: id(17) })],
      },
    },
    [
      ['view', 'a', 'w'], ['view', 'a', 'd'], ['view', 'a', 'empty'], ['view', 'a', 'none'],
      ['sql', 'a', "UPDATE workflows SET state = 'paused' WHERE id = 'w'", 'DROP TABLE automation_runs'], ['view', 'a', 'w'],
      ['sql', 'a', "UPDATE workflows SET state = 'running' WHERE id = 'w'"], ['view', 'a', 'w'],
    ],
  ],
  [
    {
      projects: [{ id: 'a' }, { id: 'c', at: 'gone' }, { id: 'broken' }],
      rows: {
        a: [
          workflow('d', { state: 'draft', draft_json: draft([planned('t1', { project_id: 'broken', existing_task_id: 'y' })]) }),
          workflow('w'), task('two', { workflow_id: 'w' }), link(['c', 'away'], ['a', 'two']), link(['broken', 'unread'], ['a', 'two']),
        ],
        broken: ['DROP TABLE tasks'],
      },
    },
    [['view', 'a', 'd'], ['view', 'a', 'w'], ['view', 'c', 'w']],
  ],
  [
    { projects: [{ id: 'a' }, { id: 'x', at: 'closed' }], rows: { a: [workflow('w'), task('one', { workflow_id: 'w' }), link(['x', 'unread'], ['a', 'one'])] } },
    [['view', 'a', 'w'], ['view', 'x', 'w']],
  ],
  // Tasks that stopped, one of them done since, and one whose column is gone.
  [
    {
      rows: { a: [
        workflow('w'), task('stops', { workflow_id: 'w', swimlane_id: EXECUTING }), task('ended', { workflow_id: 'w', swimlane_id: DONE }), stalled('stops', EXECUTING), stalled('ended', DONE),
        'PRAGMA foreign_keys = OFF', task('astray', { workflow_id: 'w', swimlane_id: 'deleted' }), 'PRAGMA foreign_keys = ON',
      ] },
    },
    [['view', 'a', 'w']],
  ],
  [{ fails: ['project'], rows: { a: [workflow('w'), task('one', { workflow_id: 'w' }), workflow('d', { state: 'draft', draft_json: draft([planned('t1')]) })] } }, [['view', 'a', 'w'], ['view', 'a', 'd']]],
  // Which waits are ahead: a route that is chosen leaves some out, a task that went on has passed some, and each board says what its own column is for.
  [
    {
      projects: [{ id: 'a' }, { id: 'b' }],
      rows: {
        a: [
          `UPDATE swimlanes SET description = 'A person tests it.' WHERE id = '${TESTING}'`,
          automation('back', TESTING, { config_json: '{"targetColumn":"Executing"}', final_line: 'Blocked' }),
          workflow('w'),
          numbered('chosen', 1, { route_start_swimlane_id: EXECUTING, route_last_swimlane_id: TESTING, skipped_swimlane_ids: JSON.stringify([CODE_REVIEW]), wait_swimlane_ids: JSON.stringify([PLANNING, CODE_REVIEW, TESTING, MERGE]) }),
          numbered('passed', 2, { swimlane_id: MERGE, wait_swimlane_ids: JSON.stringify([PLANNING, EXECUTING]) }),
          numbered('planned', 3, { wait_swimlane_ids: JSON.stringify([PLANNING]) }),
        ],
        b: [
          `UPDATE swimlanes SET description = 'The other team tests it' WHERE id = '${B_TESTING}'`,
          automation('back', B_TESTING, { config_json: '{"targetColumn":"Executing"}', final_line: 'Blocked' }),
          numbered('far', 4, { workflow_project_id: 'a', swimlane_id: B_TO_DO, wait_swimlane_ids: JSON.stringify([B_PLANNING]) }),
        ],
      },
    },
    [['view', 'a', 'w']],
  ],
];

const GRID = { cols: 80, rows: 24 };
const runs: Methods = {
  register: (app) => agent.registerWorkflowAgentLifecycle(app.context),
  open: (app, projectId: string, workflowId: string, grid = GRID) => agent.openWorkflowAgent(app.context, projectId, workflowId, grid),
  openTwice: (app, projectId: string, workflowId: string) =>
    Promise.all([1, 2].map(async () => (await agent.openWorkflowAgent(app.context, projectId, workflowId, GRID)).session?.id)),
  resume: (app, projectId: string, workflowId: string, grid = GRID) => agent.resumeWorkflowAgent(app.context, projectId, workflowId, grid),
  pause: (app, workflowId: string) => agent.pauseWorkflowAgent(app.context, workflowId),
  end: (app, workflowId: string) => agent.endWorkflowAgent(app.context, workflowId),
  endProject: (app, projectId: string) => agent.endWorkflowAgentsOfProject(app.context, projectId),
  summary: (app, workflowId: string) => agent.workflowAgentSummary(app.context, workflowId),
  readable: (app, projectId: string, workflowId: string) => agent.readableProjectsOf(app.context, projectId, read(app, projectId, workflowId)),
  ask: (app, projectId: string, workflowId: string, wanted: string) => agent.requestWorkflowAgentProjectAccess(app.context, projectId, workflowId, wanted),
  requireIdle: (app, workflowId: string) => agent.requireWorkflowAgentIdle(app.context, workflowId),
  move: (app, workflowId: string, accountId: string, message: string | null, isSafe: boolean, startContext?: string) =>
    agent.restartWorkflowAgentOn(app.context, workflowId, accountId, message ?? undefined, () => isSafe, startContext),
  activity: (app, sessionId: string, activity: string) => {
    app.activity[sessionId] = activity;
    app.emit('activity', sessionId, activity);
  },
  exit: (app, sessionId: string, exitCode: number, intentional: boolean) => {
    app.session(sessionId).status = 'exited';
    app.emit('exit', sessionId, exitCode, intentional);
  },
  emit: (app, event: string, ...values: unknown[]) => app.emit(event, ...values),
  effort: (_app, sessionId: string) => workflowAgentEffort(sessionId),
  hasFolder: (_app, folder: string) => fs.existsSync(folder),
};

const CHOICE = { agent: 'planner', model: 'big', effort: 'high' };
// The migrations take the first seven ids. A new conversation takes the next one before its session does.
const [RESUMED, NEW, NEXT] = [id(8), id(9), id(10)];
const kept = (values: Record<string, unknown> = {}) => workflow('w', { state: 'draft', brief: 'Build it', agent_name: 'planner', agent_session_id: 'talk', agent_cwd: '/a', ...values });
const running = (changes: Partial<Session> = {}) => liveSession('live', 'w', { workflowId: 'w', agentSessionId: 'talk', transient: true, ...changes });
const world = (changes: World = {}, rows: string[] = [workflow('w', { state: 'draft', brief: 'Build it' })]): World =>
  ({ config: { workflows: { ...CHOICE, agentPrompt: TEMPLATE } }, rows: { a: rows }, ...changes });

const starts: Array<[World, Call[]]> = [
  [world(), [['open', 'a', 'w'], ['summary', 'w'], ['effort', NEW], ['open', 'a', 'w'], ['hasFolder', '/a/.kangentic/sessions/w'], ['end', 'w'], ['hasFolder', '/a/.kangentic/sessions/w'], ['summary', 'w']]],
  [world(), [['openTwice', 'a', 'w']]],
  // What keeps an agent from starting.
  [world({ projects: [{ id: 'a' }, { id: 'c', at: 'gone' }] }, [workflow('w', { state: 'done', title: 'Sign in' })]), [['open', 'c', 'w'], ['open', 'a', 'none'], ['open', 'a', 'w']]],
  [world({ unlisted: ['a'] }), [['open', 'a', 'w']]],
  [world({ config: {} }), [['open', 'a', 'w']]],
  [world({ config: { workflows: { agent: 'planner' } } }), [['open', 'a', 'w']]],
  [world({ config: { workflows: { agent: 'nobody', model: 'm' } } }), [['open', 'a', 'w']]],
  [world({ agents: { planner: { sharedMcp: true } } }), [['open', 'a', 'w']]],
  [world({ config: { workflows: CHOICE, mcpOff: true } }), [['open', 'a', 'w']]],
  [world({ noMcpServer: true }), [['open', 'a', 'w']]],
  [world({ agents: { planner: { notFound: true } } }), [['open', 'a', 'w']]],
  [world({ agents: { planner: { blocked: 'Another program holds its settings.' } } }), [['open', 'a', 'w']]],
  // A plan no agent has seen waits for somebody to ask.
  [
    world({}, [
      workflow('w', { state: 'draft', brief: 'B', draft_json: draft([planned('t1')]) }), workflow('open', { state: 'running' }), task('t', { workflow_id: 'open' }),
      workflow('nobody', { state: 'running' }),
    ]),
    [['open', 'a', 'w'], ['open', 'a', 'open'], ['open', 'a', 'nobody'], ['resume', 'a', 'w']],
  ],
  // The size of its terminal.
  [world({}, [workflow('w', { state: 'draft', brief: 'B', agent_pty_cols: 100, agent_pty_rows: 30 })]), [['open', 'a', 'w', {}]]],
  [world(), [['open', 'a', 'w', {}], ['end', 'w'], ['open', 'a', 'w', { cols: 90 }], ['pause', 'w'], ['resume', 'a', 'w', { cols: 70, rows: 20 }], ['pause', 'w'], ['resume', 'a', 'w', {}]]],
  // What an adapter can do.
  [
    world({
      agents: { planner: { readable: true, readOnly: true, env: { ONE: '1', TWO: '2' }, exitKeys: ['\x1b', '/exit\r'] } },
      accounts: { planner: { id: 'account', kind: 'folder', env: { TWO: 'account', HOME_OF: '/x' } } },
      config: { workflows: { ...CHOICE, agentPrompt: TEMPLATE }, browserOff: true, cliPaths: { planner: '/opt/planner' } },
      projects: [{ id: 'a' }, { id: 'b' }, { id: 'c' }],
    }, [workflow('w', { state: 'draft', brief: 'B', agent_read_project_ids: '["c","gone"]', draft_json: draft([planned('t1', { project_id: 'b' })]), agent_name: 'writer' })]),
    [['readable', 'a', 'w'], ['open', 'a', 'w'], ['summary', 'w']],
  ],
  [world({ agents: { planner: { noCallerId: true, creates: { agentSessionId: 'made', outcome: 'ok' } } } }), [['open', 'a', 'w']]],
  [world({ agents: { planner: { noCallerId: true, creates: { agentSessionId: null, outcome: 'timeout' } } } }), [['open', 'a', 'w']]],
  [
    world({ agents: { planner: { noCallerId: true, capturesId: true } } }),
    [
      ['register'], ['open', 'a', 'w'], ['emit', 'agent-session-id', RESUMED, 'w', 'a', 'said'],
      ['emit', 'agent-session-id', RESUMED, 'w', 'a', 'said'], ['emit', 'agent-session-id', 'nobody', 'w', 'a', 'said'],
      ['sql', 'a', "UPDATE workflows SET state = 'done'"], ['emit', 'agent-session-id', RESUMED, 'w', 'a', 'later'],
    ],
  ],
  // A first prompt that is too long for the command line is typed in.
  [world({ agents: { planner: { typedFirst: true } }, config: { workflows: { ...CHOICE, agentPrompt: `${TEMPLATE}${'x'.repeat(130_000)}` } } }), [['open', 'a', 'w'], ['tick', 3_000]]],
  // The conversation it had.
  [world({}, [kept()]), [['open', 'a', 'w'], ['summary', 'w']]],
  [world({}, [kept({ agent_name: 'writer' })]), [['open', 'a', 'w'], ['effort', RESUMED]]],
  [world({ agents: { writer: { gone: true } } }, [kept({ agent_name: 'writer' })]), [['open', 'a', 'w'], ['summary', 'w']]],
  [world({ agents: { writer: { sharedMcp: true } } }, [kept({ agent_name: 'writer', draft_json: draft([planned('t1')]) })]), [['open', 'a', 'w']]],
  [world({}, [kept({ agent_session_id: null, draft_json: draft([planned('t1')]) })]), [['open', 'a', 'w'], ['summary', 'w'], ['pause', 'w'], ['resume', 'a', 'w'], ['summary', 'w']]],
  // A project on a host.
  [
    world({
      projects: [{ id: 'a', remote: { hostId: 'h', path: '/srv/a' } }, { id: 'b', remote: { hostId: 'h', path: '/srv/b' } }, { id: 'c', remote: { hostId: 'other', path: '/srv/c' } }, { id: 'd' }],
      agents: { planner: { readable: true, noCallerId: true, creates: { agentSessionId: 'made', outcome: 'ok' } } },
      accounts: { planner: { id: 'account', kind: 'folder', env: {} } },
    }, [workflow('w', { state: 'draft', brief: 'B', agent_read_project_ids: '["b","c","d"]' })]),
    [['open', 'a', 'w'], ['ask', 'a', 'w', 'a'], ['ask', 'a', 'w', 'b'], ['ask', 'a', 'w', 'c'], ['ask', 'a', 'w', 'd'], ['end', 'w']],
  ],
  [world({ projects: [{ id: 'a', remote: { hostId: 'h', path: '/srv/a' } }], hostFails: 'The host is away.' }), [['open', 'a', 'w']]],
  // What goes wrong, and what happens while it starts.
  [world({ agents: { planner: { trustFails: true } } }), [['open', 'a', 'w'], ['open', 'a', 'w']]],
  [world({ agents: { planner: { envFails: true } } }), [['open', 'a', 'w']]],
  [world({ fails: ['spawn'] }), [['open', 'a', 'w']]],
  [world({ during: { trust: [['sql', 'a', "UPDATE workflows SET state = 'done'"]] } }), [['open', 'a', 'w']]],
  [world({ during: { trust: [['sql', 'a', 'DELETE FROM workflows']] } }), [['open', 'a', 'w']]],
  [world({ during: { trust: [['sql', 'a', 'ALTER TABLE workflows RENAME TO w']] } }), [['open', 'a', 'w']]],
  [world({ during: { shell: [['pause', 'w']] } }), [['open', 'a', 'w'], ['summary', 'w'], ['open', 'a', 'w'], ['resume', 'a', 'w']]],
  [world({ during: { shell: [['pause', 'w']] }, fails: ['suspend'] }), [['open', 'a', 'w']]],
  [world({ during: { shell: [['pause', 'w']], spawn: [['sql', 'a', 'ALTER TABLE workflows RENAME TO w']] } }), [['open', 'a', 'w']]],
  [world({ during: { shell: [['end', 'w']] } }), [['open', 'a', 'w'], ['summary', 'w']]],
  [world({ during: { shell: [['endProject', 'a']] } }), [['open', 'a', 'w'], ['summary', 'w']]],
  // It may read a project whose folder is gone by now.
  [world({ projects: [{ id: 'a' }, { id: 'b' }, { id: 'c', noFolder: true }], agents: { planner: { readable: true } } }, [workflow('w', { state: 'draft', brief: 'B', agent_read_project_ids: '["c","b"]' })]), [['readable', 'a', 'w'], ['open', 'a', 'w']]],
  [world({}, [workflow('w', { state: 'draft', brief: MIXED })]), [['open', 'a', 'w']]],
];

const lives: Array<[World, Call[]]> = [
  [
    world({ sessions: [running(), liveSession('other', 't')], sessionAgents: { live: 'planner' }, activity: { live: 'thinking' }, transcripts: { live: '/a/talk.jsonl' } }, [kept()]),
    [
      ['register'], ['summary', 'w'], ['requireIdle', 'w'], ['requireIdle', 'none'], ['activity', 'live', 'thinking'], ['tick', 1_000], ['activity', 'live', 'idle'], ['summary', 'w'], ['requireIdle', 'w'],
      ['activity', 'live', 'idle'], ['activity', 'other', 'idle'], ['emit', 'idle-timeout', 'live'], ['emit', 'idle-timeout', 'other'],
      ['pause', 'w'], ['pause', 'w'], ['summary', 'w'], ['pause', 'none'], ['resume', 'a', 'w'], ['resume', 'a', 'w'],
    ],
  ],
  // What its spend is recorded against.
  [world({ sessions: [running({ agentSessionId: null })], sessionAgents: { live: 'planner' }, fails: ['index'] }, [kept()]), [['register'], ['pause', 'w']]],
  [world({ sessions: [running({ agentSessionId: null })], sessionAgents: { live: 'planner' } }, [kept({ agent_session_id: null })]), [['register'], ['pause', 'w']]],
  [world({ projects: [{ id: 'a', at: 'closed' }], sessions: [running({ agentSessionId: null })], sessionAgents: { live: 'planner' } }), [['pause', 'w']]],
  [world({ projects: [{ id: 'a', at: 'shut' }], sessions: [running({ agentSessionId: null })], sessionAgents: { live: 'nobody' } }), [['pause', 'w']]],
  // A resume that found no conversation starts over.
  [
    world({ agents: { planner: { startFails: true } } }, [kept()]),
    [['register'], ['open', 'a', 'w'], ['exit', RESUMED, 1, false], ['summary', 'w'], ['exit', NEXT, 1, false], ['summary', 'w']],
  ],
  [world({ agents: { planner: { startFails: true } } }, [kept()]), [['register'], ['open', 'a', 'w'], ['emit', 'agent-absent', RESUMED], ['summary', 'w']]],
  [world({}, [kept()]), [['register'], ['open', 'a', 'w'], ['exit', RESUMED, 1, false], ['summary', 'w']]],
  [world({ agents: { planner: { startFails: true } } }, [kept()]), [['register'], ['open', 'a', 'w'], ['exit', RESUMED, 0, true], ['emit', 'session-removed', RESUMED], ['effort', RESUMED]]],
  [
    world({ agents: { planner: { startFails: true } } }, [kept()]),
    [['register'], ['open', 'a', 'w'], ['sql', 'a', 'ALTER TABLE workflows RENAME TO w'], ['exit', RESUMED, 1, false]],
  ],
  // An older session of the workflow runs again by the time the resume fails.
  [
    world({ agents: { planner: { startFails: true } }, sessions: [running({ id: 'older', status: 'exited' })] }, [kept()]),
    [['register'], ['open', 'a', 'w'], ['set', { status: { older: 'running' } }], ['exit', RESUMED, 1, false], ['summary', 'w']],
  ],
  // An id that is not for the workflow's row.
  [
    world({ projects: [{ id: 'a' }, { id: 'c', at: 'gone' }], sessions: [running(), liveSession('other', 't')] }, [kept({ agent_name: null })]),
    [
      ['register'], ['emit', 'agent-session-id', 'other', 't', 'a', 'said'], ['emit', 'agent-session-id', 'live', 'w', 'c', 'said'], ['emit', 'agent-session-id', 'live', 'w', 'a', 'said'],
      ['sql', 'a', 'DELETE FROM workflows'], ['emit', 'agent-session-id', 'live', 'w', 'a', 'said'], ['sql', 'a', 'DROP TABLE workflows'], ['emit', 'agent-session-id', 'live', 'w', 'a', 'said'],
    ],
  ],
  // Another project it may read.
  [
    world({ projects: [{ id: 'a' }, { id: 'b' }, { id: 'c' }], agents: { planner: { readable: true } } }, [kept()]),
    [
      ['register'], ['ask', 'a', 'w', 'b'], ['open', 'a', 'w'], ['ask', 'a', 'w', 'a'], ['ask', 'a', 'w', 'b'], ['ask', 'a', 'w', 'nowhere'], ['ask', 'a', 'w', 'c'], ['summary', 'w'],
    ],
  ],
  [
    world({ projects: [{ id: 'a' }, { id: 'b' }, { id: 'c', at: 'gone' }], agents: { planner: { readable: true } }, sessions: [running()], sessionAgents: { live: 'planner' }, activity: { live: 'thinking' } }, [kept()]),
    [['register'], ['ask', 'c', 'w', 'b'], ['ask', 'a', 'w', 'b'], ['activity', 'live', 'thinking'], ['activity', 'live', 'idle'], ['summary', 'w']],
  ],
  [
    world({ projects: [{ id: 'a' }, { id: 'b' }], agents: { planner: { readable: true } }, sessions: [running()], sessionAgents: { live: 'planner' }, fails: ['suspend'] }, [kept()]),
    [['register'], ['ask', 'a', 'w', 'b'], ['activity', 'live', 'idle']],
  ],
  [world({ projects: [{ id: 'a' }, { id: 'b' }], sessions: [running()], sessionAgents: { live: 'planner' } }, [kept()]), [['ask', 'a', 'w', 'b']]],
  [world({ projects: [{ id: 'a' }, { id: 'b' }], agents: { planner: { readable: true } }, sessions: [running()], sessionAgents: { live: 'planner' } }, [kept({ agent_session_id: null })]), [['ask', 'a', 'w', 'b']]],
  [
    world({ projects: [{ id: 'a' }, { id: 'b' }], agents: { planner: { readable: true } }, sessions: [running()], sessionAgents: { live: 'planner' }, during: { suspend: [['pause', 'w']] } }, [kept()]),
    [['ask', 'a', 'w', 'b'], ['summary', 'w']],
  ],
  // The move to another account.
  [
    world({
      sessions: [running()], sessionAgents: { live: 'planner' }, accounts: { planner: { id: 'first', kind: 'folder', env: { HOME_OF: '/x' } } }, projects: [{ id: 'a' }, { id: 'b' }],
      agents: { planner: { readable: true } }, activity: { live: 'thinking' },
    }, [kept()]),
    [['move', 'none', 'second', null, true], ['move', 'w', 'second', null, false], ['ask', 'a', 'w', 'b'], ['move', 'w', 'second', null, true], ['move', 'w', 'third', 'Go on.', true, 'You moved.']],
  ],
  [world({ sessions: [running()], sessionAgents: { live: 'planner' } }, [kept()]), [['move', 'w', 'second', 'Go on.', true]]],
  [world({ sessions: [running()], sessionAgents: { live: 'planner' } }, [kept({ agent_session_id: null })]), [['move', 'w', 'second', 'Go on.', true]]],
  [world({ sessions: [running()], sessionAgents: { live: 'planner' }, config: {} }, [kept()]), [['move', 'w', 'second', 'Go on.', true]]],
  [world({ sessions: [running()], sessionAgents: { live: 'planner' }, during: { suspend: [['pause', 'w']] } }, [kept()]), [['move', 'w', 'second', 'Go on.', true]]],
  [world({ sessions: [running()], sessionAgents: { live: 'planner' }, during: { shell: [['pause', 'w']] } }, [kept()]), [['move', 'w', 'second', 'Go on.', true]]],
  [world({ sessions: [running()], sessionAgents: { live: 'planner' }, agents: { planner: { typedResume: true } }, accounts: { planner: { id: 'first', kind: 'folder', env: {} } } }, [kept()]), [['move', 'w', 'second', 'Go on.', true], ['tick', 3_000]]],
  // The end of a project's agents.
  [
    world({ sessions: [running(), running({ id: 'older', status: 'exited' }), liveSession('far', 'v', { workflowId: 'v', projectId: 'b' }), liveSession('task', 't')], sessionAgents: { live: 'planner' }, folders: ['/a/.kangentic/sessions/w'] }, [kept()]),
    [['register'], ['endProject', 'a'], ['hasFolder', '/a/.kangentic/sessions/w'], ['endProject', 'none']],
  ],
  // It runs again with the project it was given, and then its row cannot be written. It is not started once more.
  [
    world({ projects: [{ id: 'a' }, { id: 'b' }], agents: { planner: { readable: true } }, sessions: [running()], sessionAgents: { live: 'planner' }, activity: { live: 'thinking' }, during: { spawn: [['sql', 'a', 'ALTER TABLE workflows RENAME TO w']] } }, [kept()]),
    [['register'], ['ask', 'a', 'w', 'b'], ['activity', 'live', 'idle'], ['sql', 'a', 'ALTER TABLE w RENAME TO workflows'], ['summary', 'w'], ['activity', id(15), 'thinking'], ['activity', id(15), 'idle'], ['summary', 'w']],
  ],
];

export default {
  'agent-told': scenarios(told, prompts),
  'workflow-view': scenarios(told, views),
  'agent-starts': { ...scenarios(runs, starts), platform: 'win32' },
  'agent-lives': { ...scenarios(runs, lives), platform: 'win32' },
};

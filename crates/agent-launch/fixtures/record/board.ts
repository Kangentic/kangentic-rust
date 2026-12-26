import { agentRegistry } from '../../../../src/main/agent/agent-registry';
import { applyProjectBoardPromptChange, readProjectPromptFiles, type PromptStoreHost } from '../../../../src/main/board-prompts/prompt-store';
import { interpolatePromptWithoutTask } from '../../../../src/main/board-prompts/prompt-template';
import { resolveSavedPromptMessage } from '../../../../src/main/board-prompts/send-board-prompt';
import {
  readPlannedPlanStepIds, readPlannedTaskPlan, readPlannedTaskPlanApproval, readTaskPlan, readTaskPlanApproval, readTaskPlanStepIds, type PlannedPlanSource,
} from '../../../../src/main/plan-approval/workflow-plan-approval';
import { type BoardPromptChange, type BoardPromptInput } from '../../../../src/shared/board/board-prompts';
import { englishText } from '../../../../src/shared/i18n/english';
import type { BoardProfile, PlanApproval, Project, Swimlane, Task } from '../../../../src/shared/types';
import { task } from '../../../shared-domain/fixtures/record/task';

const column = (id: string, position: number, more: Partial<Swimlane> = {}): Swimlane => ({
  id, name: `Column ${id}`, description: null, role: null, position, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: true, auto_command: null, auto_command_mode: 'immediate',
  first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null, handoff_context: false,
  session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: '2026-08-01T00:00:00.000Z', ...more,
});
const project = (default_agent: string): Project => ({
  id: 'home', name: 'kangentic', path: '/mock/home', github_url: null, default_agent, default_model: null, default_effort: null, group_id: null, position: 0, last_opened: '2026-08-01T00:00:00.000Z', created_at: '2026-08-01T00:00:00.000Z',
});
const todo = column('todo', 0, { role: 'todo' });
const done = column('done', 9, { role: 'done' });
const plan = column('plan', 1, { permission_mode: 'plan' });
const automatic = column('plan', 1, { permission_mode: 'plan', plan_approval: 'automatic' });
const board = [todo, automatic, column('work', 2), column('review', 3), done];
const manual = [todo, plan, column('work', 2), column('review', 3), done];
const twice = [todo, automatic, column('work', 2), column('design', 3, { permission_mode: 'plan', agent_override: 'writer' }), column('review', 4), done];
const placed = (swimlane_id: string, more: Partial<Task> = {}): Task => task({ swimlane_id, workflow_id: 'w1', ...more });
const profile = (columns: BoardProfile['columns']): BoardProfile => ({ id: 'cheap', name: 'Cheap', columns });

interface PlanInput {
  lanes: Swimlane[];
  task: Task;
  legacy: PlanApproval | null;
  project: Project | null;
  profiles: BoardProfile[];
}
const input = (lanes: Swimlane[], changed: Task, more: Partial<PlanInput> = {}): PlanInput => ({ lanes, task: changed, legacy: null, project: project('planner'), profiles: [], ...more });
const inputs: PlanInput[] = [
  ...['todo', 'plan', 'work', 'review', 'done', 'gone'].flatMap((lane) => [board, manual, twice].map((lanes) => input(lanes, placed(lane)))),
  input(twice, placed('review', { archived_at: '2026-08-01T00:00:00.000Z' })),
  ...(['automatic', 'manual'] as PlanApproval[]).flatMap((value) => [board, manual, twice].flatMap((lanes) => [
    input(lanes, placed('todo', { plan_approval: value })),
    input(lanes, placed('todo'), { legacy: value }),
    input(lanes, placed('todo', { plan_approval: value }), { legacy: value === 'manual' ? 'automatic' : 'manual' }),
  ])),
  input(board, placed('todo', { skipped_swimlane_ids: ['plan'] })),
  input(twice, placed('work', { route_start_swimlane_id: 'work' })),
  input(twice, placed('work', { route_last_swimlane_id: 'work' })),
  input([todo, column('work', 2), done], placed('work')),
  input([], placed('todo')),
  ...['planner', 'writer', 'claude', ''].flatMap((agent) => [
    input(board, placed('todo', { agent_override: agent })),
    input(board, placed('todo', { agent }), { project: project('writer') }),
    input(board, placed('todo'), { project: project(agent) }),
  ]),
  input(board, placed('todo'), { project: null }),
  input(board, placed('todo', { profile_id: 'cheap' }), { profiles: [profile({ plan: { permissionMode: 'acceptEdits' }, review: { permissionMode: 'plan', agentOverride: 'writer' } })] }),
  input(twice, placed('todo', { profile_id: 'cheap' }), { profiles: [profile({ design: { agentOverride: null } })] }),
  input(board, placed('todo', { profile_id: 'other' }), { profiles: [profile({ plan: { permissionMode: null } })] }),
];

const agents: Record<string, unknown> = {
  planner: { displayName: 'Planner', supportsPlanAutoApproval: true },
  writer: { displayName: 'Writer' },
};
/** Reads the plan of one task, as one that has started and as one that is planned. */
const readPlans = ({ lanes, task: read, legacy, project: home, profiles }: PlanInput) => {
  const { get } = agentRegistry;
  agentRegistry.get = (name) => agents[name] as never;
  const context = { projectRepo: { getById: (id: string) => (id === 'home' ? home ?? undefined : undefined) }, boardConfigManager: { getBoardProfiles: () => profiles } } as never;
  const planned: PlannedPlanSource = { ...read, key: 'api', project_id: null };
  try {
    const started = readTaskPlan(context, 'home', read, legacy, lanes);
    const before = readPlannedTaskPlan(context, 'home', planned, legacy, lanes);
    return {
      started: [readTaskPlanApproval(context, 'home', read, legacy, lanes), started.planApproval, [...started.planSteps], [...readTaskPlanStepIds(context, 'home', read, lanes)]],
      planned: [readPlannedTaskPlanApproval(context, 'home', planned, legacy, lanes), before.planApproval, [...before.planSteps], [...readPlannedPlanStepIds(context, 'home', planned, lanes)]],
      elsewhere: readPlannedTaskPlanApproval(context, 'home', { ...planned, project_id: 'gone' }, legacy, lanes),
    };
  } finally {
    agentRegistry.get = get;
  }
};

const prompt = (id: string): BoardPromptInput => ({ id, name: `Prompt ${id}`, body: `Body ${id}`, icon: 'layers' });
const entry = (id: string) => ({ id, name: `Prompt ${id}`, icon: 'layers', message: `Body ${id}` });
type Files = { team: unknown[]; local?: unknown[]; settings?: Record<string, unknown> };
const store = (files: Files, writes: unknown[] = [], refused: string | null = null): PromptStoreHost => ({
  boardConfigManager: {
    getPromptEntriesForPath: () => ({ team: files.team, local: files.local }),
    setPrompts: (entries, target, projectPath) => {
      writes.push([target, entries, projectPath]);
      if (target === refused) throw new Error(`${target} file unreadable`);
    },
  },
  configManager: {
    loadProjectOverrides: () => files.settings ?? null,
    saveProjectOverrides: (projectPath, settings) => { writes.push(['settings', settings, projectPath]); return true; },
  },
  mainWindow: null,
});
/** Every entry with its keys in the one order the port writes, as in shared-content's recordings. The original's depends on the change. */
const inOrder = (entries: BoardPromptEntry[]): unknown[] => entries.map((saved) => {
  if (isStarterEntry(saved)) return saved;
  const { id, name, message, icon } = saved;
  return { id, name, message, ...(icon === undefined ? {} : { icon }) };
});
/** What an earlier version kept in the project's settings. */
const older = { theme: 'ember', boardPrompts: { custom: [{ id: 'one', name: 'One', body: 'First', icon: 'rocket' }, { id: 'two', name: 'Two', body: 'Second', icon: 'layers' }], builtIn: { name: 'Plan work' }, order: ['two', 'built-in-plan-workflow', 'one'] }, git: {} };
const nothing = { boardPrompts: { custom: [] }, theme: 'ember' };
const changes: [Files, BoardPromptChange, string | null][] = [
  [{ team: [entry('daily')], settings: older }, { kind: 'create', prompt: prompt('new'), scope: 'team' }, null],
  [{ team: [], settings: older }, { kind: 'create', prompt: prompt('new'), scope: 'personal' }, null],
  [{ team: [], settings: older }, { kind: 'delete', id: 'two' }, null],
  [{ team: [], settings: older }, { kind: 'update', prompt: { id: 'one', name: 'One', body: 'First', icon: 'rocket' }, scope: 'team' }, null],
  [{ team: [], settings: older }, { kind: 'update', prompt: { id: 'one', name: 'One', body: 'First', icon: 'rocket' }, scope: 'personal' }, null],
  [{ team: [], settings: older }, { kind: 'create', prompt: { ...prompt('new'), name: 'Two' }, scope: 'team' }, null],
  [{ team: [], settings: older }, { kind: 'create', prompt: prompt('new'), scope: 'team' }, 'local'],
  [{ team: [], local: [], settings: older }, { kind: 'create', prompt: prompt('new'), scope: 'personal' }, null],
  [{ team: [], settings: nothing }, { kind: 'create', prompt: prompt('new'), scope: 'personal' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'update', prompt: prompt('daily'), scope: 'personal' }, null],
  [{ team: [entry('daily'), entry('other')], local: [entry('mine')] }, { kind: 'update', prompt: prompt('mine'), scope: 'team' }, null],
  [{ team: [], local: [] }, { kind: 'create', prompt: prompt('new'), scope: 'team' }, null],
  [{ team: [] }, { kind: 'create', prompt: prompt('new'), scope: 'personal' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'delete', id: 'daily' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'delete', id: 'missing' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'update', prompt: prompt('daily'), scope: 'team' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'create', prompt: { ...prompt('new'), name: 'Prompt daily' }, scope: 'team' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'create', prompt: { ...prompt('new'), name: ' ' }, scope: 'team' }, null],
  [{ team: [entry('daily'), 7, { name: 'No id' }], local: [] }, { kind: 'create', prompt: prompt('new'), scope: 'personal' }, null],
  [{ team: [entry('daily')], local: [] }, { kind: 'update', prompt: prompt('daily'), scope: 'personal' }, 'team'],
  [{ team: [entry('daily')], local: [] }, { kind: 'update', prompt: prompt('daily'), scope: 'personal' }, 'local'],
];

const library: Files = {
  team: [entry('review'), { id: 'lines', name: 'Lines', message: 'One\r\nTwo\rThree\n\r\n' }, { id: 'titled', name: 'Titled', message: 'Look at {{title}} now. [{{nope}}]' }, { starter: 'review-board', message: 'Own review text' }],
  local: [{ id: 'mine', name: 'Mine', message: 'Personal text' }],
};
const picked: [Files, unknown][] = [
  ...[undefined, null, '', 'gone', 'review', 'lines', 'titled', 'mine', 'starter:review-board', 'review-board'].map((id): [Files, unknown] => [library, id]),
  ...['starter:review-board', 'starter:suggest-prompts'].map((id): [Files, unknown] => [{ team: [] }, id]),
];

export default {
  'read-task-plans': { call: readPlans, inputs: inputs.map((plans) => [plans]) },
  'read-project-prompt-files': {
    call: (files: Files) => {
      const { team, local } = readProjectPromptFiles(store(files), '/mock/project').files;
      return { team: inOrder(team), local: inOrder(local) };
    },
    inputs: [[library], [{ team: [], settings: older }], [{ team: [], local: [], settings: older }], [{ team: [], settings: nothing }], [{ team: [] }], [{ team: [7, null, {}, entry('a'), entry('a')], local: ['x'] }]],
  },
  'apply-project-board-prompt-change': {
    call: (files: Files, change: BoardPromptChange, refused: string | null) => {
      const writes: unknown[] = [];
      try {
        const result = applyProjectBoardPromptChange(store(files, writes, refused), '/mock/project', change, englishText);
        return { result, writes };
      } catch (error) {
        return { failed: (error as Error).message, writes };
      }
    },
    inputs: changes,
  },
  'resolve-saved-prompt-message': { call: (files: Files, promptId: unknown) => resolveSavedPromptMessage(store(files) as never, '/mock/project', promptId), inputs: picked },
  'interpolate-prompt-without-task': { call: interpolatePromptWithoutTask, inputs: [[''], ['Look at {{title}} on {{branchName}}.'], ['{{nope}}\n\n{{task_xml}}\nGo'], ['Plain { text }']] },
};

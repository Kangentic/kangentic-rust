// The workflows of the recorded world. What the original does with them is recorded for `kangentic-workflows`.
import { WorkflowRepository } from '../../../../../../../../src/main/db/repositories/workflow-repository';
import { projectDbs } from '../../../../../../../../src/main/db/database';
import { WorkflowRequestError } from '../../../../../../../../src/main/workflows/workflow-requests';
export { WorkflowRequestError };

type End = string | { task: string; project?: string | null };
type Values = Record<string, unknown>;
interface Planned extends Values { skip?: string[] | null; wait?: string[] | null; labels?: string[] | null; waitsFor?: End[] | null }
/** The calls of the world that is recorded now. */
const calls = new Proxy({} as typeof globalThis.recordedCalls, { get: (_target, name) => (globalThis.recordedCalls as unknown as Values)[name as string] });

/** What a call leaves out is `null`, and a list it leaves out is empty: the original takes them for the same. */
const planned = ({ key, title, description, project, existingTask, routeStart, routeLast, skip, wait, labels, priority, baseBranch, useWorktree, runMode, profile, agentOverride, modelOverride, effortOverride, permissionMode, planApproval, boardId }: Planned) => ({
  key, title, description, project, existingTask: existingTask ?? null, routeStart, routeLast, skip: skip ?? [], wait: wait ?? [], labels: labels ?? [], priority: priority ?? null, baseBranch, useWorktree, runMode, profile, agentOverride, modelOverride, effortOverride, permissionMode, planApproval, boardId,
});
const plan = ({ title, tasks, links, revision }: { title: string | null; tasks: Planned[]; links: unknown[]; revision: number | null }) => ({ title, tasks: tasks.map(planned), links, revision });
const end = (selector: End) => (typeof selector === 'string' ? [selector, null] : [selector.task, selector.project ?? null]);
const ends = ({ blocker, blockerProject, blocked, blockedProject }: Values) => [[blocker, blockerProject], [blocked, blockedProject]];

export const resolveWorkflow = (home: string, selector: string) => {
  const repository = new WorkflowRepository(projectDbs.get(home) as never);
  const byId = repository.getById(selector.trim());
  if (byId) return byId;
  const matches = repository.listAll().filter((workflow) => workflowTitleKey(workflow.title) === workflowTitleKey(selector));
  if (matches.length === 1) return matches[0];
  throw new WorkflowRequestError(matches.length > 1 ? `More than one workflow is named "${selector}". Use its id.` : `No workflow "${selector}" in this project. List them with kangentic_list_workflows.`);
};
export const workflowTitleKey = (title: string) => title.trim().toLowerCase();
export const readWorkflow = (_context: unknown, home: string, workflowId: string) => {
  calls.flow('read');
  return { workflow: calls.workflowNow(workflowId), homeProjectId: home, tasks: globalThis.recordedWorld.flow?.tasks?.[workflowId] ?? [], hiddenBoards: [] };
};
/** A name that is blank is the project itself, and nobody is asked. */
export const resolveProjectId = (_context: unknown, home: string, selector: string | null) => (selector?.trim() ? calls.flow('project', home, selector) ?? 'a' : home);
export const checkPlannedModels = async (_context: unknown, home: string, tasks: Planned[]) => { calls.flow('check-models', home, tasks.map(planned)); };
export const checkPlannedModel = async (_context: unknown, home: string, task: Planned, label: string) => { calls.flow('check-model', home, planned(task), label); };
export const savePlan = (_context: unknown, home: string, workflowId: string, input: never) => calls.workflowNow(workflowId, calls.flow('save', home, workflowId, plan(input)));
export const createWorkflowWithPlan = (_context: unknown, home: string, { brief }: { brief: string | null }, input: never) => calls.workflowNow('w1', calls.flow('create', home, brief, plan(input)));
export const planStart = (_context: unknown, home: string, workflowId: string) => ({ resets: calls.flow('resets', home, workflowId) ?? [] });
export const startWorkflow = async (_context: unknown, home: string, workflowId: string, { resetTaskIds }: { resetTaskIds: string[] }) => {
  const started = calls.flow('start', home, workflowId, resetTaskIds) as Values;
  return { workflow: calls.workflowNow(workflowId), linkCount: 0, supersededSource: null, countedFinished: [], ...started };
};
export const pauseWorkflow = async (_context: unknown, home: string, workflowId: string, source: string, { callerSessionId }: { callerSessionId: string | null }) => {
  const paused = calls.flow('pause', home, workflowId, source, callerSessionId) as Values;
  return { workflow: calls.workflowNow(workflowId), callerPausesAfterTurn: false, paused: 0, notLive: 0, failed: [], ...paused };
};
export const resumeWorkflow = async (_context: unknown, home: string, workflowId: string, source: string) => {
  const resumed = calls.flow('resume', home, workflowId, source) as Values;
  return { workflow: calls.workflowNow(workflowId), resumed: 0, started: 0, alreadyRunning: 0, failed: [], ...resumed };
};
export const renameWorkflow = (_context: unknown, home: string, workflowId: string, title: string) => calls.workflowNow(workflowId, { title, ...(calls.flow('rename', home, workflowId, title) as Values) });
export const addWorkflowTask = (_context: unknown, home: string, workflowId: string, input: Planned) => {
  calls.flow('add', home, workflowId, planned(input), (input.waitsFor ?? []).map(end));
  return calls.taskNow('t1');
};
export const linkTasks = (_context: unknown, home: string, workflowId: string, input: Values) => ({ joined: ((calls.flow('link', home, workflowId, ends(input)) ?? []) as string[]).map(calls.taskNow) });
export const unlinkTasks = (_context: unknown, home: string, workflowId: string, input: Values) => calls.flow('unlink', home, workflowId, ends(input)) ?? false;
export const setTaskRoute = (_context: unknown, home: string, workflowId: string, { task, project, routeStart, routeLast, skip, wait }: Values) => {
  // A part that is left out stays as it is, and one that is `null` is cleared.
  const given = (value: unknown) => (value === undefined ? 'kept' : [value]);
  calls.flow('route', home, workflowId, [task, project], given(routeStart), given(routeLast), given(skip), given(wait));
  return calls.taskNow('t1');
};
export const removeFromWorkflow = (_context: unknown, home: string, workflowId: string, selector: { task: string; project: string | null }) => ({ task: calls.taskNow('t1'), freed: [], stillWaiting: [], ...(calls.flow('remove', home, workflowId, end(selector)) as Values) });
export const resolveSendBack = (_context: unknown, home: string, workflowId: string, selector: { task: string; project: string | null }) => {
  calls.flow('send-back-check', home, workflowId, end(selector));
  return { projectId: 'b', task: calls.taskNow('t1'), todo: { name: 'Inbox' } };
};
export const sendWorkflowTaskToTodo = async (_context: unknown, home: string, workflowId: string, selector: { task: string; project: string | null }) => ({ task: calls.taskNow('t1'), waitsFor: calls.flow('send-back', home, workflowId, end(selector)) ?? [] });
export const deleteWorkflow = (_context: unknown, home: string, workflowId: string) => ({ released: calls.flow('delete', home, workflowId) ?? [], workflow: calls.workflowNow(workflowId) });
export const deleteNeverStartedTasks = async (_context: unknown, released: Array<{ taskId: string }>) => ({ deleted: [], kept: [], failed: [], ...(calls.flow('delete-never-started', released.map(({ taskId }) => taskId)) as Values) });

// Other modules name these as they load, and no command that is recorded asks for one.
export const [requireWorkflow, safeLanes, setTaskPlanApproval, workflowTasks, stallReader, createWorkflow, parseRunSettingsInput, runSettingsOf, MAX_WORKFLOW_TASKS] = [] as undefined[];

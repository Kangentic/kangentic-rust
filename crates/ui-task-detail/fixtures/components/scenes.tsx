// First: some originals read `window` while they load.
import '../../../ui-hooks/fixtures/record/page';
import { mount } from '../../../ui-hooks/fixtures/record/hooks';
import { lane, task } from '../record/small';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useBranchConfig } from '../../../../src/renderer/components/dialogs/task-detail/useBranchConfig';
import type { Task } from '../../../../src/shared/types';

// What the Branch row of a task's form is asked with.

interface Config { worktreesEnabled?: boolean; defaultBaseBranch?: string; agentExecution?: Record<string, { mode: string; workingDirectory: string | null }> }
interface Host { projectId?: string; projectPath?: string; defaultAgent?: string | null; config?: Config; laneAgent?: string | null }
type Row = [task: Partial<Task>, title: string, isInTodo: boolean, isEditing: boolean, host: Host];

/** The task and the host whole, so that the test makes up neither. */
const whole = ([change, title, isInTodo, isEditing, { config, laneAgent = null, ...host }]: Row) => [task(change), title, isInTodo, isEditing, {
  projectId: 'p1', projectPath: '/mock/project', defaultAgent: null, ...host,
  swimlanes: [lane('todo', 0), lane('executing', 1, { agent_override: laneAgent })],
  config: { labelColors: {}, worktreesEnabled: true, defaultBaseBranch: 'main', agentExecution: {}, browserEnabled: true, ...config },
}] as const;

function branchConfig(...[of, title, isInTodo, isEditing, host]: ReturnType<typeof whole>) {
  const value = host as unknown as TaskDetailHostValue;
  // `useContext` of `mount` reads the value where React keeps it.
  const { type } = TaskDetailHostProvider({ value, children: null }) as unknown as { type: { _currentValue: unknown } };
  type._currentValue = value;
  const row = mount(() => useBranchConfig(of, title, isInTodo, isEditing), undefined);
  const { asked, offersWorktreePastTodo, resetToTask } = row.result() as unknown as { asked: object; offersWorktreePastTodo: boolean; resetToTask: () => object };
  row.unmount();
  return { asked, offersWorktreePastTodo, resetsTo: resetToTask() };
}

const remote = (...agents: string[]) => ({ agentExecution: Object.fromEntries(agents.map((agent) => [agent, { mode: 'remote', workingDirectory: '/srv' }])) });
const rows: Row[] = [
  [{}, 'Fix the login', true, false, {}],
  [{ base_branch: 'develop', branch_name: 'fix-login', use_worktree: 1 }, '', true, true, {}],
  [{ base_branch: '', branch_name: '', use_worktree: 0 }, 'Fix', true, false, { config: { defaultBaseBranch: 'trunk' } }],
  // Past To Do the folder counts only in the form, and only while a worktree is on offer.
  [{}, 'Fix', false, false, {}], [{}, 'Fix', false, true, {}], [{ worktree_path: '/mock/worktree' }, 'Fix', false, true, {}], [{ worktree_path: '' }, 'Fix', false, true, {}],
  [{}, 'Fix', false, true, { config: { worktreesEnabled: false } }],
  [{}, 'Fix', true, false, { projectId: '', projectPath: '' }],
  // Whose folder it is follows the agent: the task's, the column's, the project's, or the app's own.
  [{ agent_override: 'codex' }, 'Fix', true, false, { config: remote('codex'), laneAgent: 'gemini', defaultAgent: 'droid' }],
  [{ agent_override: 'codex' }, 'Fix', true, false, { config: remote('gemini', 'droid', 'claude'), laneAgent: 'gemini', defaultAgent: 'droid' }],
  [{}, 'Fix', true, false, { config: remote('gemini'), laneAgent: 'gemini', defaultAgent: 'droid' }], [{}, 'Fix', true, false, { config: remote('droid'), defaultAgent: 'droid' }],
  [{}, 'Fix', true, false, { config: remote('claude') }], [{ swimlane_id: 'gone' }, 'Fix', true, false, { config: remote('gemini'), laneAgent: 'gemini' }],
  [{}, 'Fix', true, false, { config: { agentExecution: { claude: { mode: 'local', workingDirectory: null } } } }],
];

export default {
  'branch-config': { call: branchConfig, inputs: rows.map((row) => [...whole(row)]) },
};

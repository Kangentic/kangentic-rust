// The parts of the page that answer from what they are given: a planned card, the track on the board, tips and finds.
import { createElement } from 'react';
import { drawn } from '../../../../../../scripts/port-record-page';
import { pieces } from '../../../dialogs/forms/fixtures/record/pieces';
import { useUpdateStateTip } from '../../../../../../src/renderer/components/updates/update-state';
import { plannedAsTask } from '../../../../../../src/renderer/components/workflows/WorkflowCanvasCard';
import { matchesFind } from '../../../../../../src/renderer/components/workflows/WorkflowInspector';
import { WorkflowStepTrack } from '../../../../../../src/renderer/components/workflows/WorkflowStrip';
import { currentWorkflowOrigin } from '../../../../../../src/renderer/components/workflows/workflow-origin';
import { useMonitorStore } from '../../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import type { Project, UpdatePhase, UpdateStatus, WorkflowBoardEnds, WorkflowDraftTask, WorkflowRouteStep, WorkflowTaskPlace, WorkflowViewTask } from '../../../../../../src/shared/types';
import { step, viewTask } from './data';

const planned: WorkflowDraftTask = {
  key: 'a', title: 'The title of the plan', description: 'What to do\nin two lines', project_id: 'q', existing_task_id: 'task-9', route_start_swimlane_id: 'planning',
  route_last_swimlane_id: 'merge', skipped_swimlane_ids: ['review'], wait_swimlane_ids: ['merge', 'executing'], labels: ['ui', 'later'], priority: 3, canvas_x: 1.5, canvas_y: -2,
  plan_approval: 'automatic', base_branch: 'develop', use_worktree: 1, run_mode: 'column_settings', profile_id: 'profile-1', agent_override: 'codex', model_override: 'a-model',
  effort_override: 'high', permission_mode: 'plan',
};

const ends: WorkflowBoardEnds = { todo: { swimlaneId: 'todo', name: 'To Do', color: null, icon: null }, done: { swimlaneId: 'done', name: 'Done', color: '#10b981', icon: 'flag' } };
const route: WorkflowRouteStep[] = [step('Planning', 'done'), step('Skip', 'skipped'), step('Executing', 'current', { icon: 'play' }), step('No color', 'ahead', { color: null }), step('Merge', 'ahead')];
const places: WorkflowTaskPlace[] = ['planned', 'todo', 'working', 'done'];

const phases: UpdatePhase[] = ['idle', 'checking', 'downloading', 'ready', 'waiting', 'blocked', 'up-to-date'];
const Tip = ({ status }: { status: UpdateStatus }) => useUpdateStateTip(status);

const flags = [false, true];

export const parts = {
  'planned-as-task': { call: plannedAsTask, inputs: [viewTask('a', null, 'planned', { planned, canvasX: 12.5, canvasY: 40 }), viewTask('b', null, 'planned')].map((task): [WorkflowViewTask] => [task]) },
  'step-track-bar': {
    call: (steps: WorkflowRouteStep[], of: WorkflowBoardEnds | null, place: WorkflowTaskPlace) => pieces(drawn(createElement(WorkflowStepTrack, { steps, ends: of, place, currentStep: 'bar' }))),
    inputs: places.flatMap((place) => [null, ends].flatMap((of) => [[], route].map((steps): [WorkflowRouteStep[], WorkflowBoardEnds | null, WorkflowTaskPlace] => [steps, of, place]))),
  },
  'update-state-tip': {
    call: (status: UpdateStatus) => pieces(drawn(createElement(Tip, { status }))).join(''),
    inputs: phases.flatMap((phase) => [{}, { version: '0.75.0' }].flatMap((version) => flags.map((supported): [UpdateStatus] => [{ phase, ...version, passwordRequired: false, supported }]))),
  },
  'workflow-origin': {
    call: (pageOpen: boolean, monitorOpen: boolean, monitorOut: boolean, project: string | null) => {
      useWorkflowsPageStore.setState({ pageOpen });
      useMonitorStore.setState({ monitorOpen });
      usePopOutStore.setState({ openInstanceKeys: monitorOut ? { monitor: true } : {} });
      useProjectStore.setState({ currentProject: project === null ? null : { id: project } as Project });
      return currentWorkflowOrigin();
    },
    inputs: flags.flatMap((page) => flags.flatMap((monitor) => flags.flatMap((out) => [null, 'home'].map((project): [boolean, boolean, boolean, string | null] => [page, monitor, out, project])))),
  },
  'matches-find': {
    call: matchesFind,
    inputs: ['', '  ', '#', '##4', '#4', '41', '#41', '412', '1', '0', '#0', ' COST ', 'per  task', '\ufeffcost', '\u0085cost', 'caf\u00c9', '# 41'].flatMap((query) => (
      [['Cost roll-up per task', 41], ['Caf\u00e9 #4', null], ['', 0], ['Issue #', 7]] as [string, number | null][]).map(([title, number]): [string, string, number | null] => [query, title, number])),
  },
};

// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import type { Project, ProjectGroup } from '../../../../../../../src/shared/types';
import { projectCycleOrder } from '../../../../../../../src/renderer/utils/cycle-targets';
import { openingBoardId } from '../../../../../../../src/renderer/components/dialogs/workflow-task-form';
import {
  closing, moved, newTask, offeredInputs, openingInputs, plannedTaskInputs, submitted, taskBoardClosingInputs, taskBoardInputs, taskBoardMovedInputs,
  taskBoardSubmittedInputs,
} from '../record/new-task';

export default {
  // A planned task also picks a board since, in a project that has several.
  'planned-task': { call: newTask, inputs: [...plannedTaskInputs, ...taskBoardInputs] },
  'planned-task-closing': { call: closing, inputs: taskBoardClosingInputs },
  'planned-task-submitted': { call: submitted, inputs: taskBoardSubmittedInputs },
  'planned-task-moved': { call: moved, inputs: taskBoardMovedInputs },
  'opening-board': { call: openingBoardId, inputs: openingInputs },
  // The form takes its projects from here since, so they stand as the sidebar lists them: the ones in no group first.
  'new-task-projects': { call: (projects: Project[], groups: ProjectGroup[]) => projectCycleOrder(projects, groups).map((project) => project.id), inputs: offeredInputs },
};

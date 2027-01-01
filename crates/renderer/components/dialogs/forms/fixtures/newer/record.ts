// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import type { Project, ProjectGroup } from '../../../../../../../src/shared/types';
import { projectCycleOrder } from '../../../../../../../src/renderer/utils/cycle-targets';
import { offeredInputs } from '../record/new-task';

export default {
  // The form takes its projects from here since, so they stand as the sidebar lists them: the ones in no group first.
  'new-task-projects': { call: (projects: Project[], groups: ProjectGroup[]) => projectCycleOrder(projects, groups).map((project) => project.id), inputs: offeredInputs },
};

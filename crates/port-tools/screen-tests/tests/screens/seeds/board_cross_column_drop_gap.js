window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const planningPositions = ${PLANNING_POSITIONS};
  state.projects.push({
    id: 'proj-drop-gap', name: 'Drop Gap Test', path: '/mock/drop-gap-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });

  // Four columns, so that Done is on the screen beside Planning. None starts an agent, whose terminal would move the board.
  const laneIds = {};
  state.DEFAULT_SWIMLANES
    .filter((lane) => ['To Do', 'Planning', 'Executing', 'Done'].includes(lane.name))
    .forEach((lane, position) => {
      laneIds[lane.name] = 'lane-' + position;
      state.swimlanes.push({ ...lane, id: laneIds[lane.name], position, created_at: now, auto_spawn: false });
    });

  // Planning's cards need two lines for it, so they are taller than the card that is dragged over them.
  const long = 'A description long enough to wrap onto a second line of a board card, '
    + 'so this card stands taller than the one dragged over it.';
  const task = (id, title, lane, number, position, archivedAt) => ({
    id, display_id: number, title, description: lane === 'Planning' ? long : 'Short note',
    swimlane_id: laneIds[lane], position, agent: null, session_id: null, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, base_branch: null, archived_at: archivedAt, created_at: now, updated_at: now,
  });
  ['Zero', 'One', 'Two'].forEach((name, index) => {
    state.tasks.push(task('task-planning-' + index, 'Planning ' + name, 'Planning', index + 1, planningPositions[index], null));
  });
  state.tasks.push(task('task-todo-other', 'Todo Other', 'To Do', 2, 1, null));
  // Behind Planning's cards in the list, which would decide between two cards of one position.
  state.tasks.push(task('task-mover', 'Mover', 'To Do', 1, 0, null));
  state.archivedTasks.push(task('task-archived', 'Restored Card', 'Done', 1, 0, now));

  // Without a session the card stands still. So it can be dragged, and only To Do refuses it while the workflow runs.
  if (${IS_IN_WORKFLOW}) {
    window.__mockWorkflows = [{
      workflow: { id: 'wf-drop-gap', title: 'Drop Gap Plan', state: 'running', color_slot: 5, agent_name: 'claude' },
    }];
    Object.assign(state.tasks.find((one) => one.id === 'task-planning-0'), {
      workflow_id: 'wf-drop-gap', workflow_project_id: 'proj-drop-gap', labels: [], priority: 0, attachment_count: 0,
      route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [],
    });
  }
  return { currentProjectId: 'proj-drop-gap' };
});

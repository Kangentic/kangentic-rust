
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();

      state.projects.push({
        id: '${PROJECT_ID}',
        name: 'Free Move Test ${RUN_ID}',
        path: '/mock/free-move-${RUN_ID}',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });

      var todoLaneId = null;
      state.DEFAULT_SWIMLANES.forEach(function (template, index) {
        var laneId = 'lane-fm-' + template.name.toLowerCase().replace(/\s+/g, '-') + '-${RUN_ID}';
        if (template.name === 'To Do') todoLaneId = laneId;
        state.swimlanes.push(Object.assign({}, template, {
          id: laneId,
          position: index,
          created_at: ts,
        }));
      });

      [
        { id: '${DRAGGED_TASK_ID}', title: 'Dragged Window ${RUN_ID}', position: 0 },
        { id: '${TARGET_TASK_ID}', title: 'Target Window ${RUN_ID}', position: 1 },
      ].forEach(function (task) {
        state.tasks.push({
          id: task.id,
          title: task.title,
          description: 'Free-move budget fixture',
          swimlane_id: todoLaneId,
          position: task.position,
          agent: 'claude',
          session_id: null,
          worktree_path: null,
          branch_name: null,
          pr_number: null,
          pr_url: null,
          base_branch: null,
          labels: [],
          priority: 0,
          archived_at: null,
          created_at: ts,
          updated_at: ts,
        });
      });

      return { currentProjectId: '${PROJECT_ID}' };
    });
  
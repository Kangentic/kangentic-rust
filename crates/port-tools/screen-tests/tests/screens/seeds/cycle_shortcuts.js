
  window.__mockPreConfigure(function (state) {
    var ts = new Date().toISOString();
    [['${PROJECT_A}', 'Cycle A'], ['${PROJECT_B}', 'Cycle B'], ['${PROJECT_C}', 'Cycle C']].forEach(function (entry, index) {
      state.projects.push({
        id: entry[0],
        name: entry[1] + ' ${RUN_ID}',
        path: '/mock/' + entry[0],
        github_url: null,
        default_agent: 'claude',
        default_model: null,
        default_effort: null,
        group_id: null,
        position: index,
        last_opened: ts,
        created_at: ts,
      });
    });

    var executingLaneId = null;
    state.DEFAULT_SWIMLANES.forEach(function (template, index) {
      var laneId = 'lane-cycle-${RUN_ID}-' + index;
      if (template.name === 'Executing') executingLaneId = laneId;
      state.swimlanes.push(Object.assign({}, template, { id: laneId, position: index, created_at: ts }));
    });

    function addAgent(projectId, taskId, sessionId, title, position) {
      state.sessions.push({
        id: sessionId, taskId: taskId, projectId: projectId, pid: 7300 + position,
        status: 'running', shell: 'bash', cwd: '/mock/' + projectId,
        startedAt: ts, exitCode: null, resuming: false, transient: false,
      });
      state.tasks.push({
        id: taskId, display_id: position + 1, title: title, description: '',
        swimlane_id: executingLaneId, position: position, agent: 'claude',
        session_id: sessionId, worktree_path: null, branch_name: null,
        pr_number: null, pr_url: null, base_branch: null, archived_at: null,
        created_at: ts, updated_at: ts,
      });
    }

    function addCommandTerminal(projectId, sessionId) {
      state.sessions.push({
        id: sessionId, taskId: sessionId, projectId: projectId, pid: null,
        status: 'running', shell: '/bin/bash', cwd: '/mock/' + projectId,
        startedAt: ts, exitCode: null, resuming: false, transient: true,
        commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main',
        commandTerminalLabel: null, isolatedSwimlaneId: null, agentSessionId: null,
      });
    }

    addAgent('${PROJECT_A}', '${TASK_A1}', '${SESSION_A1}', 'Cycle A1 ${RUN_ID}', 0);
    addAgent('${PROJECT_A}', '${TASK_A2}', '${SESSION_A2}', 'Cycle A2 ${RUN_ID}', 1);
    addAgent('${PROJECT_B}', '${TASK_B1}', '${SESSION_B1}', 'Cycle B1 ${RUN_ID}', 2);
    addCommandTerminal('${PROJECT_A}', '${SESSION_COMMAND_A}');
    addCommandTerminal('${PROJECT_C}', '${SESSION_COMMAND_C}');

    // A1 is the one idle agent, so the panel starts on it.
    state.activityCache['${SESSION_A1}'] = 'idle';
    state.activityCache['${SESSION_A2}'] = 'thinking';
    state.activityCache['${SESSION_B1}'] = 'thinking';

    return { currentProjectId: '${PROJECT_A}' };
  });

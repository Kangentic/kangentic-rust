// Two projects. The first one is open and has a task with a running agent, one without, and one in Done.
(() => {
  const setup = ${SETUP};
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.config.hasAnsweredLanguageSuggestion = true;
    if (setup.isPanelClosed) state.config.terminalPanelVisible = false;
    for (const [id, name] of [['project-a', 'Board Alpha'], ['project-b', 'Board Beta']]) {
      state.projects.push({
        id, name, path: '/mock/' + id, github_url: null,
        default_agent: 'claude', last_opened: now, created_at: now,
      });
    }
    const laneIds = {};
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const id = 'lane-prompts-' + position;
      laneIds[lane.name] = id;
      state.swimlanes.push({ ...lane, id, position, created_at: now });
    });
    const addTask = (id, title, lane, position) => {
      state.tasks.push({
        id, title, description: '', swimlane_id: laneIds[lane], position,
        agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
        base_branch: null, archived_at: null, created_at: now, updated_at: now,
      });
    };
    addTask('task-prompts-running', 'Running task', 'Code Review', 0);
    addTask('task-prompts-idle', 'Idle task', 'Code Review', 1);
    addTask('task-prompts-done', 'Finished task', 'Done', 0);
    state.sessions.push({
      id: 'session-prompts-running', taskId: 'task-prompts-running', projectId: 'project-a', pid: 4242, status: 'running',
      shell: 'bash', cwd: '/mock/project-a', startedAt: now, exitCode: null, resuming: false,
    });
    if (setup.hasQueuedTerminal) {
      // A terminal of the last run that waits for a free place. It has its slot already, and no process yet.
      state.sessions.push({
        id: 'queued-terminal', taskId: 'tag-queued-terminal', projectId: 'project-a', pid: 4343, status: 'queued',
        shell: 'bash', cwd: '/mock/project-a', startedAt: now, exitCode: null, resuming: true,
        transient: true, commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main',
      });
    }
    for (let place = 1; place <= setup.liveTerminals; place += 1) {
      state.sessions.push({
        id: 'existing-' + place, taskId: 'existing-' + place, projectId: 'project-a',
        status: 'running', cwd: '/mock/project-a', startedAt: now, transient: true,
        commandTerminalSlot: 'slot-' + place, commandTerminalBranch: 'main',
      });
    }
    return { currentProjectId: 'project-a' };
  });
  if (setup.isDetached) window.__mockFirePopOutChanged(['command-terminal:project-a']);
  if (setup.isDetachedWindow) {
    window.electronAPI.popOut.descriptor = {
      kind: 'command-terminal',
      params: { projectId: 'project-a', projectName: 'Board Alpha' },
    };
  }
  const sessions = window.electronAPI.sessions;
  const spawn = sessions.spawnTransient;
  if (setup.holdsStart) {
    sessions.spawnTransient = (input) => new Promise((resolve, reject) => {
      window.__releasePromptStart = () => { spawn(input).then(resolve, reject); };
    });
  }
  if (setup.holdsDelivery) {
    // As with a prompt that has to be typed in: the core announces the terminal, and answers the start only once the prompt is
    // delivered. A start without a prompt is answered at once.
    sessions.spawnTransient = async (input) => {
      const result = await spawn(input);
      if (!input.boardPromptId) return result;
      return new Promise((resolve, reject) => {
        window.__releasePromptStart = () => resolve(result);
        window.__failPromptDelivery = (message) => reject(new Error(message));
      });
    };
  }
})();

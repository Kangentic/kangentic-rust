// A project with one task, whose agent runs or not, and a saved height of the panel. It writes down what the app saves and how the panel
// moves.
(() => {
  const hasSession = ${HAS_SESSION};
  // How long the core takes to say which sessions there are, in milliseconds.
  const listTakes = ${LIST_TAKES};
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: 'proj-hold', name: 'Hold Project', path: '/mock/proj-hold', github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, index) => {
      state.swimlanes.push({ ...lane, id: `lane-hold-${index}`, position: index, created_at: now });
    });
    state.config.terminal.panelHeight = 320;
    state.config.terminal.panelCollapsed = false;
    if (hasSession) {
      state.sessions.push({
        id: 'sess-hold', taskId: 'task-hold', projectId: 'proj-hold', pid: 7001, status: 'running', shell: 'bash',
        cwd: '/mock/proj-hold', startedAt: now, exitCode: null,
      });
      state.activityCache['sess-hold'] = 'idle';
    }
    state.tasks.push({
      id: 'task-hold', display_id: 1, title: 'Hold Task', description: '',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'Executing').id, position: 0, agent: 'claude',
      session_id: hasSession ? 'sess-hold' : null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: null, archived_at: null, created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-hold' };
  });

  const { config, sessions } = window.electronAPI;
  window.__savedConfigs = [];
  const originalSet = config.set;
  config.set = function (...given) {
    window.__savedConfigs.push(JSON.parse(JSON.stringify(given[0] ?? {})));
    return originalSet.apply(this, given);
  };
  if (listTakes > 0) {
    const originalList = sessions.list;
    sessions.list = async function (...given) {
      await new Promise((resolve) => setTimeout(resolve, listTakes));
      // A page that got no frame in that time has not written down its first height yet.
      while (window.__heights.length === 0) await new Promise((resolve) => setTimeout(resolve, 50));
      return originalList.apply(this, given);
    };
  }

  const panel = '[data-testid="terminal-panel-container"]';
  window.__slides = 0;
  document.addEventListener('transitionrun', (event) => {
    if (event.propertyName === 'height' && event.target instanceof Element && event.target.matches(panel)) window.__slides += 1;
  }, true);
  // Each height that the panel had in a frame, without the ones that repeat.
  window.__heights = [];
  const look = () => {
    const container = document.querySelector(panel);
    if (container) {
      const height = Math.round(container.getBoundingClientRect().height);
      if (window.__heights.at(-1) !== height) window.__heights.push(height);
    }
    requestAnimationFrame(look);
  };
  look();
})();

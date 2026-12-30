// Two projects: Project Alpha is open and has two tasks with an agent, Project Beta has one.
{
  // The task that the settings remember for Project Alpha, or null.
  const remembered = ${REMEMBERED};
  const { config } = window.electronAPI;
  if (remembered) {
    for (const name of ['get', 'getGlobal']) {
      const read = config[name];
      config[name] = async () => {
        const settings = await read();
        settings.lastActiveTaskByProject ??= {};
        settings.lastActiveTaskByProject['project-alpha'] = remembered;
        return settings;
      };
    }
  }

  // Each time that the app saves which tab was the last one.
  window.__tabSaves = [];
  const save = config.set;
  config.set = (change) => {
    if (change?.lastActiveTaskByProject) window.__tabSaves.push(change.lastActiveTaskByProject);
    return save(change);
  };

  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    const addProject = (id, name) => state.projects.push({
      id, name, path: `/mock/${id}`, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
    });
    const addTask = (id, title, projectId, position) => {
      state.tasks.push({
        id, title, description: '', swimlane_id: 'lane-0', position, agent: null, session_id: `session-${id}`,
        worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null,
        created_at: now, updated_at: now,
      });
      state.sessions.push({
        id: `session-${id}`, taskId: id, projectId, pid: 2001 + state.sessions.length, status: 'running', shell: 'bash',
        cwd: `/mock/${projectId}`, startedAt: now, exitCode: null,
      });
    };
    addProject('project-alpha', 'Project Alpha');
    addProject('project-beta', 'Project Beta');
    state.DEFAULT_SWIMLANES.forEach((template, position) => {
      state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
    });
    addTask('alpha-one', 'Alpha Task One', 'project-alpha', 0);
    addTask('alpha-two', 'Alpha Task Two', 'project-alpha', 1);
    addTask('beta', 'Beta Task', 'project-beta', 0);
    return { currentProjectId: 'project-alpha' };
  });
}

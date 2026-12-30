// One project with the Browser pane on, and one task whose agent runs. All that a user names has the user's text in it.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/renderer-failure-test';
  const [project, task, session, title] = ['${PROJECT}', '${TASK}', '${SESSION}', '${USER_TEXT}'];
  state.projects.push({
    id: project, name: 'Renderer Failure Seeded', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.projectConfigs[path] = { browser: { enabled: true } };
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = 'lane-rf-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: session, taskId: task, projectId: project, pid: 9996, status: 'running', shell: 'bash', cwd: path, startedAt: now,
    exitCode: null,
  });
  state.activityCache[session] = 'idle';
  state.tasks.push({
    id: task, title, description: 'A running task', swimlane_id: 'lane-rf-code-review', position: 0, agent: 'claude',
    session_id: session, worktree_path: '/mock/renderer-failure-worktree', branch_name: 'feature/renderer-failure', pr_number: null,
    pr_url: null, base_branch: 'main', labels: [], priority: 0, archived_at: null, created_at: now, updated_at: now,
  });
  // The Artifacts view opens on this one.
  window.__mockLocalArtifacts = {
    [task]: [{
      id: 'art-failure', taskId: task, name: title, kind: 'canvas', original: null,
      versions: [{ number: 1, savedAt: now, bytes: 2048 }, { number: 2, savedAt: now, bytes: 4096 }],
      nextVersion: 3, createdAt: now, updatedAt: now,
    }],
  };
  // The viewer of a conversation asks for it again and again while the agent runs.
  const conversation = {
    sessionId: session, taskId: task, taskTitle: title, agentName: 'Claude Code', startedAt: now, sessionStatus: 'running',
    source: 'live', sourcePath: '/mock/renderer-failure.jsonl', degraded: false,
    entries: [{ kind: 'user', uuid: 'turn-rf-1', ts: Date.now(), text: 'First turn of the conversation' }],
    sessions: [
      { sessionId: session, agentName: 'Claude Code', startedAt: now, exitedAt: null, isolatedSwimlaneId: null, status: 'running' },
    ],
  };
  return { currentProjectId: project, transcriptSeeds: { [session]: conversation } };
});

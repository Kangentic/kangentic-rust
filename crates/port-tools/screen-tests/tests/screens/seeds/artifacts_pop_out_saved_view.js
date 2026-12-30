window.__mockLocalArtifacts = {
  'task-pop': [
    {
      id: 'art-pricing', taskId: 'task-pop', name: 'Pricing page', kind: 'canvas', original: null,
      versions: [
        { number: 1, savedAt: '2026-12-01T10:00:00.000Z', bytes: 2048 },
        { number: 2, savedAt: '2026-12-02T10:00:00.000Z', bytes: 4096 },
        { number: 3, savedAt: '2026-12-03T10:00:00.000Z', bytes: 8192 },
      ],
      nextVersion: 4, createdAt: '2026-12-01T10:00:00.000Z', updatedAt: '2026-12-03T10:00:00.000Z',
    },
    {
      id: 'art-notes', taskId: 'task-pop', name: 'Release notes', kind: 'canvas', original: null,
      versions: [{ number: 1, savedAt: '2026-12-04T10:00:00.000Z', bytes: 1024 }],
      nextVersion: 2, createdAt: '2026-12-04T10:00:00.000Z', updatedAt: '2026-12-04T10:00:00.000Z',
    },
  ],
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const taskPatch = ${TASK_PATCH};
  state.projects.push({
    id: 'proj-artifacts-popout-save', name: 'Artifacts Pop Out', path: '/mock/artifacts-pop-out', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneId = (name) => 'lane-' + name.toLowerCase().replace(/\s+/g, '-');
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: laneId(lane.name), position, created_at: now });
  });
  // A task in To Do has no agent.
  if (taskPatch.session_id !== null) {
    state.sessions.push({
      id: 'sess-pop', taskId: 'task-pop', projectId: 'proj-artifacts-popout-save', pid: 9200, status: 'running',
      shell: 'bash', cwd: '/mock/artifacts-pop-out', startedAt: now, exitCode: null,
    });
  }
  state.tasks.push({
    id: 'task-pop', display_id: 1, title: 'Pop out task', description: '', swimlane_id: laneId('Planning'), position: 0,
    agent: 'claude', session_id: 'sess-pop', worktree_path: null, branch_name: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now, pr_number: null, pr_url: null, artifacts: [],
    ...taskPatch,
  });
  return { currentProjectId: 'proj-artifacts-popout-save' };
});

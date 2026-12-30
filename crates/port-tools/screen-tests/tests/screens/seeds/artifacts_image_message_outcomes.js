window.__mockLocalArtifacts = {
  'task-img': [{
    id: 'art-img', taskId: 'task-img', name: 'Pricing page', kind: 'canvas', original: null,
    versions: [{ number: 1, savedAt: '2026-12-01T10:00:00.000Z', bytes: 2048 }],
    nextVersion: 2, createdAt: '2026-12-01T10:00:00.000Z', updatedAt: '2026-12-01T10:00:00.000Z',
  }],
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-artifacts-images', name: 'Artifact Images', path: '/mock/artifact-images', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneId = (name) => `lane-${name.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: laneId(lane.name), position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-img', taskId: 'task-img', projectId: 'proj-artifacts-images', pid: 9300, status: 'running',
    shell: 'bash', cwd: '/mock/artifact-images', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-img', display_id: 1, title: 'Image task', description: '', swimlane_id: laneId('Planning'), position: 0,
    agent: 'claude', session_id: 'sess-img', worktree_path: null, branch_name: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now, pr_number: null, pr_url: null, artifacts: [],
  });
  return { currentProjectId: 'proj-artifacts-images' };
});

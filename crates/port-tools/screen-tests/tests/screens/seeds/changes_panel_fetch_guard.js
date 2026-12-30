// Each scope has files of its own, so the list says whose answer it shows.
window.__mockGitDiffByScope = {
  working: {
    files: [
      {
        path: 'src/working-only.ts', status: 'M', insertions: 1, deletions: 0, original: 'a', modified: 'b',
        language: 'typescript',
      },
    ],
  },
  staged: {
    files: [
      {
        path: 'src/staged-only.ts', status: 'M', insertions: 2, deletions: 0, original: 'c', modified: 'd',
        language: 'typescript',
      },
    ],
  },
  branch: {
    files: [
      {
        path: 'src/branch-only.ts', status: 'M', insertions: 2, deletions: 0, original: 'c', modified: 'd',
        language: 'typescript',
      },
      {
        path: 'src/branch-second.ts', status: 'A', insertions: 3, deletions: 0, original: '', modified: 'e',
        language: 'typescript',
      },
    ],
  },
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/fetch-guard';
  state.projects.push({
    id: 'proj-fetch-guard', name: 'Fetch Guard Test', path, github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-fetch-guard-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-fetch-guard', taskId: 'task-fetch-guard', projectId: 'proj-fetch-guard', pid: null, status: 'suspended',
    shell: 'bash', cwd: path, startedAt: now, exitCode: null, resuming: false,
  });
  state.tasks.push({
    id: 'task-fetch-guard', title: 'Fetch Guard Task', description: 'Verifies the fetchFiles overlapping-fetch guard',
    swimlane_id: laneIds.Executing, position: 0, agent: 'claude', session_id: null, worktree_path: null,
    branch_name: null, pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0, archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-fetch-guard' };
});

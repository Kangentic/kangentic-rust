// One project whose tasks differ in what "Pull from the base" looks at: the work tree, the agent, the base and the archive.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/update-from-base';
  state.projects.push({
    id: 'project-base', name: 'Update From Base Test', path, github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  const task = (id, title, more) => ({
    id, title, description: 'Fixture task', swimlane_id: 'lane-executing', position: 0, agent: 'claude', session_id: null,
    worktree_path: `${path}/.kangentic/worktrees/${id}`, branch_name: 'feature/update-from-base', pr_number: null, pr_url: null,
    base_branch: 'main', use_worktree: 1, labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: now,
    updated_at: now, ...more,
  });
  const session = (id, taskId, status) => ({
    id, taskId, projectId: 'project-base', pid: 4242, status, shell: 'bash', cwd: path, startedAt: now, exitCode: null, resuming: false,
  });

  state.tasks.push(
    task('task-worktree', 'Worktree Task', { session_id: 'session-worktree' }),
    task('task-running', 'Running Task', { session_id: 'session-running' }),
    task('task-no-worktree', 'No Worktree Task', { session_id: 'session-no-worktree', worktree_path: null }),
    task('task-tag', 'Tag Base Task', { base_branch: 'v2.4.0' }),
    // The mock takes 40 hex digits for a commit.
    task('task-commit', 'Commit Base Task', { base_branch: '3f9c2a1e8b04d7c6a5f1e2d3c4b5a69788d0e1f2' }),
    // The name of this tag has nothing but hex digits, and it is no commit.
    task('task-hex-tag', 'Hex Tag Task', { base_branch: '202401011200ab' }),
  );
  // It still has a work tree, so that only the archive can hide the item.
  state.archivedTasks.push(task('task-archived', 'Archived Worktree Task', {
    swimlane_id: 'lane-done', session_id: 'session-archived', archived_at: now,
  }));
  state.sessions.push(
    session('session-worktree', 'task-worktree', 'suspended'),
    session('session-running', 'task-running', 'running'),
    session('session-no-worktree', 'task-no-worktree', 'suspended'),
    session('session-archived', 'task-archived', 'suspended'),
  );
  window.__mockGitRefs = {
    'v2.4.0': { kind: 'tag', sha: 'b'.repeat(40) },
    '202401011200ab': { kind: 'tag', sha: 'c'.repeat(40) },
  };
  return { currentProjectId: 'project-base' };
});

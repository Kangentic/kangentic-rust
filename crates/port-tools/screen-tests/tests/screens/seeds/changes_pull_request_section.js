(() => {
  const check = (id, name, status, group = 'CI') => ({
    id, name, group, url: `https://ci.example/${id}`, status, hasLog: true,
  });
  const checksOf = (number, checks) => ({ checksPageUrl: `https://github.com/o/r/pull/${number}/checks`, checks });

  window.__mockGitDiff = {
    files: [{
      path: 'src/app.ts', status: 'M', insertions: 2, deletions: 1, original: 'a', modified: 'b', language: 'typescript',
    }],
    totalInsertions: 2,
    totalDeletions: 1,
  };
  window.__mockPrChecks = {
    'task-failing': checksOf(38, [
      check('1', 'Lint', 'passed'),
      check('2', 'UI Test (10/11)', 'failed'),
      check('3', 'codecov/patch', 'failed', null),
      check('4', 'Docs', 'skipped'),
    ]),
    'task-running': checksOf(39, [check('5', 'Lint', 'passed'), check('6', 'E2E Test (3/5)', 'pending')]),
    'task-conflict': checksOf(40, [check('7', 'Lint', 'passed')]),
    'task-swap': checksOf(42, [check('8', 'Lint', 'passed'), check('9', 'Unit Test', 'failed')]),
    'task-reset': checksOf(43, [check('10', 'Lint', 'passed'), check('11', 'Unit Test', 'failed')]),
    // What the core answers for a merge request whose server has no saved sign-in.
    'task-sign-in': { checks: [], checksPageUrl: null, signInRequired: { host: 'gitlab.com' } },
  };

  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    const projectId = 'proj-pr-checks';
    state.projects.push({
      id: projectId, name: 'PR Checks Test', path: '/mock/pr-checks', github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
    const laneIds = {};
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const id = `lane-prc-${position}`;
      laneIds[lane.name] = id;
      state.swimlanes.push({ ...lane, id, position, created_at: now });
    });
    const task = (id, title, position, pullRequest) => {
      // With a session that runs, the window opens on its header, which has the Changes button, and not on the form.
      state.sessions.push({
        id: `sess-${id}`, taskId: id, projectId, pid: 9000 + position, status: 'running', shell: 'bash',
        cwd: '/mock/pr-checks', startedAt: now, exitCode: null,
      });
      state.tasks.push({
        id, title, description: '', swimlane_id: laneIds['Code Review'], position, agent: 'claude',
        session_id: `sess-${id}`, worktree_path: `/mock/worktrees/${id}`, branch_name: `feature/${id}`,
        base_branch: 'main', pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null,
        archived_at: null, created_at: now, updated_at: now, ...pullRequest,
      });
    };
    const open = (number, readiness, url = `https://github.com/o/r/pull/${number}`) => ({
      pr_number: number, pr_url: url, pr_state: 'open', pr_merge_readiness: readiness,
    });
    task('task-failing', 'Failing PR Task', 0, open(38, 'failing'));
    task('task-running', 'Running PR Task', 1, open(39, 'running'));
    task('task-conflict', 'Conflict PR Task', 2, open(40, 'conflicting'));
    task('task-no-checks', 'No Checks PR Task', 3, open(41, 'ready'));
    task('task-no-pr', 'No PR Task', 4, {});
    task('task-swap', 'Swap PR Task', 5, open(42, 'failing'));
    task('task-reset', 'Reset PR Task', 6, open(43, 'failing'));
    task('task-sign-in', 'Sign In PR Task', 7, open(31, null, 'https://gitlab.com/group/project/-/merge_requests/31'));
    return { currentProjectId: projectId };
  });
})();

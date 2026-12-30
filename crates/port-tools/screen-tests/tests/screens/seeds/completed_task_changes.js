// A project with one completed task. Its figures were stored while its agent worked, and git has the commits.
window.__mockPreConfigure((state) => {
  const newest = '${NEWEST}';
  const middle = '${MIDDLE}';
  const oldest = '${OLDEST}';
  const file = (path, status, more) => ({
    path, status, original: status === 'A' ? '' : 'old', modified: 'new', language: 'typescript', ...more,
  });
  window.__mockTaskChanges = { 'task-completed-changes': ${CHANGES} };
  window.__mockGitDiffByRange = {
    '${BASE}..${NEWEST}': {
      files: [
        file('src/main/git/task-changes.ts', 'A', { modified: 'export const RANGE_CONTENT_MARKER = 1;' }),
        file('src/renderer/changes/ChangesPanel.tsx', 'M'),
        file('docs/architecture.md', 'M', { language: 'markdown' }),
      ],
    },
  };
  window.__mockGitDiffByCommit = {
    [middle]: { files: [file('src/renderer/changes/ChangesPanel.tsx', 'M', { insertions: 120, deletions: 80 })] },
    [newest]: { files: [file('docs/architecture.md', 'M', { insertions: 30, deletions: 2, language: 'markdown' })] },
    [oldest]: {
      files: [file('tests/unit/task-changes.test.ts', 'A', { insertions: 12, deletions: 0, modified: 'test' })],
    },
  };

  const now = new Date().toISOString();
  const at = (time) => '2026-10-13T' + time + ':00.000Z';
  state.projects.push({
    id: 'proj-completed-changes', name: 'Completed Changes', path: '/mock/completed-changes', github_url: null,
    default_agent: 'claude', position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: 'lane-cc-' + position, position, created_at: now });
  });
  state.archivedTasks.push({
    id: 'task-completed-changes', title: 'Completed Changes Task', description: 'Read from git',
    swimlane_id: state.swimlanes.find((lane) => lane.role === 'done').id, position: 0, agent: null, session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, base_branch: 'main',
    use_worktree: null, attachment_count: 0, archived_at: now, created_at: now, updated_at: now,
  });
  const commit = (hash, subject) => ({ hash, sha: hash, subject, committedAt: at('05:00') });
  state.taskReportCache['task-completed-changes'] = {
    summary: {
      sessionId: 'sess-completed-changes', totalCostUsd: 3.2, totalInputTokens: 1200000, totalOutputTokens: 40000,
      modelDisplayName: 'Opus 5.5', durationMs: 1800000, toolCallCount: 120, compactionCount: 0,
      linesAdded: 469, linesRemoved: 181, filesChanged: 18,
      taskCreatedAt: at('03:00'), startedAt: at('03:04'), exitedAt: at('05:03'), exitCode: 0, toolBreakdown: [],
    },
    startedAt: at('03:04'), endedAt: at('05:03'), route: [], conversations: [], agents: [], agentTokenSource: 'ledger',
    backgroundCalls: [],
    totals: {
      runs: { runCount: 0, runtimeMs: null, costUsd: null, toolCallCount: 0, compactionCount: 0 },
      agents: { inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 0, costUsd: null },
      backgroundCalls: { durationMs: null, costUsd: null, tokens: null },
    },
    knowledge: {
      commits: [
        commit(newest, 'docs: describe the range read'),
        commit(middle, 'feat: read a completed task from git'),
        commit(oldest, 'test: pin the resolver'),
      ],
      commitCount: 3,
      changedFiles: ['src/main/git/task-changes.ts'],
      changedFileCount: 1,
    },
    summaryState: { kind: 'written', text: 'Read a completed task from git.' },
  };
  return { currentProjectId: 'proj-completed-changes' };
});

// A task whose agent runs and whose branch has two commits. The newer one changed a file that has a history of its own.
const TIP = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';
const PARENT = 'b2c3d4e5f60718293a4b5c6d7e8f9012345678a1';
const now = new Date().toISOString();
const file = (path, original, modified) => ({ path, status: 'M', insertions: 1, deletions: 1, original, modified, language: 'typescript' });

window.__mockGitDiff = { files: [file('src/working.ts', 'a', 'b')], totalInsertions: 1, totalDeletions: 1 };
window.__mockGitDiffByCommit = {
  [TIP]: { files: [file('src/committed.ts', 'old', 'new')], totalInsertions: 1, totalDeletions: 1 },
};
window.__mockCommitGraph = {
  commits: [
    { hash: TIP, shortHash: 'a1b2c3d', parents: [PARENT], authorName: 'Ada', authorTimestamp: now, subject: 'open the menus' },
    { hash: PARENT, shortHash: 'b2c3d4e', parents: [], authorName: 'Ada', authorTimestamp: now, subject: 'start the branch' },
  ],
  tipHash: TIP,
  baseHash: PARENT,
  mergeBaseHash: PARENT,
  currentBranch: 'feature/menus',
  truncated: false,
};
window.__mockFileHistory = {
  commits: [{ hash: TIP, shortHash: 'a1b2c3d', authorName: 'Ada', authorTimestamp: now, subject: 'open the menus' }],
};

window.__mockPreConfigure((state) => {
  // The list of commits starts closed, and the app remembers who opened it.
  state.config.changesHistoryOpen = true;
  state.projects.push({
    id: 'project-menus', name: 'Menus', path: '/mock/menus', github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const lanes = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    lanes[lane.name] = 'lane-' + position;
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-' + position, position, created_at: now }));
  });
  state.sessions.push({
    id: 'session-menus', taskId: 'task-menus', projectId: 'project-menus', pid: 9980, status: 'running', shell: 'bash', cwd: '/mock/menus',
    startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-menus', title: 'Menus Task', description: '', swimlane_id: lanes['Code Review'], position: 0, agent: 'claude',
    session_id: 'session-menus', worktree_path: '/mock/worktrees/menus', branch_name: 'feature/menus', pr_number: null, pr_url: null,
    base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'project-menus' };
});

// A window closes on an Escape that reaches the page's own listener. What takes the key for itself stops it before.
window.__escapesThatReachTheWindow = 0;
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') window.__escapesThatReachTheWindow += 1;
});

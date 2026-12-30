// The base branch of the project is not the `main` that the mock has by itself. The Changes panel draws its head only with a branch.
window.__mockGitDiff = { files: [], totalInsertions: 0, totalDeletions: 0 };
window.__mockBranchSummary = {
  currentBranch: 'feature/pill',
  ahead: 0,
  behind: 3,
  lastCommit: { hash: 'abc1234', subject: 'seed commit', timestamp: new Date().toISOString() },
};
window.__mockPreConfigure((state) => { state.config.git.defaultBaseBranch = 'develop'; });

// Runs before the mock, which reads the saved prompts as it loads. Each project keeps the four starters and has two prompts of its
// own in the team's file. An empty list has all starters removed.
(() => {
  const isEmpty = ${IS_EMPTY};
  const starters = ['review-board', 'right-size-models', 'review-backlog', 'suggest-prompts'];
  const files = {};
  for (const id of ['project-a', 'project-b']) {
    const team = isEmpty
      ? starters.map((starter) => ({ starter, removed: true }))
      : [
        { id: 'release-' + id, name: 'Plan the release', message: 'First line\nSecond line ' + id, icon: 'layers' },
        { id: 'deps-' + id, name: 'Review dependencies', message: 'Take a look.', icon: 'git-fork' },
      ];
    files['/mock/' + id] = { team, local: [] };
  }
  window.__mockBoardPromptFiles = files;
})();

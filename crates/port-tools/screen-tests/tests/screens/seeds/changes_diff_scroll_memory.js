// Each file has its first change on a line of its own, so that a test sees whose diff is there. The two twins are the exception.
(() => {
  const now = new Date().toISOString();
  const numbered = (count, words) => Array.from({ length: count }, (_, index) => `// ${words} ${index + 1}`);
  const replaced = (lines, number, text) => lines.map((line, index) => (index === number - 1 ? text : line));
  const file = (path, insertions, deletions, original, modified) => ({
    path, status: 'M', insertions, deletions, original: original.join('\n'), modified: modified.join('\n'),
    language: 'typescript',
  });

  // One change deep in a long file, and a word on its first line that tells whether the top is on screen.
  const alphaTop = replaced(numbered(200, 'filler line'), 1, '// TOP_OF_FILE_TOKEN_AAA line 1');
  const alpha = replaced(alphaTop, 100, 'const filler = 100;');
  const alphaChanged = replaced(alpha, 100, 'const value = "MID_CHANGE_TOKEN_ZZZ";');

  // Nearly all of it is unchanged. Folded, it is a small part of its height.
  const delta = replaced(numbered(3000, 'delta line'), 3000, '// DELTA_TAIL_TOKEN_QQQ 3000');
  const deltaChanged = replaced(delta, 5, 'const deltaChanged = true;');

  // The new side is twice as long as the old one, with long unchanged parts at both ends.
  const gamma = replaced(numbered(1500, 'gamma line'), 1500, '// GAMMA_TAIL_TOKEN_WWW 1500');
  const gammaAdded = Array.from({ length: 1500 }, (_, index) => `const gammaAdded${index + 1} = ${index + 1};`);
  const gammaChanged = [...gamma.slice(0, 10), ...gammaAdded, ...gamma.slice(10)];

  // 300 lines are gone after line 800. The editor draws them between the lines of the new side.
  const epsilon = numbered(2000, 'epsilon line');
  const epsilonChanged = [...epsilon.slice(0, 800), ...epsilon.slice(1100)];

  // Two files with the same text on both sides.
  const twin = numbered(1500, 'twin line');
  const twinChanged = replaced(twin, 650, 'const twinChanged = true;');

  window.__mockGitDiff = {
    files: [
      file('alpha.ts', 1, 1, alpha, alphaChanged),
      file('beta.ts', 1, 0, ['const a = 1;'], ['const a = 1;', 'const b = 2;']),
      file('delta.ts', 1, 1, delta, deltaChanged),
      file('gamma.ts', 1500, 0, gamma, gammaChanged),
      file('epsilon.ts', 0, 300, epsilon, epsilonChanged),
      file('twin-one.ts', 1, 1, twin, twinChanged),
      file('twin-two.ts', 1, 1, twin, twinChanged),
    ],
  };

  window.__mockPreConfigure((state) => {
    state.projects.push({
      id: 'proj-diff-scroll', name: 'Diff Scroll Test', path: '/mock/diff-scroll-test', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-diff-scroll', taskId: 'task-diff-scroll', projectId: 'proj-diff-scroll', pid: 9999, status: 'running',
      shell: 'bash', cwd: '/mock/diff-scroll-test', startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-diff-scroll', title: 'Diff Scroll Task', description: 'Task used for diff scroll memory test',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
      session_id: 'sess-diff-scroll', worktree_path: '/mock/worktrees/diff-scroll', branch_name: 'feature/diff-scroll',
      pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-diff-scroll' };
  });
})();

// A board in the language LOCALE, with a card for each mix of issue, artifact and pull request, and for short, long and missing names.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const longName = 'The Knowledge Graph index kept restarting on a Mac while Kangentic was in the background';
  const cards = [
    { id: 'task-halves', issue: 7, title: 'Login', pr: 301, state: 'open', readiness: 'ready' },
    { id: 'task-pr-only', pr: 302, state: 'open', readiness: 'failing' },
    // An issue without a title shows its number.
    { id: 'task-issue-only', issue: 8, title: null },
    { id: 'task-issue-long', issue: 11, title: longName },
    { id: 'task-art-pr', artifact: null, pr: 303, state: 'open', readiness: 'conflicting' },
    { id: 'task-art-all', artifact: null, issue: 9, title: 'Login', pr: 304, state: 'open', readiness: 'running' },
    { id: 'task-halves-long', issue: 10, title: null, pr: 306, state: 'open', readiness: 'conflicting' },
    // A pull request that nobody has asked about yet has a number and no state.
    { id: 'task-untracked', pr: 305 },
    { id: 'task-art-short', artifact: 'Spec' },
    { id: 'task-art-long', artifact: longName + ' ' + longName },
    // An empty title is not a missing one.
    { id: 'task-issue-empty-title', issue: 13, title: '' },
  ];
  state.config.displayLanguage = '${LOCALE}';
  state.config.hasAnsweredLanguageSuggestion = true;
  state.projects.push({
    id: 'proj-link-row-fit', name: 'Link Row Fit', path: '/mock/link-row-fit', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
  });
  cards.forEach((card, position) => {
    state.tasks.push({
      id: card.id, display_id: position + 1, title: 'Card ' + card.id, description: '',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'To Do').id, position, agent: 'claude', session_id: null,
      worktree_path: null, branch_name: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
      pr_number: card.pr ?? null, pr_url: card.pr ? 'https://github.com/owner/repo/pull/' + card.pr : null,
      pr_state: card.state ?? null, pr_merge_readiness: card.readiness ?? null,
      // An artifact without a name takes one from its address.
      artifacts: card.artifact === undefined ? [] : [{
        url: 'https://www.figma.com/design/AbC123xyz/My-File', name: card.artifact, source: 'user', added_at: now,
      }],
      issue_links: card.issue === undefined ? [] : [{
        url: 'https://github.com/acme/web/issues/' + card.issue, tracker: 'github', issue_id: String(card.issue),
        display_id: '#' + card.issue, repository: 'acme/web', title: card.title,
      }],
    });
  });
  return { currentProjectId: 'proj-link-row-fit' };
});

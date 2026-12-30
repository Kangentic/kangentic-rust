(() => {
  // A task in To Do that never had an agent, so its window opens as a form.
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.tasks.push({
      id: 'task-to-edit', display_id: 2, title: 'Edit Mode Task',
      description: 'Task used to reach edit mode for the maximize guard test',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'To Do').id, position: 0, agent: null, session_id: null,
      worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null,
      created_at: now, updated_at: now,
    });
  });

  // The element around a terminal has this while the terminal holds its last frame.
  const HOLD = 'data-terminal-frame-hold';
  window.__isHolding = () => document.querySelector(`[${HOLD}]`) !== null;
  // Calls this with whether a terminal holds its frame, each time that one begins or ends, before anything else can run.
  window.__watchHold = (tell) => {
    const observer = new MutationObserver(() => tell(window.__isHolding(), observer));
    observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: [HOLD] });
  };
})();

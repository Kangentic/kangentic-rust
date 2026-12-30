window.__mockPreConfigure((state) => {
  const hoursAgo = (hours) => new Date(Date.now() - hours * 3600000).toISOString();
  state.config.sidebar = { width: 400 };
  state.config.sidebarVisible = true;
  state.config.backlog = {
    ...state.config.backlog,
    priorities: [
      { label: 'None', color: '#6b7280' },
      { label: 'Low', color: '#3b82f6' },
      { label: 'Medium', color: '#eab308' },
      { label: 'High', color: '#f97316' },
      { label: 'Urgent', color: '#ef4444' },
      { label: 'Waiting on vendor response', color: '#14b8a6' },
    ],
    // A label with a color is drawn wider, with a heavier font and a border. What fits has to count that.
    labelColors: { investigation: '#3b82f6' },
  };
  state.projects.push({
    id: 'list-columns-proj', name: 'list-columns', path: '/mock/list-columns', github_url: null, default_agent: 'claude',
    group_id: null, position: 0, last_opened: hoursAgo(0), created_at: hoursAgo(0),
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `list-lane-${position}`, position, created_at: hoursAgo(0) });
  });
  const description = 'A description long enough to fill the title column on a narrow window.';
  const rows = [
    // More labels than the column has room for.
    {
      title: 'Filed in spring, untouched', priority: 2, created: 4000, updated: 4000, description,
      labels: ['investigation', 'mcp', 'multi-agent', 'agent-adapter'],
    },
    // Made last and never edited. So it is first by Created and not by Updated, and the two orders differ.
    {
      title: 'Waiting on a vendor', priority: 5, created: 100, updated: 100, description,
      labels: ['infrastructure-and-self-hosting-follow-ups'],
    },
    // Without a description, and still as high as the others.
    { title: 'Edited two hours ago', priority: 0, created: 2000, updated: 2, description: '', labels: ['bug'] },
  ];
  rows.forEach(({ created, updated, ...row }, position) => {
    state.backlogTasks.push({
      ...row, id: `list-item-${position}`, position, assignee: null, due_date: null, item_type: null, external_id: null,
      external_source: null, external_url: null, sync_status: null, external_metadata: null, attachment_count: 0,
      created_at: hoursAgo(created), updated_at: hoursAgo(updated),
    });
  });
  return { currentProjectId: 'list-columns-proj' };
});

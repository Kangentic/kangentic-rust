// One project without an agent, and a clipboard that belongs to this page alone. It has no image.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-gaps', name: 'Gaps', path: '/mock/gaps', github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
  });
  return { currentProjectId: 'project-gaps' };
});
window.__clipboardText = '';
navigator.clipboard.readText = () => Promise.resolve(window.__clipboardText);
window.__imageReads = 0;
window.electronAPI.clipboard.readImage = () => {
  window.__imageReads += 1;
  return Promise.resolve(null);
};

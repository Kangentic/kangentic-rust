// Two links on the task, which nothing has copied yet.
window.__mockPreConfigure((state) => {
  state.tasks.find((task) => task.id === 'task-art').artifacts = [
    { url: 'https://example.com/first', name: 'First page', source: 'user', added_at: '2026-12-01T10:00:00.000Z' },
    { url: 'https://example.com/second', name: 'Second page', source: 'user', added_at: '2026-12-01T10:00:00.000Z' },
  ];
});

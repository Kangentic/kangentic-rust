// One open project with the tasks of a test. The `artifacts` of a task are links, as an address alone or as the row that is stored.
// `local` are the pages and canvases kept in the project. A task that is `running` has a session, and one that is `done` is archived.
{
  const seed = ${SEED};
  const now = new Date().toISOString();
  const project = 'proj-artifacts';
  const path = '/mock/artifacts-test';

  if (seed.accounts) window.__mockAccountCards = [{ agent: 'claude', accounts: seed.accounts }];
  if (seed.removedNames) window.__mockRemovedAccountNames = seed.removedNames;
  // The view reads each local artifact whole. A card reads the short form that the core keeps with the task.
  window.__mockLocalArtifacts = Object.fromEntries(seed.tasks.map((task) => [task.id, (task.local ?? []).map((one) => ({
    id: one.id, taskId: task.id, name: one.name, kind: 'canvas',
    original: one.url ? { kind: 'web', url: one.url, file: 'index.html', bytes: 10, savedAt: one.at } : null,
    versions: Array.from({ length: one.versions }, (_, index) => ({ number: index + 1, savedAt: one.at, bytes: 1024 })),
    nextVersion: one.versions + 1, createdAt: one.at, updatedAt: one.at,
  }))]));

  window.__mockPreConfigure((state) => {
    state.projects.push({
      id: project, name: 'Artifacts Test', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
    });
    const laneId = (name) => `lane-${name.toLowerCase().replace(/\s+/g, '-')}`;
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: laneId(lane.name), position, created_at: now });
    });
    Object.assign(state.config, seed.config);

    seed.tasks.forEach((task, index) => {
      const session = task.running ? `sess-${task.id}` : null;
      if (session) {
        state.sessions.push({
          id: session, taskId: task.id, projectId: project, pid: 9000 + index, status: 'running', shell: 'bash', cwd: path,
          startedAt: now, exitCode: null,
        });
      }
      const row = {
        id: task.id, display_id: index + 1, title: task.title, description: '', swimlane_id: laneId(task.lane ?? 'To Do'),
        position: index, agent: 'claude', session_id: session, worktree_path: null, branch_name: task.branch ?? null,
        base_branch: 'main', archived_at: task.done ? now : null, created_at: now, updated_at: now, pr_number: task.pr ?? null,
        pr_url: task.pr ? `https://github.com/owner/repo/pull/${task.pr}` : null,
        artifacts: (task.artifacts ?? []).map((link) => ({
          name: null, source: 'user', added_at: now, ...(typeof link === 'string' ? { url: link } : link),
        })),
        local_artifacts: (task.local ?? []).map((one) => ({
          id: one.id, name: one.name, kind: 'canvas', latestVersion: one.versions, originalKind: one.url ? 'web' : null,
          originalUrl: one.url ?? null, createdAt: one.at, updatedAt: one.at, published: one.published ?? null,
        })),
      };
      if (!task.done) {
        state.tasks.push(row);
        return;
      }
      state.archivedTasks.push(row);
      state.summaryCache[task.id] = {
        sessionId: state.uuid(), totalCostUsd: 0.08, totalInputTokens: 12500, totalOutputTokens: 545, modelDisplayName: 'Opus 4.6',
        durationMs: 17000, toolCallCount: 5, compactionCount: 0, linesAdded: 469, linesRemoved: 181, filesChanged: 18,
        taskCreatedAt: '2026-03-13T15:40:00.000Z', startedAt: '2026-03-13T15:44:00.000Z', exitedAt: '2026-03-13T15:45:00.000Z',
        exitCode: 0, toolBreakdown: [],
      };
    });
    return { currentProjectId: project };
  });
}

// A project with one completed task and what is on record of it, and more completed tasks when a test asks for them.
window.__mockPreConfigure((state) => {
  const seed = ${SEED};
  const now = new Date().toISOString();
  const id = 'task-completed-1';
  state.projects.push({
    id: 'proj-completed-test', name: 'Completed Test', path: '/mock/completed-test', github_url: null,
    default_agent: 'claude', position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: state.uuid(), plan_exit_target_id: null, position, created_at: now });
  });
  if (seed.withoutTask) return { currentProjectId: 'proj-completed-test' };

  const done = state.swimlanes.find((lane) => lane.role === 'done');
  const complete = (task) => state.archivedTasks.push({
    swimlane_id: done.id, position: 0, agent: null, session_id: null, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, pr_state: null, base_branch: null, use_worktree: null, attachment_count: 0,
    archived_at: now, created_at: now, updated_at: now, issue_links: [], ...task,
  });
  const links = {
    pr_number: 550, pr_url: 'https://example.com/pull/550', pr_state: 'merged',
    issue_links: [{
      url: 'https://github.com/acme/repo/issues/1089', tracker: 'github', issue_id: '1089', display_id: '#1089',
      repository: 'acme/repo', title: 'Link a task to its issue',
    }],
  };
  complete({ id, title: 'Completed Test Task', description: 'A task that has been completed', ...(seed.linked ? links : {}) });
  if (!seed.withoutSummary) {
    state.summaryCache[id] = {
      sessionId: 'abc12345-6789-4def-abcd-000000000001', totalCostUsd: 0.08, totalInputTokens: 12500,
      totalOutputTokens: 545, modelDisplayName: 'Opus 4.6', durationMs: 17000, toolCallCount: 5, compactionCount: 0,
      linesAdded: 469, linesRemoved: 181, filesChanged: 18, taskCreatedAt: '2026-03-13T15:40:00.000Z',
      startedAt: '2026-03-13T15:44:00.000Z', exitedAt: '2026-03-13T15:45:00.000Z', exitCode: 0, toolBreakdown: [],
      ...seed.summary,
    };
  }
  if (seed.report) state.taskReportCache[id] = seed.report;
  if (seed.lastMessage) state.taskLastMessages[id] = { text: seed.lastMessage, writtenAt: null };
  if (seed.knowledgeGraph) state.config.knowledgeGraph = seed.knowledgeGraph;

  for (let number = 1; number <= seed.others; number += 1) {
    const other = 'task-extra-' + number;
    complete({
      id: other, title: 'Extra Task ' + number, description: 'Description for extra task ' + number, position: number,
    });
    state.summaryCache[other] = {
      sessionId: state.uuid(), totalCostUsd: 0.02 * number, totalInputTokens: 1000 * number,
      totalOutputTokens: 200 * number, modelDisplayName: 'Opus 4.6', durationMs: 5000 * number, toolCallCount: number,
      compactionCount: 0, linesAdded: 10 * number, linesRemoved: 5 * number, filesChanged: number,
      taskCreatedAt: '2026-03-13T14:' + (49 + number) + ':00.000Z', startedAt: '2026-03-13T15:00:00.000Z',
      exitedAt: '2026-03-13T15:0' + number + ':00.000Z', exitCode: 0, toolBreakdown: [],
    };
  }

  const answer = { currentProjectId: 'proj-completed-test' };
  if (seed.writtenSummary) answer.memoryTaskSummaries = { [id]: seed.writtenSummary };
  if (seed.conversation) {
    // One turn in each stay of the full report's route: Planning, Executing, Code Review and Executing again.
    const at = (time) => '2026-10-13T' + time + ':00.000Z';
    const session = (sessionId, time) => ({
      sessionId, agentName: 'Claude Code', startedAt: at(time), exitedAt: at(time), isolatedSwimlaneId: null,
      status: 'exited',
    });
    const say = (uuid, time, text) => ({
      kind: 'assistant', uuid, ts: Date.parse(at(time)), model: 'claude-opus-5-5', blocks: [{ type: 'text', text }],
    });
    const sessions = [session('sess-older', '03:04'), session('sess-newest', '04:14')];
    const transcript = {
      sessionId: 'sess-newest', taskId: id, taskTitle: 'Completed Test Task', agentName: 'Claude Code',
      startedAt: at('03:04'), sessionStatus: 'exited', source: 'live', sourcePath: '/mock/completed.jsonl',
      entries: [
        { kind: 'user', uuid: 'turn-planning', ts: Date.parse(at('03:05')), text: 'PLANNING_TURN' },
        say('turn-executing-first', '03:30', 'EXECUTING_FIRST'),
        say('turn-review', '04:20', 'REVIEW_TURN'),
        say('turn-executing-second', '04:35', 'EXECUTING_SECOND'),
      ],
      degraded: false,
      sessions,
    };
    answer.transcriptSessionsByTask = { [id]: sessions };
    answer.transcriptSeeds = { 'sess-older': transcript, 'sess-newest': transcript };
  }
  return answer;
});

window.__mockWorkflows = [{
  workflow: { id: 'wf-parts', title: 'Usage budgets', state: 'running', draft: null, color_slot: 5, agent_name: 'claude' },
}];
window.__mockWorkflowLinks = [];
// The diff viewer measures only letters that are wider than the others, such as the first two of each text.
window.__mockGitDiff = {
  files: [{
    path: 'src/acme.ts', status: 'M', insertions: 1, deletions: 1, binary: false,
    original: 'const acme = "\u8a08\u753b 1";\n', modified: 'const acme = "\u8a08\u7b97 2";\n', language: 'typescript',
  }],
};

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-parts';
  state.projects.push({
    id: project, name: 'Parts', path: '/mock/parts', github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const lanes = {};
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    lanes[template.name] = `lane-parts-${position}`;
    state.swimlanes.push({ ...template, id: lanes[template.name], position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-parts', taskId: 'task-parts', projectId: project, pid: 9995, status: 'running', shell: 'bash', cwd: '/mock/parts',
    startedAt: now, exitCode: null,
  });
  const task = {
    id: 'task-parts', display_id: 1, title: 'Fix Acme billing', description: '', swimlane_id: lanes['Code Review'], position: 0,
    agent: 'claude', session_id: 'sess-parts', worktree_path: '/mock/worktrees/parts', branch_name: 'feature/parts', pr_number: null,
    pr_url: null, base_branch: 'main', labels: [], priority: 0, archived_at: null, created_at: now, updated_at: now,
    workflow_id: 'wf-parts', workflow_project_id: project, skipped_swimlane_ids: [], canvas_x: null, canvas_y: null,
  };
  // The first card belongs to a workflow that runs, so nobody can drag it out of its column. This one is free.
  const free = {
    ...task, id: 'task-free', display_id: 2, title: 'Tidy Acme invoices', swimlane_id: lanes['Executing'], session_id: null,
    worktree_path: null, branch_name: null, workflow_id: null, workflow_project_id: null,
  };
  state.tasks.push(task, free);

  state.config.knowledgeGraph = { ...state.config.knowledgeGraph, enabled: true };
  const nodes = Array.from({ length: 30 }, (_, index) => ({
    docKey: `conversation::doc-${index}`, x: (index % 6) / 6, y: Math.floor(index / 6) / 6, z: (index % 7) / 7, chunkCount: 10,
    title: `Conversation ${index}`, sessionId: `session-${index}`, taskId: `task-${index}`, displayId: 100 + index,
    agent: 'Claude Code', model: 'Opus 5', effort: 'high', lastActivityMs: 1700000000000 + index, costUsd: 1, tokens: 1000,
    durationMs: 90000, outcome: 'done', clusters: { coarse: 0, balanced: 0, fine: 0 },
  }));
  const regions = [{ id: 0, label: 'everything', x: 0.5, y: 0.5, z: 0.5, size: 30 }];
  const bucket = (documents, chunks) => ({ documents, chunks, tone: 'ok' });
  return {
    currentProjectId: project,
    knowledgeGraphSnapshot: {
      projectId: project, building: false, buildProgress: null, stale: false, semanticAvailable: true,
      projection: {
        nodes, edges: [{ source: 0, target: 1, similarity: 0.9 }], nodeNeighbors: nodes.map(() => []),
        clusterings: ['coarse', 'balanced', 'fine'].map((granularity) => ({ granularity, regions })),
        signature: 'sig-1', modelTag: 'bge-base@q8-cls', dimensions: 768, storageBytes: 1000, builtAt: '2026-08-17T00:00:00.000Z',
      },
      coverage: {
        indexed: bucket(30, 300), sourceMissingButSearchable: bucket(0, 0), empty: bucket(0, 0), failed: bucket(0, 0),
        notYetIndexed: bucket(0, 0), totalDocumentsWithChunks: 30, totalChunks: 300, totalEmbeddedChunks: 300, embeddedFraction: 1,
        knownDocumentIdsMatched: 30,
      },
      index: {
        corpora: [{ corpus: 'conversation', documents: 30, chunks: 300, embeddedChunks: 300, embeds: true }],
        summaries: {
          written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null,
        },
        storageBytes: 1000,
      },
    },
  };
});

// Keeps the contexts of the graphics card that the page makes, so that a test can take the card away.
(() => {
  window.__contexts = [];
  const { getContext } = HTMLCanvasElement.prototype;
  HTMLCanvasElement.prototype.getContext = function (...given) {
    const context = Reflect.apply(getContext, this, given);
    if (context instanceof WebGL2RenderingContext && !window.__contexts.includes(context)) window.__contexts.push(context);
    return context;
  };
})();

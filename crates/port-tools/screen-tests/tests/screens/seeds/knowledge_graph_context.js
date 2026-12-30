// The contexts of the graphics card that the page asks for itself. To ask a canvas from a test could make one.
window.__madeContexts = [];
window.__askedForContexts = 0;
const originalGetContext = HTMLCanvasElement.prototype.getContext;
HTMLCanvasElement.prototype.getContext = function (...given) {
  const context = Reflect.apply(originalGetContext, this, given);
  if (context instanceof WebGL2RenderingContext) {
    window.__askedForContexts += 1;
    if (!window.__madeContexts.includes(context)) window.__madeContexts.push(context);
  }
  return context;
};

// The map was built anew: the next read has another signature, and the page is told to read.
window.__drawNewMap = () => {
  const api = window.electronAPI.knowledgeGraph;
  const read = api.graphSnapshot.bind(api);
  api.graphSnapshot = async (...given) => {
    const snapshot = await read(...given);
    return { ...snapshot, projection: { ...snapshot.projection, signature: 'sig-2' } };
  };
  window.__mockFireGraphChanged('project-1');
};

// A project whose index has a map: thirty conversations in two regions.
window.__mockPreConfigure((state) => {
  state.config.knowledgeGraph = Object.assign({}, state.config.knowledgeGraph, {
    enabled: true, agent: 'claude', model: 'haiku', sourceCode: false, taskSummaries: false,
  });
  const nodes = Array.from({ length: 30 }, (_, index) => ({
    docKey: 'conversation::doc-' + index,
    x: (index % 20) / 20,
    y: Math.floor(index / 20) / 20,
    z: (index % 7) / 7,
    chunkCount: 10 + index,
    title: 'Conversation ' + index,
    sessionId: 'session-' + index,
    taskId: 'task-' + index,
    displayId: 100 + index,
    agent: 'Claude Code',
    model: 'Opus 5',
    effort: 'high',
    lastActivityMs: 1700000000000 + index * 1000,
    costUsd: index * 1.5,
    tokens: index * 1000,
    durationMs: (index + 1) * 90000,
    outcome: 'done',
    clusters: { coarse: 0, balanced: index < 15 ? 0 : 1, fine: index < 15 ? 0 : 1 },
  }));
  const halves = [
    { id: 0, label: 'terminal / pty', x: 0.25, y: 0.25, z: 0.3, size: 15 },
    { id: 1, label: 'database / schema', x: 0.75, y: 0.75, z: 0.7, size: 15 },
  ];
  const count = (documents, chunks, tone) => ({ documents, chunks, tone });
  return {
    knowledgeGraphSnapshot: {
      projectId: 'project-1',
      projection: {
        nodes,
        edges: [{ source: 0, target: 1, similarity: 0.9 }],
        nodeNeighbors: nodes.map((_, index) => [{ index: (index + 1) % nodes.length, similarity: 0.95 }]),
        clusterings: [
          { granularity: 'coarse', regions: [{ id: 0, label: 'everything', x: 0.5, y: 0.5, z: 0.5, size: 30 }] },
          { granularity: 'balanced', regions: halves },
          { granularity: 'fine', regions: halves },
        ],
        signature: 'sig-1',
        modelTag: 'bge-base@q8-cls',
        dimensions: 768,
        storageBytes: 3221225472,
        builtAt: '2026-08-17T00:00:00.000Z',
      },
      building: false,
      buildProgress: null,
      stale: false,
      semanticAvailable: true,
      coverage: {
        indexed: count(30, 700, 'ok'),
        sourceMissingButSearchable: count(0, 0, 'neutral'),
        empty: count(0, 0, 'neutral'),
        failed: count(0, 0, 'ok'),
        notYetIndexed: count(0, 0, 'ok'),
        totalDocumentsWithChunks: 30,
        totalChunks: 700,
        totalEmbeddedChunks: 700,
        embeddedFraction: 1,
        knownDocumentIdsMatched: 30,
      },
      index: {
        corpora: [
          { corpus: 'conversation', documents: 30, chunks: 700, embeddedChunks: 700, embeds: true },
          { corpus: 'task', documents: 0, chunks: 0, embeddedChunks: 0, embeds: true },
          { corpus: 'change', documents: 0, chunks: 0, embeddedChunks: 0, embeds: false },
          { corpus: 'commit', documents: 0, chunks: 0, embeddedChunks: 0, embeds: false },
          { corpus: 'code', documents: 0, chunks: 0, embeddedChunks: 0, embeds: true },
        ],
        summaries: {
          written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null,
        },
        storageBytes: 3221225472,
      },
    },
  };
});

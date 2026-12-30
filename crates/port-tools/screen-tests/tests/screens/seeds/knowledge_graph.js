(given, changeMap) => {
  const bucket = (documents, chunks, tone) => ({ documents, chunks, tone });

  // A map as the core sends it, with a place in space for each conversation and each region. Every field that a card prints is
  // here, because one that is missing looks like a card that does not draw it.
  const makeMap = (count, { document, title, session, task, signature }) => {
    const nodes = Array.from({ length: count }, (_, index) => ({
      docKey: `conversation::${document}-${index}`,
      x: (index % 20) / 20,
      y: Math.floor(index / 20) / 20,
      z: (index % 7) / 7,
      chunkCount: 10 + index,
      title: `${title} ${index}`,
      sessionId: `${session}-${index}`,
      taskId: `${task}-${index}`,
      displayId: 100 + index,
      agent: 'Claude Code',
      model: 'Opus 5',
      effort: 'high',
      lastActivityMs: 1700000000000 + index * 1000,
      // Some have none, as conversations from before the costs were kept.
      costUsd: index % 5 === 0 ? null : index * 1.5,
      tokens: index % 5 === 0 ? null : index * 1000,
      durationMs: index % 7 === 0 ? null : (index + 1) * 90000,
      outcome: index % 3 === 1 ? 'active' : 'done',
      // The three ways to cut the map differ, so a test cannot pass with the wrong one. A region is a stretch of the
      // conversations, because x goes with the index. Regions that lie in one another would hide each other's labels.
      clusters: {
        coarse: 0,
        balanced: index < count / 2 ? 0 : 1,
        fine: index < count / 3 ? 0 : (index < (2 * count) / 3 ? 1 : 2),
      },
    }));
    const terminal = { id: 0, label: 'terminal / pty' };
    const database = { id: 1, label: 'database / schema' };
    return {
      nodes,
      // Only two are linked on the map. Each still has three neighbors, so a panel that read the links would show it.
      edges: [{ source: 0, target: 1, similarity: 0.9 }],
      nodeNeighbors: nodes.map((_, index) => [0.95, 0.91, 0.88].map((similarity, place) => (
        { index: (index + place + 1) % count, similarity }
      ))),
      clusterings: [
        { granularity: 'coarse', regions: [{ id: 0, label: 'everything', x: 0.5, y: 0.5, z: 0.5, size: count }] },
        {
          granularity: 'balanced',
          regions: [
            { ...terminal, x: 0.25, y: 0.25, z: 0.3, size: Math.ceil(count / 2) },
            { ...database, x: 0.75, y: 0.75, z: 0.7, size: Math.floor(count / 2) },
          ],
        },
        {
          granularity: 'fine',
          regions: [
            { ...terminal, x: 0.2, y: 0.2, z: 0.3, size: Math.ceil(count / 3) },
            { ...database, x: 0.5, y: 0.5, z: 0.5, size: Math.ceil(count / 3) },
            { id: 2, label: 'relay / mobile', x: 0.8, y: 0.8, z: 0.7, size: Math.floor(count / 3) },
          ],
        },
      ],
      signature,
      modelTag: 'bge-base@q8-cls',
      dimensions: 768,
      storageBytes: 3221225472,
      builtAt: '2026-08-17T00:00:00.000Z',
    };
  };

  const makeOpenProject = () => {
    let projection = null;
    if (given.nodes !== null) {
      const names = { document: 'doc', title: 'Conversation', session: 'session', task: 'task', signature: 'sig-1' };
      projection = makeMap(given.nodes, names);
      if (changeMap) changeMap(projection);
    }
    return {
      projectId: 'project-1',
      projection,
      building: given.isBuilding,
      buildProgress: given.buildProgress,
      stale: given.isStale,
      semanticAvailable: given.hasMeaning,
      // As in an index that is some months old: the transcripts of most conversations are deleted, and all can be searched.
      coverage: {
        indexed: bucket(224, 22620, 'ok'),
        sourceMissingButSearchable: bucket(414, 28745, 'neutral'),
        empty: bucket(165, 0, 'neutral'),
        failed: bucket(0, 0, 'ok'),
        notYetIndexed: bucket(0, 0, 'ok'),
        totalDocumentsWithChunks: 638,
        totalChunks: 51365,
        totalEmbeddedChunks: 51365,
        embeddedFraction: 1,
        knownDocumentIdsMatched: 638,
      },
      index: {
        corpora: [
          { corpus: 'conversation', documents: 638, chunks: 51365, embeddedChunks: given.embeddedPassages, embeds: true },
          { corpus: 'task', documents: 412, chunks: 1400, embeddedChunks: 700, embeds: true },
          { corpus: 'change', documents: 0, chunks: 0, embeddedChunks: 0, embeds: false },
          { corpus: 'commit', documents: 1422, chunks: 1422, embeddedChunks: 0, embeds: false },
          given.hasCode
            ? { corpus: 'code', documents: 1488, chunks: 12186, embeddedChunks: 4210, embeds: true }
            : { corpus: 'code', documents: 0, chunks: 0, embeddedChunks: 0, embeds: true },
        ],
        summaries: {
          written: given.summariesWritten, finishedTasks: 412, awaitingRewrite: 0, writtenWith: [], skipped: 1,
          state: given.summaryState, retryInMs: null, choice: null,
        },
        storageBytes: 3221225472,
      },
    };
  };

  // `drawn` has a map of its own, `building` waits for its first one, and `reading` has said how far its first one is.
  const makeSecondProject = (state) => {
    const isReading = state === 'reading';
    const [documents, chunks] = isReading ? [0, 0] : [10, 900];
    const names = { document: 'm', title: 'Mobile', session: 'm-session', task: 'm-task', signature: 'sig-m' };
    return {
      projectId: 'project-2',
      projection: state === 'drawn' ? makeMap(10, names) : null,
      building: state !== 'drawn',
      buildProgress: isReading ? { pass: 1, stage: 'reading', percent: 63 } : null,
      stale: isReading,
      semanticAvailable: true,
      coverage: {
        indexed: bucket(documents, chunks, 'ok'),
        sourceMissingButSearchable: bucket(0, 0, 'neutral'),
        empty: bucket(0, 0, 'neutral'),
        failed: bucket(0, 0, 'ok'),
        notYetIndexed: bucket(0, 0, 'ok'),
        totalDocumentsWithChunks: documents,
        totalChunks: chunks,
        totalEmbeddedChunks: chunks,
        embeddedFraction: isReading ? 0 : 1,
        knownDocumentIdsMatched: documents,
      },
      index: {
        corpora: [
          { corpus: 'conversation', documents: 10, chunks: 900, embeddedChunks: isReading ? 300 : 900, embeds: true },
          { corpus: 'task', documents: 12, chunks: 30, embeddedChunks: isReading ? 0 : 30, embeds: true },
          ...(isReading ? [] : [{ corpus: 'change', documents: 8, chunks: 8, embeddedChunks: 0, embeds: false }]),
        ],
        summaries: {
          written: 0, finishedTasks: 5, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null,
        },
        storageBytes: 1048576,
      },
    };
  };

  window.__mockPreConfigure((state) => {
    state.config.knowledgeGraph = {
      ...state.config.knowledgeGraph,
      enabled: given.isOn,
      ...(given.hasAgent ? { agent: 'claude', model: 'haiku' } : {}),
      ...(given.hasCode ? { sourceCode: true, indexingEnabled: true, enabled: true } : { sourceCode: false }),
      taskSummaries: given.hasSummaries,
    };
    return {
      knowledgeGraphSnapshot: makeOpenProject(),
      knowledgeGraphProjects: given.projects,
      knowledgeGraphSnapshotsByProject: given.second ? { 'project-2': makeSecondProject(given.second) } : null,
      knowledgeGraphAnswerResult: given.answer,
    };
  });
}

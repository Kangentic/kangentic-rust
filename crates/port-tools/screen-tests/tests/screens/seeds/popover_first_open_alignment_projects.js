(count) => {
  // So many projects with an index, the open one first. The map is not drawn yet, so the menu stands on the page without it.
  const openProject = window.__zustandStores.project.getState().currentProject?.id ?? 'open-project';
  const bucket = (documents, chunks) => ({ documents, chunks, tone: 'ok' });
  const { knowledgeGraph } = window.electronAPI;
  knowledgeGraph.graphProjects = async () => Array.from({ length: count }, (_, index) => ({
    id: index === 0 ? openProject : `sample-project-${index}`, name: index === 0 ? 'Open project' : `Sample project ${index}`,
    conversations: 10 + index, taskRecords: 5, lastActivityMs: 1700000000000 - index * 1000,
  }));
  knowledgeGraph.graphSnapshot = async (projectId) => ({
    projectId: projectId ?? openProject, projection: null, building: false, buildProgress: null, stale: false, semanticAvailable: true,
    coverage: {
      indexed: bucket(10, 100), sourceMissingButSearchable: bucket(0, 0), empty: bucket(0, 0), failed: bucket(0, 0),
      notYetIndexed: bucket(0, 0), totalDocumentsWithChunks: 10, totalChunks: 100, totalEmbeddedChunks: 100, embeddedFraction: 1,
      knownDocumentIdsMatched: 10,
    },
    index: {
      corpora: [{ corpus: 'conversation', documents: 10, chunks: 100, embeddedChunks: 100, embeds: true }],
      summaries: {
        written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null,
      },
      storageBytes: 1048576,
    },
  });
}

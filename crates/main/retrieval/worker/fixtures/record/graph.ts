// The pure half of the map: places, neighbors, regions, their names, and what the index holds.
import { aggregateCoverage } from '../../../../../../src/main/retrieval/graph/coverage-aggregate';
import {
  REGION_SIZE_BANDS, SUMMARY_FILLER, SUMMARY_LABEL_WEIGHT, assignClusters, candidateTerms, chooseClusterCount, labelClusters, selectLabelTerms,
} from '../../../../../../src/main/retrieval/graph/cluster-labels';
import { buildSimilarityEdgesByQuantile, computeCosineNeighbors } from '../../../../../../src/main/retrieval/graph/neighbor-edges';
import {
  addVectorInto, createMeanPoolAccumulator, createSeededRandom, embedNeighborGraph, finalizeMeanPool, fitLayoutToPercentileBoxN, setDocumentSum,
} from '../../../../../../src/main/retrieval/graph/projection-math';
import { nameRegions, parseStoredRegionNames, regionNamesCurrent, regionNamesUsable, withRegionNames } from '../../../../../../src/main/retrieval/graph/region-names';

type Granularity = 'coarse' | 'balanced' | 'fine';

const random = createSeededRandom(77);
const spread = (scale: number) => Math.round((random() - 0.5) * scale * 1000) / 1000;
/** Rows around centers of their own, the way conversations about one thing are. */
const planted = (rows: number, clusters: number, width: number, noise = 0.6): number[][] => {
  const centers = Array.from({ length: clusters }, () => Array.from({ length: width }, () => spread(4)));
  return Array.from({ length: rows }, (_, row) => centers[row % clusters].map((value) => value + spread(noise)));
};

const pool = (dimensions: number, documents: Array<[string, number[], number]>) => {
  const accumulator = createMeanPoolAccumulator(dimensions);
  for (const [key, sum, count] of documents) setDocumentSum(accumulator, key, new Float64Array(sum), count);
  return finalizeMeanPool(accumulator);
};
const normalized = (vectors: number[][]) => pool(vectors[0]?.length ?? 1, vectors.map((vector, row) => [String(row).padStart(4, '0'), vector, 1]));

interface LayoutInput { epochs?: number; negativeSamples?: number; seed?: number; components?: number; initial?: { points: number[]; components: number } }

/** Every stage of the map in a row, as the pass runs them. */
const map = (vectors: number[][], options: LayoutInput) => {
  const { matrix, rowCount, dimensions } = normalized(vectors);
  const neighbors = computeCosineNeighbors(matrix, rowCount, dimensions, 10);
  const { initial, ...rest } = options;
  const layout = embedNeighborGraph(neighbors, rowCount, { ...rest, ...(initial && { initial: { ...initial, points: new Float32Array(initial.points) } }) });
  return { neighbors, layout: [...layout], fitted: [...fitLayoutToPercentileBoxN(layout, rowCount, options.components ?? 2)] };
};

const regions = (points: number[], components: number) => {
  const placed = new Float32Array(points);
  const rowCount = points.length / components;
  return (['coarse', 'balanced', 'fine'] as Granularity[]).map((granularity) => {
    const count = chooseClusterCount(rowCount, placed, components, REGION_SIZE_BANDS[granularity]);
    return [count, [...assignClusters(placed, rowCount, count, components).clusterOf]];
  });
};

const label = (clusterOf: number[], clusterCount: number, titles: string[], points: number[], components: number, summaries: string[] | null) =>
  labelClusters({ clusterOf: new Int32Array(clusterOf), clusterCount }, titles, new Float32Array(points), components,
    summaries ? { texts: summaries, weight: SUMMARY_LABEL_WEIGHT, stopWords: SUMMARY_FILLER } : undefined);

const WORDS = ['relay', 'phone', 'board', 'terminal', 'column', 'drag', 'fix', 'the', 'Worktree', 'GitHub', 'login', 'usage', 'dialog', 'session', 'resume', 'theme', 'of', 'WebGL', 'renderer', 'queue'];
const title = (row: number) => Array.from({ length: 3 + (row % 4) }, () => WORDS[Math.floor(random() * WORDS.length)]).join(row % 7 === 0 ? ', ' : ' ');
const scattered = (rows: number, clusters: number, components: number) => planted(rows, clusters, components, 0.8).flat();
const labelled = (rows: number, clusters: number, components: number, summaries: boolean) => [
  Array.from({ length: rows }, (_, row) => row % clusters), clusters + 1, Array.from({ length: rows }, (_, row) => title(row)), scattered(rows, clusters, components), components,
  summaries ? Array.from({ length: rows }, (_, row) => `Adding ${title(row + 1)} to the app. ${title(row)}`) : null,
];

const node = (row: number, more: object = {}) => ({
  docKey: `conversation::d${row}`, x: Math.round(random() * 1000) / 1000, y: Math.round(random() * 1000) / 1000, z: 0.1 * (row % 3), chunkCount: 1, title: title(row), sessionId: null, taskId: `t${row}`, displayId: row,
  agent: 'claude', model: null, effort: null, durationMs: null, costUsd: null, tokens: null, lastActivityMs: null, outcome: null, clusters: { coarse: row % 2, balanced: row % 3, fine: row % 12 }, ...more,
});
const region = (id: number) => ({ id, label: `own ${id}`, x: 0, y: 0, z: 0, size: 1 });
const projection = (rows: number, more: object = {}) => ({
  nodes: [node(0, { title: null, taskId: null }), node(1, { clusters: {} }), ...Array.from({ length: rows }, (_, row) => node(row + 2))],
  clusterings: ([['coarse', 2], ['balanced', 3], ['fine', 13]] as Array<[Granularity, number]>).map(([granularity, count]) => ({ granularity, regions: Array.from({ length: count }, (_, id) => region(count - 1 - id)) })),
  edges: [], nodeNeighbors: [], signature: 'm:1:1', modelTag: 'm', dimensions: 2, storageBytes: 1, builtAt: '2026-12-24T09:08:07.654Z', ...more,
});
const MAP = projection(30);
const SUMMARIES = Object.fromEntries(Array.from({ length: 28 }, (_, row) => [`t${row}`, `Adding ${title(row)} and ${title(row + 3)}.`]));
const stored = (more: object = {}) => ({ signature: 'm:1:1', labellerVersion: 3, summaries: '2:x', names: { coarse: { 0: 'phone', 1: 'board' }, fine: { 11: 'late', 2: 'two' } }, ...more });

const state = (docId: string, status: string, corpus = 'conversation') => ({ corpus, docId, status });
const totals = (docId: string, chunkCount: number, embeddedCount = chunkCount, corpus = 'conversation') => ({ corpus, docId, chunkCount, embeddedCount });

const logs = Array.from({ length: 1500 }, (_, index) => 1 + (1 + (index % 60)) / (1 + Math.floor(index / 60)));

export default {
  log: { call: (values: number[]) => values.map((value) => Math.log(value)), inputs: [[logs], [[1, 2, 3, 4, 9, 1.0000001, 0.75, Math.SQRT2, 1e300, 5e-300, Math.PI, 1.5, 6, 81]]] },
  'random-numbers': { call: (seed: number) => { const next = createSeededRandom(seed); return Array.from({ length: 40 }, next); }, inputs: [[0], [1], [0x5eed1234], [0xffffffff]] },
  'add-vector': {
    call: (sum: number[], vector: string[]) => { const total = new Float64Array(sum); return [addVectorInto(total, new Float32Array(vector.map(Number))), [...total]]; },
    inputs: [[[1, 2], ['0.1', '0.2']], [[1, 2], ['1']], [[1, 2], ['1', 'NaN']], [[1, 2], ['Infinity', '1']], [[1, 2], ['1', '-Infinity']], [[], []]],
  },
  'mean-pool': {
    call: (dimensions: number, documents: Array<[string, number[], number]>) => { const { docKeys, matrix, chunkCounts } = pool(dimensions, documents); return { docKeys, matrix: [...matrix], chunkCounts }; },
    inputs: [
      [2, [['b', [3, 4], 1], ['a', [0.3, 0.1], 3], ['\u{1F600}', [1, 1], 2], ['\uFB01', [1, 2], 2]]], [2, []], [0, []],
      [2, [['zero', [0, 0], 4], ['wide', [1, 2, 3], 1], ['none', [1, 2], 0], ['a', [1, 0], 1], ['a', [0, 1], 2], ['huge', [1e300, 1e300], 1]]],
      [3, planted(9, 2, 3).map((vector, row) => [`d${row}`, vector, row + 1])],
    ],
  },
  map: {
    call: map,
    inputs: [
      [planted(40, 4, 6), { components: 3 }], [planted(24, 3, 5), {}], [planted(24, 3, 5), { seed: 9, epochs: 30, negativeSamples: 2, components: 3 }], [planted(60, 6, 8, 2), { components: 3 }],
      [planted(1, 1, 3), { components: 3 }], [planted(2, 1, 3), { components: 3 }], [planted(3, 3, 3), { epochs: 0 }], [[], { components: 3 }],
      [Array.from({ length: 8 }, () => [1, 0]), { components: 3 }], [[[1, 0], [1, 0], [0, 1], [0, 0], [0, 1]], { components: 2 }],
      [planted(12, 3, 4), { components: 3, epochs: 40, initial: { points: scattered(12, 3, 2), components: 2 } }],
      [planted(6, 2, 4), { components: 2, epochs: 20, initial: { points: scattered(6, 2, 3), components: 3 } }],
      // Everything starts at one place, so nothing can pull and pushing has no direction.
      [planted(6, 2, 4), { components: 2, epochs: 20, initial: { points: Array(12).fill(0.25), components: 2 } }],
      [planted(6, 2, 4), { components: 3, epochs: 20, initial: { points: [1, 2, 3], components: 2 } }],
    ],
  },
  'fit-layout': {
    call: (points: number[], components: number) => [...fitLayoutToPercentileBoxN(new Float32Array(points), points.length / components, components)],
    inputs: [[[], 3], [[5, 6, 7], 3], [[1, 1, 1, 1], 2], [[...scattered(70, 5, 3), 900, 900, 900, -900, -900, -900], 3], [[0, 0, 1, 10, 0.5, 5], 2]],
  },
  neighbors: {
    call: (vectors: number[][], count: number, from: number, to: number) => { const { matrix, rowCount, dimensions } = normalized(vectors); return computeCosineNeighbors(matrix, rowCount, dimensions, count, from, to); },
    inputs: [[planted(12, 3, 3), 3, 0, 12], [planted(12, 3, 3), 4, 5, 90], [planted(4, 2, 2), 0, 0, 4], [planted(4, 2, 2), 9, 0, 4], [planted(1, 1, 2), 3, 0, 1], [Array.from({ length: 6 }, (_, row) => [1, row % 2]), 3, 0, 6]],
  },
  'similarity-edges': {
    call: (vectors: number[][], count: number, keep: number) => { const { matrix, rowCount, dimensions } = normalized(vectors); return buildSimilarityEdgesByQuantile(computeCosineNeighbors(matrix, rowCount, dimensions, count), keep); },
    inputs: [0.4, 0.01, 1, 2, 0, -1, 0.5].map((keep) => [planted(9, 3, 3), 4, keep]).concat([[Array.from({ length: 6 }, (_, row) => [1, row % 2]), 3, 0.4], [[], 3, 0.4], [planted(1, 1, 2), 3, 0.4]] as never),
  },
  regions: {
    call: regions,
    inputs: [[scattered(120, 7, 3), 3], [scattered(50, 3, 2), 2], [scattered(5, 1, 3), 3], [scattered(6, 2, 3), 3], [scattered(1, 1, 3), 3], [[], 3], [scattered(260, 30, 3), 3], [Array(90).fill(0.5), 3], [scattered(1900, 60, 2), 2]],
  },
  'candidate-terms': {
    call: candidateTerms,
    inputs: [
      '', '   ', 'Fix the GitHub login', 'fixTerminalScrollbackLoss', 'WebGL and WebGPU, then DirectML', 'MyGitHub xGitHubx GitHub2 OpenCode/TypeScript', 'Relay drops. Phone reconnects', 'Relay (phone) - board', 'add new task', 'fix board',
      '2026 plan 404 pages', 'a to be or', 'r\u00e9sum\u00e9 upload', '\u{1F600} emoji picker', 'one\u00a0two\ufeffthree\u0085four', 'HTTPServer2Go', 'agent-stats page', 'ab cde fg hij', 'ΟΔΟΣ İstanbul Straße', 'Keep: terminal; colors\nresume  session\t ',
    ].map((text) => [text]),
  },
  'label-terms': {
    call: (terms: string[]) => selectLabelTerms(terms.map((term) => ({ term, score: 1 }))),
    inputs: [[[]], [['relay phone', 'relay', 'board', 'phone', 'column', 'drag']], [['a very long term that alone is over the limit', 'x']], [['terminal scrollback', 'conversation index', 'tag']], [['terminal scrollback', 'board colum', 'tag']], [['terminal scrollback', 'board column', 'tag']]],
  },
  labels: {
    call: label,
    inputs: [
      labelled(40, 4, 3, false), labelled(40, 4, 3, true), labelled(24, 5, 2, true), labelled(3, 1, 3, false), labelled(7, 7, 3, true), [[], 0, [], [], 3, null],
      [[0, 0, 1, 1], 2, ['', 'the of', 'relay'], [0, 0, 1, 1, 2, 2, 3, 3], 2, null], [[0, 0, 0, 1, 1, 1], 2, ['relay', 'relay', 'relay', 'relay', 'board', 'board'], Array(18).fill(1), 3, null],
      // Scores that are equal on paper: three times the logarithm of 3 and one and a half times that of 9.
      [[0, 0, 0, 0, 0, 0, 0, 0], 1, ['alpha beta', 'alpha gamma', 'beta gamma', 'delta', 'delta', 'epsilon', 'epsilon', 'zeta'], Array(24).fill(0.1), 3, null],
    ],
  },
  'name-regions': {
    call: (map: typeof MAP, granularity: Granularity, summaries: Record<string, string> | null) => JSON.stringify(nameRegions(map as never, granularity, summaries && new Map(Object.entries(summaries)))),
    inputs: [...(['coarse', 'balanced', 'fine'] as Granularity[]).flatMap((granularity) => [[MAP, granularity, null], [MAP, granularity, SUMMARIES]]), [projection(4, { clusterings: [] }), 'fine', null], [projection(0, { nodes: [] }), 'fine', null]],
  },
  'stored-names': {
    call: (raw: string | null, map: typeof MAP, summaries: string) => {
      const names = parseStoredRegionNames(raw ?? undefined);
      return [names !== null, regionNamesUsable(names, map.signature, summaries), regionNamesCurrent(names, map.signature, summaries), withRegionNames(map as never, names, summaries).clusterings];
    },
    inputs: [
      ...[stored(), stored({ summaries: 'off' }), stored({ signature: 'm:2:2' }), stored({ labellerVersion: 2 }), stored({ names: {} }), { ...stored(), labellerVersion: undefined }].flatMap((names) => ['2:x', '3:y', 'off'].map((summaries) => [JSON.stringify(names), projection(1), summaries])),
      ...[null, '', '{', 'null', '7', '[]', '{}', JSON.stringify(stored({ names: null })), JSON.stringify(stored({ names: undefined })), JSON.stringify(stored({ signature: 5 })), JSON.stringify(stored({ summaries: null })), JSON.stringify(stored({ names: 'x' })),
        // What no version wrote, read as far as it goes.
        ...[{ names: ['a', 'b'] }, { names: { coarse: null, fine: { 2: 'two' } } }, { names: { odd: { 0: 'x' }, coarse: { 0: 'phone' } } }, { names: { coarse: { 0: null, 1: 'board', x: 'no id' } } }, { labellerVersion: '3' }, { labellerVersion: null }].map((more) => JSON.stringify(stored(more)))].map((raw) => [raw, projection(1), '2:x']),
    ],
  },
  coverage: {
    call: (indexState: never, chunkTotals: never, knownDocumentIds: string[]) => aggregateCoverage({ indexState, chunkTotals, knownDocumentIds }),
    inputs: [
      [[], [], []], [[state('a', 'missing-source'), state('b', 'ok'), state('c', 'unsupported'), state('d', 'error'), state('e', 'missing-source'), state('f', 'ok')], [totals('a', 5), totals('b', 7, 3), totals('c', 2, 0), totals('f', 0)], ['a', 'b', 'g', 'h']],
      [[], [totals('a', 3), totals('b', 4, 1)], ['a']], [[state('a', 'ok')], [totals('a', 3), totals('a', 9, 1), totals('a', 2, 2, 'command_terminal'), totals('x', 2, 2, 'command_terminal'), totals('x', 5, 2)], ['a', 'x', 'session-1']],
      [[state('a', 'ok'), state('a', 'ok', 'command_terminal')], [totals('a', 1)], []], [[state('a', 'error')], [], []],
    ],
  },
};

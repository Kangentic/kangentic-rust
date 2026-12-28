// What a seed writes to a database is tested against a real one in tests/recordings, because a recording has
// none. Most originals look at files as they load, so they load inside the case.
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import {
  CHUNK_NOISE, CLUSTER_NOISE, buildClusterCentroids, createSeededRandom, jitterUnitVector, pendingChunkCounts,
} from '../../../../src/devtools/main/seed-knowledge-graph-vectors';

const files = { '/config/index.db': '' };
const versions = [false, true];

function vectors(seed: number, dimensions: number) {
  const random = createSeededRandom(seed);
  const numbers = [random(), random(), random()];
  const centroids = buildClusterCentroids(2, dimensions, random);
  const document = jitterUnitVector(centroids[1], CLUSTER_NOISE, random);
  const chunk = jitterUnitVector(document, CHUNK_NOISE, random);
  return [numbers, centroids.map((centroid) => Array.from(centroid)), Array.from(document), Array.from(chunk)];
}

async function chunkText(cluster: number, document: number, seq: number, seed: number): Promise<string[]> {
  // @ts-expect-error The recorder exports these too.
  const { makeChunkText, sha1 } = await import('../../../../src/devtools/main/seed-knowledge-graph');
  const text = makeChunkText(cluster, document, seq, createSeededRandom(seed));
  return [text, sha1(text)];
}

async function gitTexts(index: number) {
  const {
    // @ts-expect-error The recorder exports these too.
    bigFile, notesMarkdown, changelogMarkdown, removedMarkdown, historySharedFile, stagedModRevision, iconSvg,
  } = await import('../../../../src/devtools/main/seed-git-changes');
  const both = (text: (index: number, mutate: boolean) => string) => versions.map((mutate) => text(index, mutate));
  return [
    both(bigFile), both(notesMarkdown), both(changelogMarkdown), removedMarkdown(index),
    [1, 2, 3, 4].map((revision) => historySharedFile(revision, index)),
    [1, 2].map((revision) => stagedModRevision(revision, index)),
    versions.map((mutate) => iconSvg(mutate)),
  ];
}

/** The size and a hash of the pixels, because a PNG is packed another way by every library. */
function pixels(png: Buffer): [number, number, string] {
  const [width, height] = [png.readUInt32BE(16), png.readUInt32BE(20)];
  const packed = png.subarray(41, 41 + png.readUInt32BE(33));
  const rows = zlib.inflateSync(packed);
  const row = width * 4 + 1;
  const hash = crypto.createHash('sha1');
  for (let y = 0; y < height; y++) hash.update(rows.subarray(y * row + 1, (y + 1) * row));
  return [width, height, hash.digest('hex')];
}

async function gitPictures() {
  // @ts-expect-error The recorder exports these too.
  const { heroScreenshot, logoImage } = await import('../../../../src/devtools/main/seed-git-changes');
  return [heroScreenshot('before'), heroScreenshot('after'), logoImage()].map(pixels);
}

async function conversationLines(turns: number, run: number, start: number): Promise<string[]> {
  const { generateSyntheticClaudeJsonlLines } = await import('../../../../src/devtools/main/seed-large-conversation');
  return generateSyntheticClaudeJsonlLines(turns, run, start);
}

async function usageProfile(chance: number) {
  // @ts-expect-error The recorder exports these too.
  const { pickProfile, pickEffort } = await import('../../../../src/devtools/main/seed-usage-data');
  const real = Math.random;
  Math.random = () => chance;
  try {
    const profile = pickProfile();
    return [profile.agent, profile.modelId, profile.modelDisplayName, profile.costPerMTokens, pickEffort(profile)];
  } finally {
    Math.random = real;
  }
}

export default {
  'seed-vectors': { call: vectors, inputs: [[0x9e3779b9, 48], [0, 7], [1, 33], [4_294_967_295, 16]] },
  'pending-chunk-counts': {
    call: pendingChunkCounts,
    inputs: [[[3, 4, 5], 0], [[3, 4, 5], 2], [[3, 4, 5], 5], [[3, 4, 5], 100], [[], 5], [[0, 2], 1]],
  },
  'seed-chunk-text': { call: chunkText, files, inputs: [[0, 0, 0, 1], [5, 239, 11, 2], [2, 17, 3, 0x9e3779b9]] },
  'seed-git-texts': { call: gitTexts, files, platform: 'linux', inputs: [[1], [12]] },
  'seed-git-pictures': { call: gitPictures, files, platform: 'linux', inputs: [[]] },
  'seed-conversation-lines': {
    call: conversationLines,
    files,
    platform: 'linux',
    now: '2026-11-05T12:34:56.789Z',
    inputs: [[45, 1, 0], [10, 2, 195], [3, 1, 399], [0, 1, 0], [1, 1, 120]],
  },
  'seed-usage-profile': {
    call: usageProfile,
    files,
    platform: 'linux',
    inputs: [0, 0.2, 0.4, 0.5, 0.51, 0.7, 0.71, 0.85, 0.9, 0.95, 0.951, 0.999].map((chance) => [chance]),
  },
};

// Cutting source files and tasks into the passages that are embedded. No model runs here.
import { codeChunks } from '../../../src/main/retrieval/code/code-record';
import { taskRecordChunks, type TaskRecordSource } from '../../../src/main/retrieval/task/task-record';
import type { ChunkInput } from '../../../src/main/retrieval/types';
import { read, speedCase } from '../kit';

const { files, tasks } = JSON.parse(read('records.json')) as { files: Array<{ path: string; text: string }>; tasks: TaskRecordSource[] };
/** Each hash is over the text of its passage, so their starts say that the cuts are the same. */
const cuts = (passages: ChunkInput[]): string => `${passages.length} ${passages.reduce((sum, { tokenEstimate }) => sum + tokenEstimate, 0)} ${passages.map(({ contentHash }) => contentHash.slice(0, 4)).join('')}`;

export default (async (): Promise<void> => {
  await speedCase('cut 5 source files into passages', () => files.flatMap(({ path, text }) => codeChunks(path, text)), cuts);
  await speedCase('cut 200 tasks into passages', () => tasks.flatMap((task) => taskRecordChunks(task)), cuts);
})();

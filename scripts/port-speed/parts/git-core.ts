// The original's half of the part `git-core`: reading what git printed for a large repository, and two whole reads of
// one. The time of git itself is on the clock and not in the processor time, which is this process's own.
import childProcess from 'node:child_process';
import path from 'node:path';
import { parseBlamePorcelain } from '../../../src/main/git/blame';
import { getCommitGraph, parseCommitGraphLog } from '../../../src/main/git/commit-graph';
import { DiffService } from '../../../src/main/git/diff-service';
import { parseDiffStatSummary, parseStatusSummary } from '../../../src/main/git/git-client';
import { inputFolder, read, speedCase } from '../kit';

const repository = path.join(inputFolder, 'repository');
const input = { projectPath: repository, baseBranch: 'main' };
// A new service for each, because one keeps where the branch began.
const diffFiles = () => new DiffService(repository).getDiffFiles(input);

// `spawn`, `execFile` and `exec` all start their program here. An answer is asked for after the first call.
let started = 0;
const child = (childProcess.ChildProcess as unknown as { prototype: { spawn: (options: object) => unknown } }).prototype;
const startChild = child.spawn;
child.spawn = function counted(options) { started += 1; return startChild.call(this, options); };

export default (async (): Promise<void> => {
  const [status, stat, log, blame] = ['status.txt', 'stat.txt', 'log.txt', 'blame.txt'].map(read);
  await speedCase('read the status of 5,000 files', () => parseStatusSummary(status), ({ files, not_added: added }) => `${files.length} ${added.length} ${files[1].path}`);
  await speedCase('read the diff stat of 5,000 files', () => parseDiffStatSummary(stat), ({ files, insertions, deletions }) => `${files.length} ${insertions} ${deletions} ${files[0].file}`);
  await speedCase('read a log of 5,000 commits', () => parseCommitGraphLog(log), (commits) => `${commits.length} ${JSON.stringify(commits).length}`);
  await speedCase('read the blame of 12,000 lines', () => parseBlamePorcelain(blame), (lines) => `${lines.length} ${JSON.stringify(lines).length}`);
  await speedCase('list the files a branch changed, with git', diffFiles, ({ files, totalInsertions, totalDeletions }) => `${files.length} ${totalInsertions} ${totalDeletions}, ${started} programs started`);
  started = 0;
  await speedCase('draw the commit graph, with git', () => getCommitGraph(input), (graph) => `${graph.commits.length} ${JSON.stringify(graph).length}, ${started} programs started`);
})();

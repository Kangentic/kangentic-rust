// The original's half of the part `git-worktrees`: what git says about the state of a checkout.
import { parsePorcelainStatus } from '../../../src/main/git/work-state';
import { read, speedCase } from '../kit';

const status = read('status.txt');

export default (async (): Promise<void> => {
  await speedCase('read the state of 5,000 changed files', () => parsePorcelainStatus(status), ({ branch, upstream, uncommittedFileCount, stagedFileCount }) => `${branch} ${upstream} ${uncommittedFileCount} ${stagedFileCount}`);
})();

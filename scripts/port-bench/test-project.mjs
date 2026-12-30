/**
 * What the project of a test window is called: what the script does, and the task that it runs for, such as `speed-test-145`.
 * The windows of several tasks can be open at once, and the project's name is what tells them apart.
 */
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const checkoutOfThis = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/** The folder of a worktree is the number of its task, or a name such as `spare_1a2b`. Any other checkout adds nothing. */
export function testProjectName(what, checkout = checkoutOfThis) {
  const worktrees = path.dirname(checkout);
  const isWorktree = path.basename(worktrees) === 'worktrees' && path.basename(path.dirname(worktrees)) === '.kangentic';
  return isWorktree ? `${what}-${path.basename(checkout)}` : what;
}

/** What a script does. Those that drive or compare windows are named after themselves, and all others measure. */
export function purposeOf(script) {
  const name = path.basename(script ?? '').replace(/\.[^.]+$/, '');
  return /^(board|compare|drive)\b/.test(name) ? name : 'speed-test';
}

/** The name for the script that runs now. It stays the same for as long as that runs. */
export const testProjectOfThisRun = () => testProjectName(purposeOf(process.argv[1]));

/** Names the project that the app makes by itself at a first start (`crates/main/core/src/desk.rs`). */
export const firstProject = () => ({ KANGENTIC_TEST_PROJECT: testProjectOfThisRun() });

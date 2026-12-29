# Worktrees

## Lifecycle

* [Worktree lifecycle](worktree-lifecycle.md) - How a task's worktree is named (branch and numeric folder), which base branch wins, the skip reasons and written creation errors, how hooks and settings reach the session, what each column move and cleanup does to the worktree, how a Done move sets it aside and deletes it while no init script runs, and the background fetch scheduler.
* [Worktree creation](worktree-creation.md) - The per-project git queue with USER and BACKGROUND priorities, removal profiles and the creation registry, then the creation steps from fetch and worktree add to the Post-Worktree Script, the agent starting while that script runs (prompt held, or the script in the background), the spare worktree made ahead of time that a task takes, core.longpaths, sparse-checkout of .claude/commands and node_modules linking.

* [Git actions](git-actions.md) - The state behind the Changes button's badge and the Changes panel's line (what counts as not pushed, where a push goes, a fork PR's push and pull), the Done move's unpushed-commit count, Commit, Push, Pull from pull request and Create pull request run by Kangentic, whole-file stage, unstage and discard, which failures go to the agent and which to a toast, and how the Automation agent drafts a message.

## Process cleanup

* [Process reaping](process-reaping.md) - How a terminal transition kills a task's leftover processes by KANGENTIC_TASK_ID tag and directory, what the reap spares, Windows pid reuse, the per-platform readers, the WSL reap, the leftover toast and list, and the removal-failure backstop.

## Tests

* [Worktree test coverage](test-coverage.md) - Which Rust tests cover worktree creation, setup, spare worktrees, removal and the deferred delete, the git queue, base branch resolution, the fetch scheduler, folder trust, hooks, the session queue and process reaping.

---
type: Reference
title: Worktree lifecycle
description: How a task's worktree is named (branch and numeric folder), which base branch wins, the skip reasons and written creation errors, how hooks and settings reach the session, what each column move and cleanup does to the worktree, how a Done move sets it aside and deletes it while no init script runs, and the background fetch scheduler.
tags: [worktrees, git, branches, cleanup]
sources:
  - resource: crates/main/git/worktrees/src/worktree_manager.rs
  - resource: crates/main/git/core/src/worktree/task_worktree_folder.rs
  - resource: crates/main/git/core/src/history/base_branch.rs
  - resource: crates/main/git/core/src/history/base_ref.rs
  - resource: crates/main/git/core/src/process/git_checks.rs
  - resource: crates/main/git/worktrees/src/git/git_fetch_scheduler.rs
  - resource: crates/main/git/core/src/process/fetch_throttle.rs
  - resource: crates/shared/domain/src/utils/slugify.rs
  - resource: crates/shared/domain/src/git.rs
  - resource: crates/shared/domain/src/git/worktree_refusals.rs
  - resource: crates/main/ipc/session-handlers/src/task_branch.rs
  - resource: crates/main/ipc/task-lifecycle/src/worktrees/task_git.rs
  - resource: crates/main/transition-engine/session-startup/src/missing_worktree.rs
  - resource: crates/main/transition-engine/engine/src/cleanup/resource_cleanup.rs
  - resource: crates/main/transition-engine/engine/src/cleanup/orphan_worktree_facts.rs
  - resource: crates/main/git/worktrees/src/create/worktree_task_mark.rs
  - resource: crates/main/agent/common/src/shared/git_file_pointer.rs
  - resource: crates/main/ipc/task-lifecycle/src/cleanup/session_folders.rs
  - resource: crates/main/git/worktrees/src/removal/removed_worktrees.rs
  - resource: crates/main/git/worktrees/src/removal/refused_copies.rs
  - resource: crates/main/git/worktrees/src/removal/access_rules.rs
  - resource: crates/main/git/worktrees/src/removal/removal_block.rs
  - resource: crates/main/git/worktrees/src/create/node_modules_link.rs
  - resource: crates/main/git/worktrees/src/removal/remove_folder_within_budget.rs
  - resource: crates/main/ipc/task-lifecycle/src/projects/project_folder_removal.rs
  - resource: crates/main/git/worktrees/src/removal/project_ownership.rs
  - resource: crates/main/git/worktrees/src/removal/project_ownership/set_aside.rs
  - resource: crates/main/mobile-bridge/relay/src/uploads/sweep.rs
  - resource: crates/main/git/worktrees/src/create/spare_worktree.rs
  - resource: crates/main/startup/src/worktree_task.rs
  - resource: crates/main/startup/src/windows/app_window.rs
    title: The window title
  - resource: crates/app/src/tooling/preview/window.rs
  - resource: crates/main/ipc/task-handlers/src/projects/directory_move.rs
  - resource: crates/renderer/utils/text/src/tasks/worktree_placement.rs
  - resource: crates/main/agent/adapters/claude/adapter/src/claude/launch/hook_manager.rs
  - resource: crates/shared/types/src/tasks.rs
    title: WorktreeSkipReason
---
# Worktree lifecycle

Each task gets its own git worktree so agents work in isolation. Multiple agents can run in parallel without conflicting on the working tree.

`crates/main/git/worktrees/src/worktree_manager.rs` handles creation, cleanup, and branch management.

## Branch Naming

Format: `{slug}-{taskId8}`, whatever the base branch (`compute_auto_branch_name` in
`crates/shared/domain/src/utils/slugify.rs`).

- `slug` - the task title, lowercased, each run of non-alphanumerics turned into one hyphen,
  hyphens trimmed from both ends, cut to 20 characters, then trailing hyphens trimmed again
  (`slugify`); `task` when nothing is left
- `taskId8` - first 8 characters of the task UUID

Example: `fix-auth-bug-a1b2c3d4`.

Custom branch names (set per-task) are used as the branch verbatim.

The base branch is not part of the name. Nothing reads it from there: the task row stores it in
`base_branch`, the worktree records it as `kangentic.baseBranch` (see Base Branch Resolution
below), and `/pull-request` targets that config value. A task on a non-default base used to get the
base as a folder, `{flattenedBase}/{slug}-{taskId8}`, with any `/` in the base replaced by `-`.
That broke every base without a `/` in its name. Git stores a ref as a file, so `develop/fix-...`
cannot exist next to a `develop` branch. `worktree add` refused it when `develop` was checked out
locally. When `develop` was only on the remote, the worktree was created but the push was rejected
with `refname conflict`. Branches named that way are still recognized as auto-generated
(`is_auto_generated_branch`). A title edit renames one into the current form, under the same
conditions as any title-edit rename: the task has no linked PR, its worktree is on disk, and its
agent is not mid-turn.

## Worktree Directory Naming

Worktree directory: `<project>/.kangentic/worktrees/{display_id}/` - always flat, and named for the
task's `display_id` (the `#N` shown on its card), independent of the branch. A first creation that
finds another installation's worktree at that number takes `{display_id}-{taskId8}` (below).

The directory used to be `{slug}-{taskId8}`. Kangentic's own contribution to the path was therefore
about 49 characters (`\.kangentic\worktrees\` plus a folder name of up to 28), with the
title-derived slug as the larger and unbounded half. The numeric name takes that to about 24: the
`\.kangentic\worktrees\` prefix remains, and only the folder name shrank. It is also strictly more
stable, because the old name was derived from the task title, so renaming a task changed the folder
it would be recreated in.

How much that matters in practice is measured in
[Windows MAX_PATH is mostly not the wall people expect](../../platforms/windows.md#windows-max_path-is-mostly-not-the-wall-people-expect), which
also records why there is no path-length warning and no configurable worktree root. In short: a
shorter root does help a native Windows toolchain, but it can never be a guarantee, because
Kangentic controls neither the project's own location nor how deep a build runs beneath it. The
naming change is worth making on its own merits (stability, see below); treat the path saving as a
bonus rather than a fix.

### The folder is chosen once and never changes

`tasks.worktree_folder` records the directory name for the life of the task.

- Non-null: used verbatim. This covers every worktree created before the numeric scheme, which
  keeps its legacy `{slug}-{taskId8}` name. Nothing on disk is ever renamed or relocated.
- Null: the folder is `String(display_id)`, or `{display_id}-{taskId8}` when another installation's
  worktree holds the number, and the caller persists it via
  `record_worktree` of the task repository, which writes path, branch, folder, and the base the worktree
  was observed to be cut from, in one transaction. That last one is omitted rather than nulled
  when the caller cannot observe it, so a reattach to an existing branch cannot erase a base an
  earlier real creation recorded.
- Invariant: whenever `worktree_path` is non-null,
  `path.basename(worktree_path) === worktree_folder`.

This is load-bearing rather than cosmetic. Moving a task to Done nulls `worktree_path`, so moving it
back out is a **fresh creation**. If it landed at a different path, the agent's transcript would be
orphaned (Claude keys it by a slug of the cwd, so `--resume` reports "No conversation found"). The
browser cookie jar is no longer a reason here: it is keyed by task identity
(`browser_partition_for_task`), so a path change cannot drop it - only the transcript keeps this
invariant.

For a task that predates the column and has already been through Done, both `worktree_path` and
`worktree_folder` are null. `recover_legacy_worktree_folder` recovers the original name
from the task's most recent `sessions.cwd`, accepting it only when it is a **direct child of that
project's own worktrees root**. The anchor matters: Kangentic can be opened *at* a worktree path, so
a project root can itself contain `.kangentic/worktrees/`, and a bare marker search would hand a
task that never had a worktree the enclosing worktree's name - permanently, since the column is
write-once. The migration deliberately does not attempt this, because it receives only the database
handle and has no project path to anchor against.

Two installations can share a folder and number their tasks alike, so `{display_id}` can hold the
other one's worktree. The host script marks each worktree with its task's id (`kangentic-task`, in its
git admin folder). A first creation on this computer that finds a mark naming another task, or one it
cannot read, takes `{display_id}-{taskId8}` (`avoid_folder_of_another_task`,
`crates/main/git/worktrees/src/create/worktree_task_mark.rs`). A task already pinned to such a folder refuses the start.

A project on an SSH host differs in two ways. The host picks `{display_id}` or `{display_id}-{taskId8}` and the caller records the one it
answers with. And a To Do reset clears the name (`clear_worktree_folder`, only while
`worktree_path` is null), so a task whose folder turned out to be another task's can start again in a
new one. The reset deleted the task's sessions, so no conversation is filed under the old path. See
[Worktrees on a host](../../platforms/ssh-remote.md#worktrees-on-a-host).

One more shape: a task that adopted a [spare worktree](worktree-creation.md#the-spare-worktree)
keeps the spare's folder, `spare_<8 hex>`, for good. A spare without an init script moves
to the task's own folder instead when git allows it. 0.74.0 gave no spare to a project without a script.
It is written like any other, through `record_worktree`, so the invariant above holds.

So the app that has the task never reads its number off the folder's name first. It looks for the task row that
records the worktree's path (`crates/main/startup/src/worktree_task.rs`), and falls
back to a numeric folder's display number and a legacy folder's id prefix only when no row that
records the path has a title. `get_current_task` matches the path itself.

Only the window of a `/preview` names a task in its title: `#<N> - <title>`, with no app name in front. A preview has a
data folder of its own, which does not hold the task. So the window reads the label from a file that the skill writes into the
worktree (`task_of_window` in `crates/app/src/tooling/preview/window.rs`, see
[Previews](../../contributing/rust-app.md#previews)). Every other window is called "Kangentic Port", in a worktree too. The title that
0.74.0 builds from the task row (`computed_window_title` in `crates/main/startup/src/windows/app_window.rs`) is worked out and
not shown.

Numeric folders are unique per project, not globally: everything here is project-scoped (per-project
database, per-project worktrees directory). `display_id` never recycles, so a deleted task's number
is never handed to a new task that could then adopt its leftover directory.

## Base Branch Resolution

The configured base branch is checked in priority order:

1. Task's `base_branch` field (per-task override). An empty string is treated as not set (falls
   through to source 2), not as an explicit, guaranteed-unresolvable candidate.
2. `kangentic.json` `defaultBaseBranch` (team-shared, overridable via `kangentic.local.json`)
3. `config.git.defaultBaseBranch` (per-user fallback, defaults to `main`)

`kangentic_register_project` writes source 3 for the project it registers, from its `baseBranch`
argument, else `kangentic.json`, else the checked-out branch, else `main`.

There is no per-automation override. The retired `create_worktree` action carried a `baseBranch`
in its config; automations do not create worktrees at all, because the move path's
worktree step already does.

That configured value is then **verified against the repo's actual refs** by
`resolve_worktree_base` (`crates/main/git/core/src/history/base_branch.rs`), called from
`WorktreeManager::ensure_worktree` before `git worktree add` ever runs:

- A **per-task `base_branch`** is a deliberate choice for that task and is tried alone. If it does
  not resolve (locally, on origin, or after a fetch), worktree creation throws a written error
  naming the branch rather than silently substituting a different one.
- With **no per-task override**, `[configured default, 'main', 'master']` (deduped) are tried in
  order. Most repos never configure `defaultBaseBranch`, so it is the hardcoded `'main'` - falling
  through to `master` covers the common repo whose only branch is `master`, which otherwise failed
  worktree creation with a raw `fatal: invalid reference: main`. If none of the candidates resolve
  even after a fetch, worktree creation throws, listing the branches the repo actually has.
- A candidate's fetch reporting success is not, by itself, trusted: a narrowed
  `remote.origin.fetch` refspec can exit 0 without ever writing `refs/remotes/origin/<branch>`.
  `resolve_worktree_base` re-verifies the ref locally after the fetch before accepting it - the
  same re-verification the creation's own start point fallback relies on (see
  [Creation Flow](worktree-creation.md#creation-flow)).

### A base is a branch, a tag or a commit

A base is free text: the picker and MCP `baseBranch` both take a branch, a tag or a commit.
`classify_base_ref` (`crates/main/git/core/src/history/base_ref.rs`) decides which, in one fixed order: `refs/heads/<base>`
or `refs/remotes/origin/<base>` is a branch, then `refs/tags/<base>` is a tag, then a full or short
SHA (hex only) that names a commit is a commit. Any other expression git resolves (`HEAD`, `main~1`,
`origin/main`) is no base at all: it moves under a name that is not a branch, and freezing it to
today's commit would be wrong. Every reader below asks it, so a branch named like a tag is a branch
everywhere. Each check peels with `^{commit}`, because a bare
`rev-parse --verify` exits 0 for any 40-hex string, whether or not the object exists.

| Reader | A branch | A tag or a commit |
|---|---|---|
| Worktree creation | Fetched; cut from `origin/<base>` unless the local branch is ahead of it (a merge not pushed yet) | Cut from `refs/tags/<tag>` or the full SHA when it resolves locally, with no fetch. When it does not, the creation fetch runs, and a tag that exists only on origin is fetched as `refs/tags/<tag>` |
| Pull from base | Fetch and fast-forward from `origin/<base>` | `fixed-base`: nothing to pull |
| Project folder, no worktree | `git checkout <base>` | Refused unless the task names a branch to cut from it, since a checkout would detach the folder's HEAD |
| Changes panel | `origin/<base>` unless the local base is ahead | The tag ref or the SHA |
| PR linking, last tier | `refs/heads/<base>` or a remote's `<base>` at the sha is a base tip | `refs/tags/<base>` at the sha, or a commit base that names the sha, is a base tip |

The `/pull-request`, `/merge-pull-request` and `/merge-back` skills read `kangentic.baseBranch`
for the PR base, and fall back to origin's default branch when it is not a branch on origin.

**Known gap:** only source 1 (the task's `base_branch`) counts as "explicit". Sources 2 and 3 are
both `defaultBaseBranch` and therefore DO fall through to `main` / `master`. So a project
configured with a base branch the repo does not have silently creates the worktree from `main`
instead of failing, which is the substitution the per-task rule exists to prevent.

The chosen base branch is stored as `kangentic.baseBranch` in the worktree's OWN config
(`config.worktree`, written with `git config --worktree`), so agents can read it with a plain
`git config kangentic.baseBranch` without filesystem access. A plain `git config` from a linked
worktree would write the repo's shared `.git/config` instead, where every worktree read whichever
base was written last. `--worktree` needs `extensions.worktreeConfig`, which the sparse-checkout
step turns on; where git refuses (sparse-checkout unavailable), the shared write is the fallback.
A worktree created before the per-worktree write still reads the shared value.

## When a worktree is NOT created

The task's worktree step (`ensure_worktree` in `crates/main/ipc/task-lifecycle/src/worktrees/task_git/worktree.rs`) creates nothing in these cases, leaving
`task.worktree_path` null so the agent's `cwd` falls back to the project path and the task runs
unisolated in the main checkout. Every case is named: `WorktreeManager::ensure_worktree` answers
with a skip (`WorktreeSkip`) instead of a bare null, and the caller persists the
reason to `task.worktree_skip_reason` (the `WorktreeSkipReason` enum) with
`set_worktree_skip_reason`. That column is the ground truth for anything that
wants to say "running in the checkout the app runs from"; today it is recorded and exposed but
has no reader in the page, since the 12px card glyph that drew it was reviewed out as too small to
tell apart. It is cleared inside `record_worktree` (the task has a worktree
again), on a To Do reset, and on a Done move. The one return-only value, `'reused'`, is never
persisted: the task keeps its worktree.

| Reason | Condition | Why |
|--------|-----------|-----|
| `reused` (return only) | A worktree already exists at `task.worktree_path` and is genuinely present on disk | Idempotent short-circuit inside `WorktreeManager::ensure_worktree` - `worktree_path` stays exactly what it already was. Recreating a live worktree would be wasted work; the worktree step runs the base-drift probe on this path instead. |
| `disabled` | `worktreesEnabled` is `false` for the project, or the task's `use_worktree` is `0` | One rule decides it, `task_uses_worktree` in `crates/shared/domain/src/git.rs`, which the New Task dialog and the branch hint read too. The [`git.worktreesEnabled`](../../settings/app-config.md#git) row says how the feature switch and the task's own choice combine. A NULL `use_worktree` means Worktree. Checked after the `reused` short-circuit, so a task with a live worktree keeps it, and before the structural reasons below. |
| `not-a-repo` | The project is not a git repository | Nothing to branch from. |
| `nested-worktree` | The project path itself is inside a worktree (`is_inside_worktree()`) | Prevents nesting a worktree inside a worktree - a worktree checkout is never itself a valid parent for another `git worktree add`. |
| `no-commits` | The repository has **no commits** (`has_commits` in `crates/main/git/core/src/process/git_checks.rs`) | A freshly `git init`-ed repo has an unborn HEAD: the branch exists in name only, so `git worktree add` fails with `fatal: invalid reference: <branch>`. This is the state Kangentic produces itself when it initialises a repo for a folder that had none (see `ensure_git_repo`), and the user's next action is usually a task move. Worktrees start working on their own once there is a first commit. A git that ran nothing because the Xcode license is not accepted is not this: `has_commits` fails, and the start fails with git's text. |
| `remote-agent` | The resolved agent's execution mode is `remote` (checked in the worktree step, before the manager's `ensure_worktree` runs) | The agent runs against a server-side directory instead, so a local worktree would be unused. Resolution mirrors `resolve_target_agent` exactly (task override, column profile, column override, project default, global fallback) - if the two disagree, a local agent spawns into the main checkout. The agent is NOT in the project folder in this case. |
| `worktree-missing` | `task.worktree_path` is no longer on disk and the start makes no worktree for it. Startup recovery finds it (`crates/main/transition-engine/session-startup`), and so does any start whose worktree step makes no worktree for a skip reason other than `reused` (worktrees off, not a repository, no commits, a nested worktree, a remote agent) while the project folder is still there, all through `demote_missing_worktree` in `session-startup/src/missing_worktree.rs`. Before the runtime case, a Resume kept the stale path and the spawn refused it every time (DESKTOP-2P). The runtime case never applies to a project on an SSH host, where only the host proves a worktree absent | The checkout facts are dropped (`worktree_path`, `branch_name`, `resolved_base_branch`) and the agent falls back to the project path; the reason records that the fallback happened. The PR anchors that describe the WORK survive: `pushed_branch` is kept, and the surviving local branch ref's tip is captured into `head_sha` first (`read_local_branch_sha`), so the task can still link its PR. |

The page decides the three structural reasons and the remote case up front as well, from the
project path probe (`is_git_repo`, `is_inside_worktree`, `has_commits`) and the agent execution map, so
the Branch row's hint and its disabled Worktree option state the outcome before the spawn
(`crates/renderer/utils/text/src/tasks/worktree_placement.rs`). When the Xcode license stops git, this
probe reads no commits, so the row says "No commits yet", and the start then fails with git's text. The task-detail edit form probes past To Do too,
while Worktrees is on and the task has no worktree, because it still offers the Worktree option there. The persisted
reason is still the ground truth.

Turning a worktree on from the edit form (`TASK_SWITCH_BRANCH`'s enable path) treats a skip as a
refusal, not a failure. When the worktree step comes back with no worktree and a recorded reason
other than `worktree-missing`, the handler puts `use_worktree`, `base_branch` and the skip reason
back as they were. It then throws a `RefusalError` with that reason's English sentence from
`crates/shared/domain/src/git/worktree_refusals.rs`, and the edit form's toast shows the same reason translated.
The handler clears the skip reason before the call, so a reason left from an earlier start is never
read as this one, and puts the earlier reason back when the start fails without recording its own.
No worktree and no recorded reason is still a plain error, which counts as a defect
(DESKTOP-70). So is a `worktree-missing` reason. That path rolls back only the skip reason:
`use_worktree` and `base_branch` keep the values the enable wrote.

The no-commits guard lives inside the manager's `ensure_worktree` (via `resolve_worktree_base`), not
in the worktree step, so every caller of it gets the identical fallback and
records the same reason. The branch checkout of a task with no worktree (`ensure_branch_checkout`)
keeps its own separate no-commits guard, since it does not go through the manager.

### Sharing one checkout is guarded, not prevented

Every task that does not get a worktree runs in the same directory, the project path. Kangentic does
not stop two agents from working there at once, but it does refuse to **change the branch** under a
live one: `ensure_branch_checkout` fails with `BranchCheckoutBlockedError` when another task has a
running or queued session whose `cwd` is that directory.

The check lives in that function rather than in a caller, deliberately. It previously sat in
`task_move.rs` keyed on `task.base_branch`, while the decision to check out is keyed on
a custom branch or `base_branch`, so a task with a custom branch and no base branch checked out with
the guard never running. Co-locating the guard with the checkout makes that class of drift
impossible, and running it inside the per-project git queue (which already wraps the checkout) makes
the probe atomic against every other checkout on the project without adding a third lock. The queue
covers only other checkouts, though, so each checkout arm re-asserts the guard immediately after its
fetch await: the entry assert is point-in-time, and a session that never enters the git queue (a
resume, a base-less task's spawn, a Command Terminal) can start during the fetch's timeout budget.
The scan is synchronous and in-memory, so re-running it right before the mutation closes that window
for free.

Where the error goes depends on the entry point, exactly as worktree failures do. A task **move**
surfaces it as a toast. Create, promote, unarchive and MCP auto-spawn deliberately keep the task and
skip only the spawn, so they emit `task:spawnBlocked` and the page toasts it, naming the blocking
task. Without that push, "created and silently not spawned" looked identical to success.

`kangentic_create_task` (`crates/main/agent/commands/src/tasks.rs`) catches the collision one step
earlier still: it refuses a `branchName` that some worktree already holds BEFORE the task row is
written, with `find_worktree_holding_branch` (`parse_worktree_branches` parses
`git worktree list --porcelain` into a branch to path map). That matters because the tool response is
sent before auto-spawn runs, so a collision caught later can only reach a desktop toast the calling
agent never sees. The preflight fails open when git cannot be probed, and is skipped for backlog
items. See [Task tools](../../integrations/mcp-server/task-tools.md#kangentic_create_task) for the full refusal contract.

## When worktree creation fails with a written error

Three distinct failure modes raise an actionable `Error` rather than falling back silently:

- **The folder at the computed path is marked as another task's**, or its mark cannot be read. Nothing
  in it is cleared (`WorktreeNotOursError`, `worktree_manager.rs`). A first creation never meets this,
  since it takes another folder (see [Worktree Directory Naming](#worktree-directory-naming)).
- **A stale directory** at the computed worktree path could not be removed and is not an empty,
  reusable husk (see [Creation Flow](worktree-creation.md#creation-flow) step 4) - `stale_worktree_error` in `worktree_manager.rs`.
- **The base branch does not resolve**, even after the fallback chain and a fetch retry described
  under [Base Branch Resolution](#base-branch-resolution) above - `describe_unresolvable_base` in `crates/main/git/core/src/history/base_branch.rs`.
  Distinguishes an explicit per-task base (names the branch, suggests picking a different one) from
  an exhausted default chain (lists every candidate tried and points at Settings > Git). The listed
  branches are capped at 10 (`MAX_LISTED_BRANCHES`) so a repo with hundreds of branches doesn't
  produce an unreadable toast.

Each names what failed, rather than surfacing git's raw error text. Where
that error goes depends on the entry point:

- **Task move** (in `crates/main/ipc/task-handlers/src/task_move.rs`) and **`SESSION_RESUME`**
  (in `crates/main/ipc/task-handlers/src/sessions/session_resume.rs`) wrap and
  re-throw it, so the user sees a toast reading `Worktree setup failed: <message>`.
- **Task create, unarchive, backlog promote, and MCP auto-spawn** catch it and skip worktree
  creation, keeping the task. They also emit `task:spawnBlocked`, so the failure reaches the user
  as a toast rather than only a console line (`crates/main/ipc/task-lifecycle/src/agents/spawn_failure.rs`,
  which covers the worktree and checkout steps plus the `agent` step - the spawn itself, whose
  most common failure is an agent CLI that is not installed or not on PATH).
- **The phone's `start-session` verb** reports the same way. Its answer went back to the phone
  when the start was accepted, so no rejection reaches a toast: a Start of a task with no session
  or an exited one goes through the auto-spawn, and a Resume of a paused task through
  the session resume (`handlers/start_session.rs` of the phone bridge). Both emit
  `task:spawnBlocked`. A refusal (To Do, Done, archived) is not a failure and stays silent there.
- **`TASK_SWITCH_BRANCH`** (`crates/main/ipc/session-handlers/src/task_branch.rs`) lets the error through, so
  the message fails with it and the edit form's save toasts it as "Couldn't switch
  branch". A skip with a recorded reason is a refusal instead, toasted as "Couldn't enable
  worktree" with the reason (above).

Those are all the entry points, and every one of them now surfaces the failure. The list used to
carry a fourth, the `create_worktree` transition action, which caught the error and logged to
console only. It was the one path with no toast; it is gone with the action type, and automations
never create worktrees (the move path's worktree step already has).

A related but distinct signal: a spawn that REUSES a pre-existing worktree (created eagerly from
the branch picker, or by an earlier move of a long-lived task) never re-fetches or moves that
tree. The worktree step instead runs a drift probe that nothing waits for (throttled base fetch plus
one `rev-list` against `origin/<base>`) and, when the tree's base is behind, decorates the card's
spawn-progress labels with `(base N behind)`. The remedy is explicit, never automatic: the
task-detail kebab's "Pull from <base>" (`TASK_UPDATE_FROM_BASE`, same file) fetches the effective
base and fast-forwards the worktree, refusing cleanly when the branch carries its own commits or
the tree is dirty. A base fetch that genuinely fails (network, credentials) during any spawn path
decorates the labels with `(base fetch failed)` and pushes one cooldown-guarded `task:spawnWarning`
toast per project per reason class, so "started from a stale base" is never silent.

## Background remote refresh

Every "behind" number the app shows (the Changes panel header, the spawn-time drift note above,
`kangentic_list_worktrees`) is measured against remote-tracking refs, and until this scheduler
those refs were only refreshed when someone opened a Changes panel or dropped a task on Done, so a
project nobody had touched in a week reported week-old counts. `crates/main/git/worktrees/src/git/git_fetch_scheduler.rs`
sweeps the FOCUSED project's remotes on every project open (`PROJECT_OPEN`, and the open
for the project a launch restores or a newly added one) and then, with the `git.autoFetch`
switch on (the default), 5 minutes (`AUTO_FETCH_INTERVAL_MS`) after the project's last FULL fetch.
Off, the on-open sweep still runs and nothing follows it.

The clock is the repo's, not the scheduler's. `last_all_remotes_fetch_at` reads the throttle cache that
every all-remotes fetch stamps (the Changes panel mount, the Done probe, the drag prefetch, this
sweep), keyed by the git common dir so a worktree's fetch counts for its project. Each tick re-reads
it, so a fetch somebody else just made pushes the next sweep back instead of repeating it. A
base-branch fetch (`fetch_if_stale`, which worktree creation runs whatever this switch says) refreshes
one branch and does not count. A failed fetch stamps nothing, so the scheduler also counts from its
own last attempt; without that, an offline repo would retry on every tick.

The lifecycle mirrors the pull request refresh ([The scheduler](../../integrations/pull-requests/refresh-and-scheduler.md#the-scheduler)):
one active timer, an immediate deferred sweep, re-armed after a config change, torn down on project
switch, project delete, and shutdown. `git.autoFetch` replaced `git.autoFetchIntervalMinutes`, and the
app does not read a saved interval, since it reads no setting older than 0.74.0.

A sweep is one `fetch_all_remotes_if_stale()`, the same throttled,
5s-bounded, never-rejecting `git fetch --all --prune --no-auto-gc` the Changes panel mount and the
Done probe run (`--no-auto-gc` because Windows runs a due gc inside the fetch, where the 5s cap
kills it and the sweep would hold the git queue for it; commits still run git's maintenance), queued through `with_git_lock` at BACKGROUND priority so it never delays a
waiting user-initiated git op and never contends with a `worktree add` on the `.git` lock. The 30s
throttle is a floor under the schedule, not the schedule. `--prune` therefore runs periodically
now, not only on the Done probe: a remote-deleted branch loses its `origin/<branch>` ref within one
interval.

There is a third caller, and it is a head start rather than a trigger of its own: the board fires
`git:prefetchRemotes` when a drag of a worktree-backed card begins, so the Done probe that may
follow finds the fetch already cached or still in flight instead of starting one after the card has
landed. It shares this scheduler's throttle cache AND its `git.autoFetch` switch, so a user who
turned background fetching off gets no fetch from dragging. Its fetch also resets the sweep's clock. See
[board-drag-perf-audit.md](../../audits/board-drag-perf-audit.md).

Two things are deliberate. The scheduler's fetches run with `GIT_TERMINAL_PROMPT=0` and
`GCM_INTERACTIVE=never` (`non_interactive_git_env` in `fetch_throttle.rs`): a fetch on a timer has no
user gesture behind it, so git's own terminal prompt and Git Credential Manager's dialog are
disabled rather than merely unlikely. An expired credential classifies as `auth`, leaves the
throttle cache unset, and degrades to "no refresh". An inherited `GIT_ASKPASS` / `SSH_ASKPASS`
helper or an ssh passphrase prompt is not suppressed; the fetch's 5s timeout bounds those. And the
sweep only fetches. It never pulls, merges, or rebases:
keeping a tree current under a running agent is out of scope (#558), so this keeps the signal
current while the action stays explicit ("Pull from <base>").

Only the focused project is swept. Sweeping every registered repo multiplies network cost by the
project count and risks prompting on repos the user is not looking at; it is deferred, not
forgotten.

## Hook Delivery

The hooks below integrate Claude Code's hook system with Kangentic's UI.

### Bridge Scripts

Each hook runs the app's own small program, `agent-hook`, which does the work of the bridge it names.
0.74.0 ran Node scripts.

| Script | Output File | Hook Points | Data |
|--------|-------------|-------------|------|
| `status-bridge` | `status.json` | statusLine | Token usage, cost, model, context % |
| `event-bridge` | `events.jsonl` | 18 hook event types (see below) | Tool calls, prompts, interrupts, activity state (JSONL) |
| `plan-approval-bridge` | stdout, plus one `plan_approval_sent` or `tool_approval_sent` line in `events.jsonl` | `PermissionRequest`, matcher `ExitPlanMode`; and matcher `mcp__.*|Artifact` for the tool approval entry | Approves the plan when the session's `plan-approval.json` says to, and while it does, an allowed MCP tool plan mode asks about and a built-in Artifact read, list or publish (no allow rule needed; a delete still prompts); otherwise prints nothing (see [Bridge scripts](../../integrations/agents/bridge-scripts.md#plan-approval-bridgejs)) |
| `background-shell-hint-bridge` | stdout | `PostToolUse`, matcher `Bash\|PowerShell` for Claude (Qwen, Gemini and Copilot match their own launch tools) | Tells the agent a background command keeps its task working and how to mark it as a service. Registered only for a task session whose MCP URL names it (see [Bridge scripts](../../integrations/agents/bridge-scripts.md#background-shell-hint-bridgejs)) |
| `browser-policy-bridge` | stdout | `PreToolUse`, matcher covering the browser-automation MCP servers (Claude) | Denies a Playwright, Puppeteer, chrome-devtools or Claude in Chrome tool while Browser automation is on, read live from the global config, and points the agent at `kangentic_browser_open_pane` (see [Bridge scripts](../../integrations/agents/bridge-scripts.md#browser-policy-bridgejs)) |
| `design-edit-bridge` | stdout | `PreToolUse`, matcher `Edit\|Write\|MultiEdit\|NotebookEdit` (a Design agent only) | Refuses a file edit outside the drawing folder and the temp folder (see [Bridge scripts](../../integrations/agents/bridge-scripts.md#design-edit-bridgejs)) |

The event bridge injects into all 18 Claude Code hook events: `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `UserPromptSubmit`, `Stop`, `StopFailure`, `PermissionRequest`, `SessionStart`, `SessionEnd`, `SubagentStart`, `SubagentStop`, `Notification`, `PreCompact`, `TeammateIdle`, `TaskCompleted`, `ConfigChange`, `WorktreeCreate`, `WorktreeRemove`. See [Claude Code](../../integrations/agents/claude-code.md#hook-injection) for the full mapping.

Each bridge reads JSON from stdin (piped by Claude Code), writes its output, and exits. All writes are try/catch wrapped for non-fatal failures.

Activity state (thinking/idle) is derived from event types in the events pipeline. See [Activity event types](../activity/event-types.md) for the full design.

### Settings Merge

All sessions (main repo and worktree) use a unified approach. For each session, a merged settings file is built at `.kangentic/sessions/<sessionId>/settings.json` and passed via `--settings`:

1. Read the session's `.claude/settings.json` (committed, shared), fresh on every spawn so a commit or pull reaches the next session. A worktree reads its own copy, and falls back to the project root's when it has none
2. Merge `.claude/settings.local.json` from project root (gitignored, personal) over it: list keys combined, other keys from the local file (see [Settings Merge](../../integrations/agents/claude-code.md#settings-merge))
3. For worktrees: merge permissions from the worktree's `.claude/settings.local.json` (captures "always allow" grants -- hooks are skipped since they may be stale leftovers from before the unified approach)
4. Drop `permissions.defaultMode` when it is `auto` or `bypassPermissions`, which Claude refuses from project and local settings and `--settings` would let through
5. Inject bridge commands into appropriate hook points
6. When the MCP server is attached, append `mcp__kangentic` to `permissions.allow` (append-if-absent) so kangentic's own tools never prompt in default mode
7. For a session on a folder account, set `autoMemoryDirectory` to the default home's memory folder (see [Settings Merge](../../integrations/agents/claude-code.md#settings-merge))
8. Write merged file to session directory
9. Pass `--settings <mergedSettingsPath>` to the CLI

All Kangentic artifacts stay in `.kangentic/` -- nothing is written to `.claude/settings.local.json`. When users hit "always allow" on a permission prompt, Claude writes to `settings.local.json` at the main checkout's root, or in the worktree on Windows. These grants are read back on session resume (steps 2 and 3) so they persist across restarts.

### Hook Identification

A command is a Kangentic hook (`is_kangentic_hook_command`) when it names a known bridge (`activity-bridge`, `event-bridge`, `plan-approval-bridge`, `background-shell-hint-bridge`, `browser-policy-bridge` or `design-edit-bridge`) AND carries one of these markers:
- `.kangentic` or `/kangentic/` in a path (a session directory, a workspace bridge copy, a source checkout, a Windows install)
- the events path named through `env:KANGENTIC_EVENTS_PATH`
- for a `background-shell-hint-bridge` command, a base64 spec that names `kangentic_mark_background_service`; for a `browser-policy-bridge` command, one that names `kangentic_browser_open_pane`; for a `design-edit-bridge` command, one that names `kangentic_artifact_save`
- the path of the running app's own hook program

The first three hold wherever the app is installed, so they also catch a hook an earlier install wrote from another path. Requiring a bridge name plus a marker prevents false positives on user-defined hooks with similar names. The `activity-bridge` check is for backwards compatibility with older session directories. A hook of a WSL distro names `wsl-hook.sh`. The current bridges are `event-bridge`, `plan-approval-bridge`, `background-shell-hint-bridge`, `browser-policy-bridge` and `design-edit-bridge`.

## Session Directory

Each Claude Code session gets a directory at `<project>/.kangentic/sessions/<claudeSessionId>/`:

```
.kangentic/sessions/<uuid>/
  settings.json    # Merged settings passed via --settings
  status.json      # Usage data (written by status-bridge, watched by SessionManager)
  events.jsonl     # Structured event log + activity state (appended by event-bridge)
  plan-approval.json # Whether Kangentic approves the next plan (written by the core, read by plan-approval-bridge)
```

The core watches these files, debounced, and tells the page. Activity state (thinking/idle) is derived from event types -- see [Activity event types](../activity/event-types.md).

## Session Lifecycle

```
Task created (To Do)
  → No session, no worktree

Task moved to active column (e.g., Planning)
  → Create worktree (unless skipped - see "When a worktree is NOT created")
  → Spawn agent: claude --session-id <uuid> "prompt"
  → Status: running
  → Bridge scripts write to session directory
  → File watchers emit usage/activity/events to UI

Task moved between active columns (e.g., Planning → Code Review)
  → The source column's exit automations run first, while its session is still
    attached, capped at 60s in aggregate
  → Session stays alive; a send_message automation on the target is injected as
    keystrokes (timing per that automation's own mode: immediate or deferred)
  → The target's remaining enter automations run after the move lands
  → Only a model or effort change, or a move across the plan boundary as the
    session reports it, forces suspend + respawn - and then the message rides along as the
    resume prompt where the agent's resume takes one, and is typed once
    the resumed agent is ready where it does not

Task moved to Done
  → Confirmation dialog ONLY when the worktree has uncommitted files or unpushed
    commits (or the git probe fails). A clean move is recoverable (branch +
    session preserved, worktree restored on resume) and proceeds without asking.
    A phone's move gets the same check in the core and is refused with `unsaved-work`
    until it is sent again confirmed (mobile-bridge/capability-verbs.md#move-task).
  → Session suspended (PTY killed, DB record preserved)
  → Status: suspended
  → Pop-out windows closed and offscreen browser lane destroyed (`task_windows.rs`), after the session ends and before the removal below
  → Worktree moved aside at once (renamed into .kangentic/removed-worktrees/, git
    worktree record pruned); worktree_path cleared in DB. Its files are deleted in
    the background and never while a Post-Worktree Script runs (see "Done removal"
    below). Removed in place, as before, only when the rename fails
  → branch_name and session files preserved on disk for resume
  → Local artifacts kept, unless config.artifacts.onDone is delete, which removes them on the
    move (see [Artifact tools](../../integrations/mcp-server/artifact-tools.md))
  → Task archived

Task moved back from Done (into any non-todo, non-done column)
  → Worktree recreated from preserved branch_name by the worktree step
    (runs regardless of auto_spawn so the code is always on disk)
  → Recreation verifies the worktree still exists on disk; a leftover empty
    husk (a Done cleanup that could not delete the directory) is reused in place
  → If target has auto_spawn: claude --resume <uuid> (no prompt, continues context)
  → Status: running

Task moved to To Do
  → For a task that did its own work, the PR link (pr_url, pr_number, pr_state, pr_merge_readiness), its pr_head_* and pr_maintainer_can_push columns, pushed_branch and head_sha are cleared in the tick that commits the lane, and its merge-verdict re-polls are cancelled 
  → Pop-out windows closed and offscreen browser lane destroyed (`task_windows.rs`) before the reap and the removal
  → Full cleanup: session killed, session records and their folders removed (`remove_session_folders`), worktree removed, branch deleted (if config.git.autoCleanup)
  → Agent adapters notified so they can drop per-directory state (see below)
  → DB references cleared once the directory is removed (worktree_path, branch_name, resolved_base_branch set to null; head_sha captured first when readable)
  → The head_sha that capture wrote is cleared again for a task that did its own work
  → Next activation creates a fresh worktree and branch

Task deleted
  → Pop-out windows closed and offscreen browser lane destroyed (`task_windows.rs`) before the reap and the removal
  → Full cleanup: session killed, session records and their folders removed (`remove_session_folders`), worktree removed, branch deleted (if config.git.autoCleanup)
  → Agent adapters notified so they can drop per-directory state (see below)
  → The task's local artifacts folder, `.kangentic/artifacts/<taskId>/`, removed

App closed
  → All sessions marked suspended in DB (synchronous)
  → PTYs force-killed at once for a mature session; a young session of an agent that is typed
    into gets its exit sequence and a 1500 ms grace first, inside the quit's own wait for the terminals.
    A Claude session on Windows or Linux is closed at once, with nothing typed (see Shutdown
    in ../sessions/shutdown.md)
  → Session files persist

App reopened
  → Recover: orphaned/suspended sessions resumed or respawned
  → Reconcile: auto_spawn tasks with no session get agents (a task that never had one goes through the auto-spawn, worktree first; a task a move or resume is working on is skipped)
```

## Cleanup

### Notification on removal

Two listeners bracket a removal, and they are deliberately NOT symmetric in placement.

Some agent CLIs record per-directory state in a GLOBAL config file, keyed by absolute path. That state outlives the worktree: Kangentic creates one worktree per task, so an adapter keyed this way accumulates a dead entry per task with nothing to clean it up. Codex is the case that forced this (its directory trust in `~/.codex/config.toml` reached 473 dead entries on one machine); Gemini's `trustedFolders.json`, Qwen's `~/.qwen/trustedFolders.json`, Grok's `~/.grok/trusted_folders.toml`, and Antigravity's `trustedWorkspaces` array have the same shape (Grok accumulates entries only for worktrees under an undecided project root, since its trust cascades from a decided ancestor; Qwen has no ancestor check at all, so it records one entry per worktree whenever `security.folderTrust.enabled` is set).

`remove_worktree` and `move_worktree_aside` are therefore the two notification points: each calls the listener registered at startup on success (`set_worktree_removed_listener`, `crates/main/core/src/git/removed_worktrees.rs`), which fans out to every adapter's optional `on_worktree_removed` (see [Optional adapter properties](../../integrations/agents/optional-properties.md)). The listener is registered rather than imported so the git crate never reaches into the agent registry.

Notifying from the chokepoint is deliberate. Worktree removal is hand-copied across seven call sites (Done move, task delete, archive, MCP delete, project close, startup retry, branch-switch cleanup); an earlier attempt that notified at each site leaked from the ones it missed. The one path that deliberately does NOT fire the REMOVED listener is the creation's husk-clear, which calls the internal removal directly because it is about to reuse the same path rather than vacate it.

**Before** a removal is attempted, the internal removal fires a second listener
(`set_worktree_removing_listener`). `move_worktree_aside` calls it
directly before its rename, so a Done move releases the same handles. Its contract is "drop any OS
handle you hold under this path, I am about to delete it", and it releases both `DiffWatcher`
instances for that prefix (the app's own and the phone bridge's, see
[Data feeds](../../integrations/mobile-bridge/data-feeds.md)).

It hangs off the *internal* removal rather than the public one precisely because the husk-clear
above must also fire it: that path's failure mode is a directory that could not be deleted because
something still held it open, and our own recursive file watch is one of those holders. It also
runs ahead of the check that the path exists, since an already-gone path is exactly the case where a watcher
left armed on it is spinning. 0.74.0 saw a Windows directory watch whose target was deleted emit
roughly 150k events a second, with no error, until it was closed.

### Done removal

A Done move used to delete its worktree in place: the `node_modules` first, outside the git queue,
then the checkout inside it. A pnpm worktree's `node_modules` is tens of thousands of files. That
delete ran beside the next task's `pnpm install`, which then took about a third longer than on a
quiet disk. The delete had started before the install did.

So `delete_task_worktree` now moves the worktree aside (`move_worktree_aside`, in the
queue at BACKGROUND):

1. Wait for the churn capture the Done move just fired into the worktree (`wait_for_churn_read`, at
   most 15 s), and for a creation still holding the path.
2. Release our own handles under the path (`worktree_removing`, `crates/main/startup/src/program.rs`).
3. Rename the directory to `.kangentic/removed-worktrees/<folder>-<timestamp>-<random>`, unique per move. It sits
   outside `worktrees/`, so the orphan sweep never runs a recursive delete over it. A failed
   rename changes nothing in the worktree.
4. Remove the copy's links as links, never what they point at: each folder its record names
   (`git.linkFolders`, read through the copy's `.git` file) and the `node_modules` link if it is
   one, so the copy holds no link to the project's folders. Delete the copy's `.git` file, then
   `git worktree prune`. Paths are pinned per
   task, so a move back out of Done adds the same path on the same branch, and git refuses that
   while the old record names it.
5. Fire the removed listener, inside the move. Then `delete_task_worktree` clears `worktree_path` and
   starts the deleter.

The deleter (`crates/main/git/worktrees/src/removal/removed_worktrees.rs`) walks the copy itself and empties it in batches
of 8. Before each batch it waits while any Post-Worktree Script runs, in any project
(`is_any_init_script_running`, counted in `run_init_script`). Gating only the start would not have helped:
the delete began before the install. It never enters a link: pnpm's junctions name absolute
targets under the worktree's old path, which a restored worktree re-creates. On Windows, which can
call a junction a folder, an entry counts as a folder only when `readlink` answers `EINVAL` (not a
link). On any other error it is not entered and not deleted. On macOS and Linux it makes a
read-only parent writable before it removes an entry, except for the folder the delete was asked
for: that folder's parent is outside the tree (a project delete's is the user's own project
folder), so its mode is never changed. On macOS it also clears access rules, for its own copies only
([below](#a-folder-a-macos-access-rule-protects)). Measured on Windows over 6,239 entries, 0.74.0's walk
took about 1.5 times as long as Node's recursive delete, and nothing waits on it.

An entry that will not go keeps only itself and its parents. The walk notes it, removes everything
else, and then fails with that entry's own error, which names its path. When several stay, it names
the first one access is refused to, else the first. A program lets go of a held file some day, and a
refusal is what somebody has to hear of. Once three entries have used up their retries, the rest get
one try each, so a folder of held files does not cost 700 ms a file. A batch runs together, so the one
that reaches the three can pass it by up to seven.

#### A folder Windows denies access to

Such a folder used to end the walk at its first batch, so everything after it stayed, and a project
delete then left all of `.kangentic/` behind (DESKTOP-86, DESKTOP-96). Kangentic never changes the
rights or the owner of a folder to force a delete.

What each call answers, measured on Windows 11 in the Electron app:

| Entry | `lstat` | `readlink` | `readdir` | `unlink` | `rmdir` |
|---|---|---|---|---|---|
| A folder with no rights | ok | `EPERM` | `EPERM` | `EPERM` | `EPERM` |
| A file that may be read, not deleted | ok | `EINVAL` | `ENOTDIR` | `EPERM` | `EPERM` |
| Marked for deletion, still open in a program | ok | `EPERM` | `EPERM` | `EPERM` | `EPERM` |
| The same, once the program let go | `ENOENT` | `ENOENT` | `ENOENT` | | |
| A running `.exe` or a loaded `.node` | ok | `EINVAL` | `ENOTDIR` | `EPERM` | `ENOENT` |
| A process's working directory | ok | `EINVAL` | ok | `EBUSY` | `EBUSY` |

A folder that is about to go answers exactly like one that never will. So no removal gives up early
on a denied folder, and a project delete keeps its 30 seconds of retries for one. The deleter waits
the same 30 seconds before it says anything. When access to a copy set aside in this run is refused, it
looks again after that (`plan_second_look`). If the same entry is still refused, it reports it, and the user
gets one toast that stays and names the entry (`set_removed_worktree_left_listener`, the
`worktree:folderLeft` push). With no window open, as on macOS after the last one closes, the push waits for
the next window that can show it (`send_once_seen`, `crates/main/window/src/pushes.rs`). A quit drops what
still waits, and a later run retries that folder with a line in the log only. So does this run for a copy
another program holds, and for one set aside in an earlier run: both are retried at each project open and
after a later Done move. There is no backoff, since what is left of such a copy is a few folders.

#### A folder a macOS access rule protects

macOS folders can carry an access control list beside their mode. A rule that denies deleting keeps a
folder on disk, and `chmod` with a mode leaves the rule in place, so a set-aside copy stayed and the
user was told about it (DESKTOP-8B).

What each step answers, measured on macOS 26.7.3 in the Electron app, as a user who owns everything in the
table. Files answer as folders do, with `unlink` for `rmdir`:

| What protects the folder | `rmdir` | After `chmod 0700` on its parent | After `chmod -h -N` on both |
|---|---|---|---|
| A rule on it that denies `delete` | `EACCES` | `EACCES` | ok |
| A rule on its parent that denies `delete_child` | `EACCES` | `EACCES` | ok |
| The `uchg` flag on it or on its parent | `EPERM` | `EPERM` | `EPERM` |
| A read-only parent (`0555`) | `EACCES` | ok | |

So when any entry of a copy answers `EACCES` on macOS, `delete_removed_worktree` clears the rules on what
is left of that copy and walks it once more. It does so also when the walk ends with another entry's
`EPERM`, which no clear ends. The first walk removed everything that would go, so this is one command and
one more walk a pass, however many folders carry a rule. The command (`clear_access_rules`) changes nothing
outside the copy:

- `find` enters no link and stays on the volume. `chmod -h` acts on a link itself. Without `-h`,
  `chmod -N` on a link cleared the rule on the folder it points at.
- A rule belongs to the file, not to its name, and pnpm hard-links files from its store. So only
  files with one name are cleared. A file with another name elsewhere that carries its own rule stays,
  and the user is told.

Only the copies in `removed-worktrees/` get this, from the deleter and from a project delete. The
walker never does it for its other callers (artifacts, uploads, `set-aside/`, the `.kangentic/`
removal). A worktree whose own folder denies `delete` never gets here. macOS refuses to rename it, so
the Done move falls back to the in-place removal, which clears no rules. A rule that denies listing a
folder also stays, since `chmod` has to open it.

A rename fails when something still holds the directory (Windows refuses to rename a folder with a
file open in it). Then the worktree is removed in place as before, with the scheduled retries
(10 s, 1 min, 5 min and 30 min after the Done move) and the startup retry behind it. A quit never waits for the deleter. It stops between batches, and the
next project open sweeps the folder. Project relocation stops it before the folder moves, and a
project delete runs it to the end, without the gate, before it removes `.kangentic/`. A Done move
that lands while the deleter is stopping starts no new one inside that folder; the next open
deletes its copy. A copy that fails to delete, or whose delete ends in a panic, is
skipped until the deleter has ended, and retried at the next Done move, the next open or the second look
above. Stopping the deleter calls that second look off.

A link that will not come out refuses the removal. When a `node_modules` junction or symlink, or a
linked folder the record names, cannot be removed, when Windows refuses to say whether
`node_modules` is a link (any `readlink` error but `ENOENT`, `EINVAL` or `EISDIR`, and the last is the
answer of a file system that does not know the question), or when the link record itself cannot be read,
`clear_worktree_links` answers false and the removal stops before `git worktree remove --force`
and the recursive delete: the worktree stays where it is, with its links. The removal then fails
like any other (`removed: false`), and its failure report carries `refused: true`. A worktree is
never removed through a live link, since that delete would empty the project's own `node_modules`.

A project delete does not stop there. Its last step removes `.kangentic/` with the deleter's walker,
which takes a link out as a link and never enters an entry it cannot identify. So a link that may be
left is logged and the rest goes.

A removal in place counts as done once the folder is gone, even when the `git worktree prune` after
it fails. The registration it leaves is cleared by the next creation on that path.

### On Project Open

Every sweep below takes a `VerifiedOwnership`, so an instance that does not own the folder runs none of them (`.claude/rules/project-folder-ownership.md`). The one pass that removes nothing, the attachment heal, is listed first and runs on every open. On 2026-11-05 a second instance with a copy of `index.db` and empty per-project databases read every folder as orphaned and deleted 23 worktrees, 1,811 session folders and 113 task folders across 16 projects.

The proof is a token in the per-project database (`schema_meta.folder_owner_token`), mirrored in `.kangentic/project-owner.json`. `verify_project_ownership` reads the two once per cold open and answers one of three ways:

- `owned`: the marker names this database and the token matches. A relocated project stays owned, and its marker's path is refreshed.
- `foreign`: the marker was written for this folder and names another database that still exists. That covers a fresh database and a full copy of the data directory, which holds the same token. Nothing is swept, recovered or started there, and the marker is left alone.
- `unclaimed`: no valid marker and no evidence. Nothing is swept, and the database's own rows still recover.

With no valid marker (every project before this shipped, a copied folder, a moved data directory) a database claims the folder only if it holds a task and a row names an entry on disk, or the swept folders are empty. An empty database never claims.

- **The attachment heal** (first, before the ownership read, no proof) - Points each attachment row a relocation left at the old folder at the same file in this project's attachment folder, when that file is there and the stored one is gone (on `task_attachments` and `backlog_attachments`). A throw is reported as the `attachment_heal` recovery pass and the rows keep their old paths.
- **A task whose worktree folder is gone** keeps its card. Nothing deletes it: the branch is intact, and Resume recreates the folder at the same path (the creation prunes first, or after the refusal when the row holds no path, because git refuses a path still registered). See [Crash recovery](../sessions/crash-recovery.md) for what the startup passes do with it.
- **The To Do pass** (`clean_to_do_tasks`) - Clears a stale checkout, branch and session from every To Do task on every board, each under its task lock, from the row as it is then. A folder marked as another task's, or whose mark cannot be read, is not one of the checkouts it clears. A task restored from Done keeps its worktree and branch, and only its session is cleared. That still holds after it went from one board's To Do to another's. It ends a live session the way a move does: kill, then wait for the exit and for the churn capture it fired (`wait_for_churn_read`), then remove, and a creation that started during the wait is asked about again. The task's session ids are read before its records are deleted, and `remove_session_folders()` clears their folders after the lock is released, in a `finally`, so a task cut short partway still leaves none behind. A reset task's worktree is removed only after the session has exited.
- **The Done retry** (`retry_done_removals`) - Every Done task on every board whose `worktree_path` is still set: a removal that failed, or a quit before the Done move reached it. It moves the worktree aside as a Done move does, and removes it in place only when that fails. It takes the startup sweep's verdict (the leftover sweep, `sweep_left_processes`, runs first, `resource_cleanup.rs`), so a removal that fails on a folder the sweep left a process in is counted, not reported. So is a removal that fails `EBUSY` on Windows on the folder itself or on the `rmdir` of a folder inside it, with no holder seen (see [Counted, not reported](../../telemetry/error-reporting.md)). The sweep runs once per launch, and a later open in the same launch gets its verdict again.
- **The spare worktree's startup pass** (`sweep_at_open`, beside the other passes) - Discards a `spare_` folder no task names whose build was cut off (no ready record) or whose settings are stale, and keeps a ready one. The orphan sweep never takes a `spare_` folder. See [The spare worktree](worktree-creation.md#the-spare-worktree).
- **`schedule_removed_worktree_deletion()`** - Starts the deleter on `.kangentic/removed-worktrees/`, so a copy a quit left behind is deleted on the next open. Starting it again while it runs only makes it list the folder once more.
- **`prune_orphaned_folders()`** - Clears folders under `worktrees/`, `sessions/`, `tasks/` and `artifacts/` that no row or live session names and that are past a 10 minute grace. A worktree whose `kangentic-task` mark names a task this database does not hold, or cannot be read, stays where it is, because two installations can share a folder on a host. Only the host script writes the mark, so a worktree made on this computer has none. A creation or cleanup here never clears a folder with another task's mark either: a task with no worktree yet takes `<n>-<id8>` when that folder sits at `<n>`, and a task pinned to the folder refuses the start. A git checkout with a name Kangentic does not make stays too, because an agent or a person made it, usually with `git worktree add`, and it can hold uncommitted work (`keeps_foreign_worktree`). The names Kangentic makes are `<n>`, `<n>-<id8>`, the older `<slug>-<id8>` (`is_kangentic_worktree_folder`) and `spare_<8 hex>`. A folder with another name stays when it has a `.git` of its own, another repository's included, or when git lists a worktree inside it. One with neither, such as a folder named after a date, is set aside like any orphan. A listed path that is gone is looked for under this project's own worktrees folder, because a moved project's worktrees stay listed at the old path. For a project on an SSH host the folders here are stand-ins with no `.git`, so one with another name stays when the host lists it or cannot answer. Git runs at most once per sweep, for a folder with another name and no `.git`, or for a refused sweep's counts. A foreign checkout nobody wants stays until someone removes it, and one named exactly like Kangentic's own is still set aside. So is one nested in a plain folder (`fix/login`) when git no longer lists it, and for a project on this computer also when git cannot answer. The older slug shape needs a letter in its id, so `spike-20261230` reads as a person's, and the 2% of older leftovers whose id is all digits stay on disk while they have a `.git`. A folder kept either way is left out of the count below. The sweep counts first and clears nothing in a folder where 5 or more orphans are over half of it, making a report of that refusal with how old the newest orphan is and how many tasks the database holds, both as buckets, and for `worktrees/` with [counts of what the rows and the folders say](../../telemetry/error-reporting.md). `worktrees/`, `tasks/` and `artifacts/` entries move to `.kangentic/set-aside/<kind>/`, because a worktree can hold uncommitted work, a task folder holds attachments with no other copy, and an artifacts folder holds the pages and canvases a task's agents saved. `sessions/` entries are deleted. A failed move keeps the folder.
- **`purge_expired_set_aside()`** - Deletes what has been set aside for 14 days, read from the time in the entry's name, because a rename keeps the old mtime. To restore one, move it back by hand before then.
- **`sweep_expired_uploads()`** - Deletes what a phone uploaded into `.kangentic/uploads/` once it is past keeping: a day after it began when it was never pasted, a week after its paste (a `.pasted` marker) when it was. The running app's own timers cover the same cases, counting the unused day from the last piece rather than the start; this pass covers what a quit left. It keeps a name the upload store did not write and an upload the store still holds ([Scope](../../integrations/mobile-bridge/scope.md), protocol 0.32.0).

### On Project Close/Delete

- **Hook removal** -- Removes all Kangentic hooks from `.claude/settings.local.json`. Backs up the file before modification, restores on error. Removes empty settings files and `.claude/` directories if they only contained our hooks.
- **The project cleanup** (`projects/delete.rs` of the task handlers) -- Kills all PTYs, closes each task's pop-out windows and offscreen browser lane (`task_windows.rs`, all of the project's when the task list cannot be read), reaps their leftover processes (`reap_task_leftovers`), detaches worktrees, strips hooks, removes the DB files, removes Kangentic's block from `.git/info/exclude` (never the tracked `.gitignore`), and removes `kangentic.json` only when git does not track it. It returns the last step, removing `.kangentic/`, which the caller runs once the project's row is gone. A project that is itself a worktree has no such step.
- **The folder removal** (`crates/main/ipc/task-lifecycle/src/projects/project_folder_removal.rs`) is that step. It deletes the worktrees a Done move set aside (`delete_removed_worktrees_now`, without the init-script gate), clears each worktree's links, then removes `.kangentic/` with the walker that never enters a link (`remove_folder_within_budget`). A folder another program holds is retried for 30 seconds without blocking the core (DESKTOP-86). `project:delete` answers with a folder that stayed and the entry inside that kept it (`blockedPath`), and the page, which took the row away at once, names that entry in a toast. A click on the toast shows the entry. A link that would not come out first, or worktree folders that could not be listed, keep nothing else: the walker removes a link as a link and never enters an entry it cannot identify. The report's `links_cleared` reads `no` then, and when a set-aside copy that stayed may hold a link. Adding a project at the same path, or relocating one there, ends the retries first (`settle`), or they would delete the new project's files. A quit does not wait, so a folder still held then stays with no word.
- **The workflow detach** runs first in the project cleanup, before any PTY is killed and whether or not the folder still exists. It takes the project's tasks out of every workflow, drops links in other homes that name them, and releases the tasks in other projects of a workflow the project was home to. A running or paused workflow homed elsewhere that is left with no task is deleted, but only when every project could be read. The cleanup ends the project's workflow agents on both paths, before the project's database closes.

### On Task Delete

- **`cleanup_task_resources`** - Ends the sessions and closes the task's pop-out windows and offscreen browser lane and ends the agent's control of its Browser (`task_windows.rs`, inside `cleanup_task_session`, which also drops the passkey guard's mark) before the reap. Kills PTY, removes the session directories of every session the task ever had (`remove_session_folders`), deletes session DB records, waits for the churn capture the agent's exit fired into the worktree (`wait_for_churn_read`, at most 15 s, as the Done removal does; the MCP delete waits the same way), removes worktree (after `prepare_worktree_for_removal` waits out any creation holding the path, then serialized in the git queue), prunes stale worktree metadata, optionally deletes branch. A link that will not come out refuses this removal too, as at a Done move, and the folder stays.
- **`remove_session_folders()`** (`crates/main/ipc/task-lifecycle/src/cleanup/session_folders.rs`) - Runs on every path that deletes a task's session records, with the ids read before the records go: `cleanup_task_session`, the MCP delete and a move to another project (after the exit and the reap), and the cold-open To Do pass (once that task's lock is released; inside it the pass waits for the session's exit before it removes the worktree). A live session's directory is spared. Nothing names the directories once the records are gone, and `prune_orphaned_folders()` refuses to clear many of them (Sentry DESKTOP-50).

## Safety

- **No git contamination** -- `.claude/commands/` excluded from worktrees via sparse-checkout (commands walk up, so exclusion prevents duplicates). `.claude/skills/` and `.claude/agents/` are kept in worktrees (they do not walk up and must be present). `.claude/settings.json` is present (from git). `settings.local.json` is untracked and excluded through `.git/info/exclude`. Hooks are delivered via `--settings` flag for all sessions (main repo and worktree) -- Kangentic never writes to `.claude/settings.local.json`.
- **Hook identification** -- a bridge name plus a Kangentic marker (see Hook Identification above) prevents touching user hooks.
- **Backup on strip** -- Hook removal backs up settings before modification, restores on failure.
- **Orphan dedup** -- on session resume, old PTY is killed and its file paths nulled before new PTY spawns. Prevents stale `onExit` handlers from deleting files the new session needs.
- **Trust pre-population.** Before each spawn, the Claude adapter's `ensure_trust` trusts the agent's working directory and the repository it belongs to in Claude's state file (`~/.claude.json`, or the one inside an inherited `CLAUDE_CONFIG_DIR`), so Claude Code doesn't prompt for trust on first run. Claude Code 2.1.337 keys folder trust by repository, so the repository root's entry is what skips the dialog, and some roots are never trusted ([Claude Code](../../integrations/agents/claude-code.md#trust-management)).
- **Synchronous shutdown** -- DB records marked suspended, mature PTYs force-killed immediately. A session whose console close is graceful (Claude on Windows and Linux) is closed at once. A young typed-into session's force-kill waits out a 1500 ms exit-sequence grace on a timer inside the bounded wait for the terminals that the quit already holds for, never as an added async phase. Files persist for recovery on next launch.

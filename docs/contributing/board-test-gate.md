---
type: Guide
title: Board test gate
description: How the Code Review, Testing and Merge columns gate a change on this repo's own board through a pull request and its checks on GitHub, what each column's skill runs, how a red check in Merge sends the task back to Testing and the cap on that loop, why a review pass commits in the task's own worktree, and the Ready or Blocked verdict and ledger it leaves.
tags: [contributing, testing, code-review, board]
sources:
  - resource: .claude/skills/code-review/SKILL.md
  - resource: .claude/skills/pull-request/SKILL.md
  - resource: .claude/skills/merge-pull-request/SKILL.md
  - resource: .claude/skills/merge-back/SKILL.md
  - resource: scripts/review-verdict.mjs
---
# Board test gate

The maintainers work on this repo from a Kangentic board, and a card lands through a pull request. A contributor needs
none of it: [CONTRIBUTING.md](../../CONTRIBUTING.md) has the way in through a pull request of their own. Moving a task into the **Testing** column runs `/pull-request`: it rebases the branch onto
`origin/main`, checks the format, pushes, opens the pull request, waits for its checks on GitHub, and fixes what they find.
Moving it into **Merge** runs `/merge-pull-request`: it merges the pull request when every check is green and the branch is up to date,
then fast-forwards local `main`. `/test` is for **manual local runs** only and is not wired to a column.

What the checks are, and how to run one of them here, is in [Checks on GitHub](github-checks.md). `main` needs the check `Complete` and a
branch that is up to date. So the tree that lands is the tree that was tested, and the push to `main` does not test it again.

One way goes past that. `/merge-back` pushes a small change straight to `main`, such as the board file or a document, and only when a
maintainer asks for it. It needs an admin of the repository, whom the rule on `main` lets past. A forced push and the deletion of `main`
stay closed to admins too. A push of documents, skills and board settings alone carries `[skip ci]`. Any other starts the whole check on `main`.

Each push starts a whole run, so there are few. The documents get their second look before the first push, one push mends every failure that
a run has shown by the time the mend is tested, and a branch catches up with `main` once, in Merge.

Each check plays once, in the cheapest place that catches it, and for nearly all of them that is the pull request.

- **Executing** plays the tests it wrote or changed, by name. How much more it compiles is the agent's judgment. A small, sure change goes on as
  it is. A large or risky one is compiled early, by the agent that still knows it, with `node scripts/port-check.mjs main --own`.
  `.claude/skills/port-module/SKILL.md` has the reasons and three examples. The body of its last commit says what it checked and what it left.
- **Code Review** reads. It plays `node scripts/port-check.mjs main --short`, which compiles nothing of the app, and the tests of each place it
  mended. That is also the only place that asks the Electron code whether a changed recording still holds. When the pass compiled nothing, its summary says so.
- **Testing** compiles before the push only for a test that it wrote itself, or when the rebase had a conflict in a Rust file.
- **The night** plays every line of the parts that stand in for a library, because their pages need the answers of Windows. Executing plays a part it changed.

Before each push both skills run `cargo tools public-scan` over the new commits, because everybody can read them from then on.

Each run ends on a line the board reads. `PR: ready to merge` moves the task to Merge, and
`PR: merged` moves it to Done. A stop that needs a person ends on `Needs owner:` and stays where
it is, with the `agent-stopped` mark and a notice.

Merge runs one agent at a time (`maxAgents: 1`), because each landing moves `main`, and a second one would have to rebase and wait for
its checks again. No other column has a limit. In Testing GitHub does the work, and with more than three runs at once some jobs wait there for
a computer.

When a check goes red after the rebase in Merge, `/merge-pull-request` ends on `PR: checks red`, the Merge column's "Back
to Testing" row moves the task, and `/pull-request` fixes it there. The back-route runs at most twice on
a task, and Testing's "On to Merge" row allows one more run than that, since a row's Frequency counts
across the board's own moves. A third failure finds the row spent and the card stops in Merge, so a
`main` that stays broken cannot bounce a task forever.

## The Code Review column

Upstream of both, the **Code Review** column runs `/code-review` as an isolated column agent in the
task's OWN worktree (`isolated` isolates the conversation, not the filesystem; see
[Isolated Sessions](../architecture/sessions/spawn-flow.md#isolated-sessions-per-column-session-model)). Entering the
column suspends the task agent's session and ends its terminal, so the two never overlap, but it leaves
that agent's UNCOMMITTED work in the shared tree, which is why the review pass commits by set math
over `git status` and never `git add -A`.

It measures a port branch against the original it ports. One finder per range of the change compares the
Rust with the TypeScript and names branches no recording reaches, and one more reads for everything
else.

The pass fixes every finding it verifies (Lows included), applies its recommended option on a
decision and lists the alternative, adds tests, and commits that pass itself, so Testing can open on
a branch carrying a `*(review)` commit no local agent authored. That is expected, not corruption.

The pass ends with a verdict computed by `scripts/review-verdict.mjs`: **Ready** (move to Testing) or
**Blocked** (move back to Executing and do the named steps). A step only a person can do adds a
`Needs owner:` line below the verdict, which neither Code Review row matches, so the card stops
there on the first report with the `agent-stopped` mark, and the person answers in that session.
There is no "skipped" status, and the commit body carries a `Refuted:`/`Decisions:` ledger the next pass reads. A branch with nothing to
review ends Blocked too (`--no-changes`), since on the board it means Executing committed nothing.
Task 916's review ended on a bare "No changes to review." that neither Code Review row matched, and
the workflow moved the task on to Testing unreviewed. A finished pass normally
leaves the tree clean; a fix on an already-dirty path stays uncommitted by design, so a dirty tree
means the pass is either in flight or left those paths deliberately mixed.

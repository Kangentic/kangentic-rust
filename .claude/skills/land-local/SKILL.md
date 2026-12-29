---
name: land-local
description: Land a tested task branch on this computer's main with a local fast-forward. No column runs it any more. The Merge column runs /merge-pull-request.
allowed-tools: Read, Glob, Grep, Edit, Bash(git:*), Bash(npm:*), Bash(npx:*), Bash(node:*), Bash(cargo:*)
---

# Land Local

**Out of use.** The Merge column runs `/merge-pull-request`. This one stays until two cards went through pull requests.

Fast-forward the main checkout's `main` to a task's tested branch. This is the **Merge column**
skill. After that it pushes `main` to this repo's own `origin`, and nothing else: no fetch, no PR.

A run that landed ends on the line `Merge: landed`, and the Merge column's "Finish" turn-end
automation (`kangentic.json`) reads that line and moves the task to Done. A run whose tests failed
ends on `Merge: tests failed`, and the "Back to Testing" automation sends the task back, where
`/test-local` fixes it. Moving a card into Merge is the user's go-ahead to land it, so do not ask.

**Usage:** `/land-local`

## Pre-flight Checks

All commands run from the **current working directory**, one command per Bash call. Reach the main
checkout with `git -C <projectRoot>`. A stop here is a hold: report it and end on
`Needs owner: <what it needs>`.

1. CWD must contain `.kangentic/worktrees/`. If it does not, stop: this skill runs in a task's
   worktree. `<projectRoot>` is the path with `.kangentic/worktrees/<slug>` removed.
2. `<branch>` is `git rev-parse --abbrev-ref HEAD`. If it prints `HEAD` (detached), stop.
3. `<base>` is `git config kangentic.baseBranch`, or `main` when that is empty or
   `git show-ref --verify --quiet refs/heads/<base>` fails.
4. `git -C <projectRoot> rev-parse --abbrev-ref HEAD` must print `<base>`. If it does not, stop. Never
   switch the main checkout's branch.
5. `git status --porcelain` must be empty, because work that is not committed is lost when Done removes
   the worktree. The worktree belongs to this task alone, so commit what it lists with `/commit`, and
   Step 2 tests it. Leave out a `package-lock.json` this task did not mean to change
   (`git checkout -- package-lock.json`).

**Always use the local `<base>`, never `origin/<base>`.** Tasks land on the local one, so `origin/<base>` can be
behind.

## Step 1 - Rebase if the base moved

Run `git merge-base --is-ancestor <base> HEAD`. Exit 0 means the branch already sits on `<base>`.
Exit 1 means another task landed since: run `git rebase <base>`.

Resolve conflicts yourself. Keep both changes when they can both stand. When they cannot, what already
landed on `<base>` wins, and you rework this branch's change to fit it. Name each such choice in your
report. Never leave a half-finished rebase.

When `Cargo.lock` conflicts, never merge it by hand. Run `git checkout --ours -- Cargo.lock` (in a
rebase, that is `<base>`'s copy), then `cargo metadata --format-version 1`, which adds this branch's
crates, then `git add Cargo.lock` and `git -c core.editor=true rebase --continue`.

## Step 2 - Retest what was not tested

`/test-local` ended its report with `Tested commit: <sha>`. Compare it with `git rev-parse HEAD`.

- **The same commit:** the tests already passed on this exact code. Go to Step 3.
- **A different commit, and only notes changed:** `git diff --name-only <tested sha> HEAD` lists nothing but
  `.md` files. The code is what was tested. Go to Step 3.
- **Any other difference, or no such line in this conversation:** read
  `.claude/skills/test-local/SKILL.md` and run its Step 2, and its Step 3 when that asks for it, with
  its rule about ignored Rust tests and Step 4's rules about a crashed worker, a frozen Electron
  test and what runs again after a whole run. For almost every card that is one command. When everything passes, go to Step 3. When
  something fails, fix nothing here: name the failing tests and end on the line `Merge: tests failed`, alone.

## Step 3 - Land it

Before anything lands, look at what everybody would see: `node scripts/public-scan.mjs <base>..HEAD`. After the landing it cannot be
taken back. `Public scan: passed` lets it land, and a line with `later` stops nothing. For a line with `STOP`:

- **In a file:** take it out, commit with `/commit`, and look again. When an older commit of this branch still shows it, make the
  branch's commits into one: `git reset --soft <base>`, then `/commit`. A name of a project, a home folder or a key may stay in no commit.
- **In the text of a commit:** the same, with a new text.
- Then Step 2 decides again what has to be tested.
- **It could not look** (it ends with 2): end on `Needs owner:` with what it said.

1. Run `git -C <projectRoot> merge --ff-only <branch>`.
2. If git refuses because `<base>` moved again, go back to Step 1 once.
3. If git refuses because files in the main checkout have uncommitted changes, stop. Name the files
   and end on `Needs owner:`. Never stash, reset or discard anything there.
4. Never land any other way: no merge commit, no `--force`, and no push in place of it.

## Step 4 - Report

1. Confirm `git rev-list --count <base>..HEAD` prints 0 and `git status --porcelain` is empty. If
   either is wrong, the work has not all landed, so end on `Needs owner:` and say what is left.
2. Name the branch, the commits that landed, and whether Step 2 ran the tests again.
3. When the landed commits changed `package-lock.json`, say that `<projectRoot>` needs `npm install`.
   Do not run it there.
4. Push what landed, only when `<base>` is `main` and `git remote get-url origin` names `Kangentic/kangentic-rust`:
   first `node scripts/public-scan.mjs --push`, which reads all that would go up and asks whether it may go to that address. Unless it
   ends on `Public scan: passed`, push nothing and say so in the report with its lines, without a word they stand for. Another card may
   have landed what it names. Then run `git push origin main` once, from this worktree, with a timeout of 5 minutes. Never force it, and push no other branch
   and no tag. When it fails or is refused, do not try again or another way, and do not fetch or rebase onto `origin`. The task has landed
   all the same, and the next push takes it along. Say in the report whether it went through, with the reason when not.
5. End on the line `Merge: landed`, alone.

## Outcome line

The Merge column's two turn-end rows are Text matches on the last line of your final message. This
section and those rows change together (`tests/unit/board-turn-end-contracts.test.ts` fails when they
drift).

- `Merge: landed` comes only from Step 4, after both of its checks held. A push that failed changes nothing about it. The "Finish" row moves the
  task to Done, and Done removes the worktree.
- `Merge: tests failed` comes only from Step 2. The "Back to Testing" row moves the task to Testing.
  Its Frequency caps how often that happens to one task, so print the line every time and count
  nothing.
- Every other stop ends on `Needs owner: <the question>`, which neither row matches, so the card stays
  in Merge and the board marks it stopped.

## Rules

- Push only as Step 4 says. Never fetch or open a PR.
- One command per Bash call. Conventional commit messages, in the style of
  `.claude/rules/writing-style.md`.

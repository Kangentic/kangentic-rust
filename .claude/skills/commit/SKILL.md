---
name: commit
description: Create a LOCAL commit only - stage and commit on the current branch with no push and no rebase. Use for "commit" / "commit changes" / "commit current changes" / "save my work". NOT for testing or landing a task (the board runs /pull-request and /merge-pull-request for that).
allowed-tools: Read, Glob, Grep, Bash(git:*), Bash(node:*), Write
argument-hint: [commit message]
---

# Commit

Create a local commit of the current changes. Does NOT push, rebase, fetch, or run
heavy validation. The point is a fast, safe snapshot of the working tree (for example,
to protect changes before testing in `/preview`, or to capture changes made while
testing). A task's commits land on `main` through the board: Testing runs `/pull-request`, and Merge runs
`/merge-pull-request`.

**Usage:** `/commit [commit message]`

- `/commit` - auto-generates a conventional-commit message from the diff
- `/commit fix the resize race` - uses the provided text, prepending a type prefix if missing

## Rules

**CRITICAL: No chained commands.** Every Bash call must contain exactly ONE command. Never use
`&&`, `||`, `|`, or `;`. For git in another directory use `git -C <path>`, never `cd <path> &&
git ...` (triggers an unbypassable security prompt). Never use `$(...)` or backtick command
substitution. Never write to `.git/` (in worktrees `.git` is a file, not a directory).

This skill never pushes, rebases, fetches, force-pushes, or amends. It only stages and creates a
new local commit.

## Step 0 - Confirm intent

**In a task's worktree** (CWD contains `.kangentic/worktrees/`), the board column the card is in is the
go-ahead for a local commit. Do not ask. Cards run with nobody watching, and a question stops one.

**Anywhere else**, such as the main checkout, ask once before proceeding when the user has not already
explicitly approved committing in this turn.

Do NOT run `npm ci`, `npm install`, `npm run typecheck`, or `npm run lint` here. A local commit
is a snapshot and must stay fast; running `npm ci` would also break the `node_modules` junction a
running `/preview --electron` relies on. The whole check runs on GitHub, for the pull request.

## Step 1 - Inspect the working tree

1. Run `git rev-parse --abbrev-ref HEAD` to get the branch. If `HEAD` (detached), warn and stop.
2. Run `git status --porcelain`. If empty, report "nothing to commit" and stop.
3. Show the user `git status` and `git diff --stat` so they can see what will be committed.

## Step 2 - Determine the commit message

Use conventional-commit format (`type(scope): subject`). Keep every body line under 100 characters,
because commitlint refuses a longer one.

- If a message argument was provided:
  - If it already starts with a conventional prefix (`feat:`, `fix:`, `refactor:`, `chore:`,
    `docs:`, `test:`, `style:`, `perf:`, `ci:`, `build:`, optionally with `!` before the colon
    and an optional `(scope)`), use it as-is.
  - Otherwise analyze the diff to pick the right type and prepend it (e.g. `added dark mode`
    becomes `feat: added dark mode`).
- If no argument was provided, read the diff (`git diff` and `git diff --cached`) and draft a
  concise conventional-commit message:
  - `feat:` new capability, `fix:` bug fix, `refactor:` no behavior change, `chore:` maintenance,
    `docs:` docs only, `test:` tests only, `style:` formatting, `perf:` performance, `ci:` CI,
    `build:` build system. Add `!` for a breaking change. Scope is optional but encouraged for
    multi-area changes.
- House writing style in the message, punctuation bans included (see `.claude/rules/writing-style.md`).
- **Write it for a public repo.** Everybody can read it from the minute it is pushed, and nothing takes it back. So it
  names no person and quotes none. It gives the reason itself. It names no other project, nothing about this computer, no task
  number and no path in the private notes. A bug that somebody could misuse stays out of it. Name it
  only in your report, where the card says. Without a card, report it as `SECURITY.md` says.

## Step 3 - Stage and commit

1. Write the commit message with the **Write tool** to a file name you have not used yet, such as
   `.kangentic/commit-<two or three words>.tmp` (resolved from CWD, never an absolute or system-temp
   path). `.kangentic/` is gitignored, so it is never staged. A used name is a trap: the hook that
   deletes `COMMIT_MSG.tmp` does not run in a worktree, Write then refuses the old file, and git commits
   under the previous message.
2. Stage everything: `git add -A`

   When the tree holds changes this session did not write:
   - **In a task's worktree** they are still this task's work, usually a fix `/code-review` left
     uncommitted on purpose. Read them with `git diff`, commit them too, and say so in the body. Leave
     out a file that looks like a secret (`.env`, a key, a credentials file) and name it in your report.
   - **Anywhere else** `git add -A` would sweep in someone else's work, so confirm with the user first.
3. Look at what it would show: `cargo tools public-scan --staged --message <that file>`. This skill never amends, so the
   look comes before the commit.
   - A line with `STOP` names the place and the kind, never the words. Take them out, `git add -A`, and look again. What the
     code needs gets a made-up value. When the scan is wrong, mend the scan (`crates/port-tools/repo-tools/src/public_scan/`, with a test).
   - A line with `later` stops nothing. Take it out of the message all the same.
   - When it ends with "cannot be read", the list of names is missing on this computer. Commit, and say in the report that nobody looked.
4. Commit: `git commit -F <that file>`, and read the subject git prints. It has to be the new one.

## Step 4 - Report

Report the new commit's short hash and subject, the branch it landed on, and the file count.
Say that this is a local commit only.

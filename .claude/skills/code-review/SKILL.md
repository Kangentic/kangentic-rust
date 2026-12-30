---
name: code-review
description: Review a port branch against the original it ports (finders compare each range of the Rust with the TypeScript and name branches no recording reaches), fix what holds up, commit locally, and end on Verdict Ready or Blocked from a script. This is the skill of the board's Code Review column.
allowed-tools: Read, Glob, Grep, Edit, Write, Bash(git:*), Bash(npm:*), Bash(npx:*), Bash(node:*), Agent
argument-hint: "[base-ref] [review-only]"
---

# Code review

Review what this branch adds, fix what holds up, commit, and end on the verdict a script prints. This is the Code Review column's skill, and it runs in a session of its own.

**Arguments:** $ARGUMENTS. A base ref (`main` when none is given), and `review-only`, which reports and changes nothing.

**The original is the measure.** The port does what 0.74.0 does, bugs included. You did not write this code, so take no comment, commit message or test as proof that it is right. Where the Rust and the original differ, the Rust is wrong, unless the card or a rule says otherwise.

**Write only inside the card's own crates,** plus `Cargo.lock` and what the card says it may change. Other cards land at the same time, and an edit to a shared file makes them conflict. `src/` is frozen. A problem elsewhere is `refuted` with the reason `outside this card's crates`. The one exception is a crate that no longer builds on `main`: fix that, because it stops every card.

`<reviewDir>` below is the folder `code-review` in your session's scratchpad. Write its path with forward slashes in a Bash command.

## 1. See the change

1. Start `node scripts/port-check.mjs <base> --own` with `run_in_background`, because a first build can pass the 10 minutes a foreground call gets. Keep your turn open until it has ended, here and in the last run: when memory is short, Claude Code stops the background commands of a session whose turn has ended. Wait with `node scripts/port-wait.mjs target/port-check.log "^Rust checks:" 10 --new`, and again after ten minutes. Read its result before step 3. It is also the only check that a changed recording is still what the Electron code answers. A step it reports as failed is a Critical finding, and a run that was cut off is no result.
   **When it ends on `Rust checks: the crates on GitHub`,** the branch changed too much for this computer. It played the short steps and all tests of each changed part that stands in for a library here, and printed the
   command for the rest. Do Steps 1 to 3 of `.claude/skills/run-on-github/SKILL.md` with that command, in the background, and read the code meanwhile.
   Read the file and do the steps. Do not invoke the skill. A red job is a Critical finding too. GitHub sees commits only, so name in the report what was open.
2. Run `git diff <base>...HEAD --stat`, `git status --porcelain`, and `git log --grep="(review)" --format="%H%n%B" <base>..HEAD`. The last one shows earlier passes and what they settled. Do not raise a settled point again without new evidence.
3. With no commit and no open file, run `node scripts/review-verdict.mjs --no-changes <base>`, paste its output as your whole last message, and stop.
4. Build the pack: `cargo tools review-pack <from> --out-dir <reviewDir> --shard-lines 2500`. `<from>` is the base. After an earlier pass it is the parent of the first commit of the newest pass, so only that pass's fixes and what came after them are read again. Commits that a command made, such as a move of folders or a new format, are not for finders: the branch has them first, each with its command in the commit body. Run each command again on the commit before it, in a throwaway clone, and compare the trees. A difference is a finding. Then `<from>` is the last of these commits. The command also writes the files that were already open to `<reviewDir>/REVIEW_PREEXISTING_DIRTY.tmp`.
5. Copy the originals without their comments: `node scripts/port-read.mjs <reviewDir>/originals <each path in the crate's sources>`.

## 2. Send the finders, before you read any code yourself

They read the whole change so that you do not have to. Your own context is the expensive one: read later only what a finding points at. Launch these in one message, all with `subagent_type: "review-finder"`:

- **Behavior, one per range on the pack's `shards:` line.** Leave out a range that holds only plain types, generated tables or recordings, which `port-check.mjs` proves. Two questions:
  - Where does the Rust do something else than the original, and for which input? Look at order, rounding, empty and missing values, text length and case, time zones, errors that are swallowed or thrown, and what happens when two calls overlap.
  - Which branch of the original does no recording reach, so that a wrong port would still pass?
- **The rest, one over the whole pack** (two when it passes 8,000 lines). `.claude/rules/rust-port.md` and `.claude/rules/writing-style.md`, code nobody needs, a copy of something a crate on `main` has, a slow path a user would notice, a lock held too long, and paths or line endings that differ between Windows, macOS and Linux.
- **Uses, one,** only when another crate on `main` already uses this one, or the change removes a public name. It gets the changed public names, not the pack, and searches for what no longer fits.

A pack under 400 lines needs no finder. Read it yourself with the same questions.

Each prompt holds: what the change does in three neutral lines, the pack's path with the header lines and the one range to read, the originals to compare with, the questions above, the crates it may judge, and this return shape: severity, `file:line`, what differs, the input that shows it, and the fix. It says to report nothing it cannot show with an input or a line, and to end with the files it read beyond the pack.

## 3. Check and fix

Wait for all of them. Then check each finding against the original and the code, and drop what does not hold. Never take a finder's word for what the original does. Write `<reviewDir>/findings.json` as soon as you have settled them and keep it current, so a compaction loses nothing:

```json
{ "checks": { "typecheck": "pass", "hmrVitest": "none", "scopedTests": "pass" },
  "findings": [{ "id": 1, "severity": "high", "category": "Behavior", "location": "crates/a/src/b.rs:42",
    "file": "crates/a/src/b.rs", "symbol": "parse", "mechanism": "short phrase naming the defect",
    "status": "fixed" }] }
```

`typecheck` and `scopedTests` both carry the result of `port-check.mjs`. Every finding ends as one of these:

- **`fixed`.** The default, for a Low too. When two answers are valid, take the one you would recommend and add `"decision": { "chosen": "...", "alternative": "..." }`.
- **`refuted`,** with a `reason`.
- **`blocked`,** with a `reason` and a `step`: exactly what the task's agent has to do. Only for work you tried and could not finish here. It sends the card back.
- **`blocked` with `"needsOwner": true`.** Only a person can do the step. It stops the card, so use it for nothing else. A check that needs the VM is not one: name it in the report.

A missing test is a recording first: add the input to `fixtures/record.ts`, record again, and let the fixture test read it. Write a plain Rust test only for what cannot be recorded. Never edit a recording by hand. Fix the cause and keep the fix small. Do not restyle code that works.

One round. Before the last check, every finding has its row, a test gap too, and any second look you ask for is done. A second look after the commit starts it all again: more reading, more tests and another full check.

Then run `node scripts/port-format.mjs`, and `node scripts/port-check.mjs <base> --own` once more. It looks only at what changed since it passed. Write the report while it runs, not after it. When a fix breaks it, undo that fix and try another way once. After that the finding is `blocked`.

When that last check failed in tests only, mend them and run it again. It then takes only the crates of those tests and what you changed. Never add `--again`.

**With the crates on GitHub** the order is another one. Commit your fixes first (section 4). Then run `port-check.mjs` as above, push to the same `trial/` branch and
start its command again. Mend what that run finds in one more commit, and play it once more. At the end take the branch away (Step 5 of that skill).

With `--own` the check covers the crates the branch changed. Start nothing here for the crates that only use them, for the screens or for the test container: the pull request plays all of these on GitHub, and `/pull-request` fixes what they find.

## 4. Commit

Only what this pass changed, never `git add -A`: the files open now, minus the ones in `REVIEW_PREEXISTING_DIRTY.tmp`. Leave a file that was already open uncommitted, and name it in the report.

1. `node scripts/review-verdict.mjs <reviewDir>/findings.json --ledger` prints the `Refuted:` and `Decisions:` lines. Exit code 2 names what is wrong in the file.
2. Write `<reviewDir>/commit-1.tmp`, and the next number for each later commit, because Write refuses a used file and git would commit the old text: `fix(review):`, `refactor(review):` or `test(review):` with a subject, one line per fix, an empty line, and the ledger as printed. The scope is always `review`, because the next pass finds this commit by it.
3. `git add` the new files, then `git commit <every path> -F <that file>`. Without the paths, git commits whatever else was staged.

With nothing to commit but a ledger to keep: `git commit --allow-empty --only -F <that file>`. Never amend. Never push the branch of the card or `main`: the `trial/` branch of a run on GitHub is the only push.

## 5. Report

Short: a table of the findings (severity, `file:line`, what, status), the tests and recordings added, the commit, and any file left open. Then run `node scripts/review-verdict.mjs <reviewDir>/findings.json` and paste its output as the last thing you write. Its last line, `Verdict: Ready` or `Verdict: Blocked`, moves the card, so nothing follows it.

If the session goes on after the report, commit what follows as another `*(review)` commit, update the findings file, and end on the script's output again.

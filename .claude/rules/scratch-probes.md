---
paths:
  - "scripts/**"
  - ".github/workflows/**"
---
# Rule: a probe outlives its task only when a decision cites it

A probe answers one question, and most answers end the probe's use. Scratch got past us in three
places that nothing checked. Committed `scripts/probe-*` files stayed long after their feature
landed: eight from April and May 2026 were cited nowhere. On 2026-12-01, four leftover probe runs
and one pushed worktree branch had to be cleaned up by hand. A workflow stays in the Actions list
while any of its runs exist, after its file and its branch are gone.

## The rule

- **A probe a decision rests on is committed** as `scripts/probe-<name>` (a file, or a folder for a
  rig), and named where that decision lives: a source comment, a doc, a rule, a test or a workflow.
  A helper the probe uses (`probe-ssh-daemon.entry.ts`) counts as named through that probe.
- **Any other probe stays in the scratchpad.** That covers one that only answered a question for
  the task at hand, and one whose answer is already written down without it.
- **No probe runs on GitHub.** A pull request starts `rust-ci.yml` and nothing else, so a probe that
  needs another operating system waits for a machine that has it. Name it in your report.

## Enforcement (self-maintaining)

- **Test (mechanical, CI):** `tests/unit/probe-scripts-cited.test.ts` fails on any `scripts/probe-*`
  file or folder that nothing outside `scripts/` names, directly or through a named probe. A
  probe's own `Usage:` line does not count, and neither do two probes that name only each other.
  It mutates the real tree in memory (the SSH daemon's citations removed, a fake probe added, a
  longer name beside it) so a collector that stops matching fails rather than passes.
- **Review:** whether a cited probe still backs its decision is judgment, left to `/code-review`.

## Scope

Probe scripts under `scripts/` and probe workflows under `.github/workflows/`. A script not named
`probe-*`, such as a `*-rig.mjs`, is out of the test's reach, so a new probe takes the `probe-`
name even when it is a rig.

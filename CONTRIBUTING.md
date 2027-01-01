# Contributing to Kangentic

Thank you for your interest in contributing to Kangentic! This guide covers everything you need to know to get started.

This repository is the Rust port of the [Kangentic desktop app](https://github.com/Kangentic/kangentic), which is an
Electron app. The port does what version 0.74.0 does, with the same behavior, look and texts.

- **The Rust app is in `crates/`.** That is where changes go.
- **The Electron code in `src/` is a frozen reference.** It is what the port is compared with, so no pull request here
  changes it, or a test of it, to make the port pass.
- **What 0.74.0 does wrong, the port does too.** A pull request that brings the Rust app closer to 0.74.0 is welcome.
  A new feature, a redesign or a fix of something 0.74.0 does as well belongs in the desktop repo.
- **This repository publishes no release.** To use Kangentic, install it from the
  [desktop repo](https://github.com/Kangentic/kangentic).

## Ideas, questions and bugs

Discussions are for discussing. Issues are concrete work: each one is a single feature or bug that someone can pick up.

Please write issues, discussions and pull requests in English, so everyone can follow them. Machine translation is fine, and you can add the original text below it.

- Feature requests start in the desktop repo, in [Discussions > Ideas](https://github.com/Kangentic/kangentic/discussions/categories/ideas). A post with several ideas is fine there. When we take an idea on, we open one issue for it and link it back to the discussion. A proposal for a feature, design, or architecture change starts here too, before any code (see [Propose before you build](#propose-before-you-build)).
- Questions go in [Discussions > Q&A](https://github.com/Kangentic/kangentic/discussions/categories/q-a).
- Bugs in the app you installed go in the desktop repo's [Issues](https://github.com/Kangentic/kangentic/issues/new/choose), one bug per issue, through the Bug Report form.
- Bugs in the Rust app go in [this repository's Issues](https://github.com/Kangentic/kangentic-rust/issues/new/choose). Say what the Rust app does and what 0.74.0 does.
- Security problems never go in an issue. [SECURITY.md](SECURITY.md) says how to report one.

## Contributor License Agreement (CLA)

**All contributors must sign a CLA before their first pull request can be merged.**

No bot asks for it in this repository, so a maintainer does, on your first PR. Read [CLA.md](CLA.md), then sign by adding a comment to the PR that says only this. You do it once:

```
I have read the CLA Document and I hereby sign the CLA
```

### Why we require a CLA

Kangentic is dual-licensed. The public open-source version uses the [AGPLv3 license](LICENSE), and we also offer commercial licenses for organizations that need proprietary modifications. The CLA ensures we can continue offering both licensing options as the project grows.

**What the CLA says (in plain language):**

- You grant VORPAHL LLC a perpetual, worldwide, non-exclusive, royalty-free license to use, modify, sublicense, and distribute your contribution under any license
- You retain full copyright to your contribution. You can use it however you want
- You confirm you have the right to make this grant (i.e., you wrote the code yourself or have permission)
- If your contribution includes third-party code, you must identify it and its license in the PR description

The CLA is modeled after the [Apache Individual Contributor License Agreement](https://www.apache.org/licenses/icla.pdf), which is widely used and well-understood in the open-source community. The full text is in [CLA.md](CLA.md).

## Getting Started

### Prerequisites

- [Rust](https://rustup.rs/) 1.93 or newer through `rustup`, with the target of the page: `rustup target add wasm32-unknown-unknown`
- Windows: the C++ build tools of Visual Studio. macOS: the Xcode Command Line Tools. Linux: a C compiler, `pkg-config` and the development packages of GTK 3 and WebKitGTK 4.1. `scripts/port-box/setup.sh` has the names of the Ubuntu packages
- [Node.js](https://nodejs.org/) 22.14+ or 24+. The app does not run on Node, but the check scripts and the git hooks do
- Git 2.26+
- For the screen tests, the browser they run in: `npx playwright install chromium`, after the setup below
- For the tests in the test container, [Docker](https://www.docker.com/)

You need no agent CLI. The tests and previews use mock agents. See
[docs/contributing/rust-app.md](docs/contributing/rust-app.md) for the full setup.

### Setup

Fork the repository on GitHub first, and clone your fork. You cannot push to this one, and a coding agent tells by `origin` that
your PR comes from a fork.

```bash
git clone https://github.com/<you>/kangentic-rust.git
cd kangentic-rust
npm ci
node scripts/port-preview.mjs --live
```

That opens the app and shows your edits in the open window. The first time it stops and names a tool that is missing,
first `dx` and then Tailwind, and prints how to get it. Tailwind is one file: download the one of your system from the page it
names, and save it under the path and the name it prints. On macOS and Linux, make it executable with `chmod +x`. Then run the
command again. The first build takes minutes and the next ones seconds. `The window is process <number>` in the output means
that the window is open. The command ends with Ctrl+C, or when you close the window.

On Linux, build the program that draws the window once before you first run `node scripts/port-preview.mjs --live`. The first
command prints the folder for `CEF_PATH`:

```bash
node scripts/port-chromium.mjs get
CEF_PATH=<folder> cargo build -p kangentic-chromium-pane --features engine --bin kangentic-chromium
```

The tests of one crate are `cargo test -p <name>`. The name is in the `Cargo.toml` of its folder: `crates/main/git/core` is
`kangentic-git-core`.

Do not run `npm start` here. It starts the Electron reference on the data of the Kangentic you have installed.

### Starting the app needs a throwaway project

The app opens only projects inside the `test-projects` folder of its own data folder. It refuses every other folder, and
it refuses to start on the data of an installed Kangentic. A project's worktrees and sessions live in the project itself,
so this keeps a bug in the port away from your real work. Neither check has a switch.

The first start makes such a project, "Test project", and opens it. There are two ways to get another one:

- **Put a small Git repository you can lose into `test-projects`.** Set `KANGENTIC_DATA_DIR` to an absolute path of an
  empty folder before you start the app, and put the repository in `test-projects` inside that folder. Then open it
  from the app.
- **Start a preview.** It needs a Git worktree below `.kangentic/worktrees/`, which
  `git worktree add .kangentic/worktrees/<name>` makes. There `node scripts/port-preview.mjs` opens the app on
  copies of that worktree and deletes its data when it ends.

`live` starts no agents and no terminals. A preview on Windows starts them, with a mock agent, and on macOS and Linux it
does not. [docs/contributing/rust-app.md](docs/contributing/rust-app.md) has every command, the options of a preview and
where the data goes.

### Where the conventions live

The authoritative conventions for this codebase are [AGENTS.md](AGENTS.md) and the focused rule files
in [.claude/rules/](.claude/rules/). Each rule names how it is enforced (a test, a lint, a script,
or code review). The rules named `rust-*.md` are about the Rust app, and many of the others describe the
Electron code whose behavior it keeps. The sections below distill the human-relevant subset so you do not have to read all
of them before your first PR, but those files are the source of truth if anything here is ambiguous.

### Working with a coding agent

Claude Code and Cursor read the same instructions. Both load `AGENTS.md` (Claude Code through the
import in `CLAUDE.md`), and both load the skills in `.claude/skills/`. Cursor cannot use
`.claude/rules/` or `.claude/agents/` as written, so `npm run cursor:rules` writes a copy of each
rule to `.cursor/rules/` and of each subagent to `.cursor/agents/`. `npm install` runs
it too, so the copies stay current without a manual step. They are gitignored: edit the file in
`.claude/`, never the copy. In Cursor, the skills load through Cursor Settings, Agents, Third-Party
Imports, "Include Third-Party Plugins, Skills, and Other Configs", which is on by default. If you
install with scripts turned off, run `npm run cursor:rules` yourself. How it fits together, and what
to check when Cursor does not load something:
[docs/contributing/agent-instructions.md](docs/contributing/agent-instructions.md).

### Project Structure

```
crates/           # The Rust app, in the folders src/ has
  app/            # The program: the window, the page with every screen, the core process
  main/           # What the core does, one crate per subsystem
  renderer/       # The screens
  shared/         # What the core and the page both use
  libraries/      # What stands in for a JavaScript library
src/              # The Electron app of 0.74.0, unchanged
tests/
  app/            # Lists of the tests of the Rust app, and the few that are still TypeScript
  unit/ ui/ e2e/  # Tests of the Electron app, and unit tests of the repository's scripts and docs
docs/             # Docs as concepts by topic; start at docs/index.md
```

## Making Changes

### Branch Naming

Use descriptive branch names:
- `fix/session-resume-crash`
- `feature/multi-agent-support`
- `docs/update-architecture`

### Conventions

These are the conventions that most often need a maintainer follow-up when missed. Each notes how it
is enforced. The full set lives in [.claude/rules/](.claude/rules/).

- **The original decides.** Port what 0.74.0 does, exact text included. Prove it with a recording of the
  original or with the original's own test, never with a value worked out from the Rust code.
  (Enforced by review.)
- **Text formatting.** No em-dashes (U+2014) and no `--` used as punctuation in anything you author
  (code, comments, tests, docs, commit messages). Use a single dash for inline separators or
  restructure with a period. Em-dashes render as garbled characters on Windows consoles.
  (Enforced by a unit test plus review.)
- **Rust style.** No `unwrap`, `expect`, `panic!`, `todo!` or `dbg!` outside tests. `unsafe` only to call
  the system or a C library, with a `// SAFETY:` comment on each block. No lock is held across an
  `.await`. Full descriptive names (`current_index` not `cur_idx`). (Enforced by clippy; names by review.)
- **Outside access goes behind a trait.** Disk, clock, processes, network, databases and windows. The
  tests pass a fake. (Enforced by review.)
- **Libraries.** A new one needs a million downloads in 90 days or a thousand stars, a change in the last
  year, and a license that `cargo tools licenses` accepts. The full bar is in
  [rust-port.md](.claude/rules/rust-port.md).
- **UI conventions.** A screen looks like the original's: the same elements, classes and texts. Icons are
  the constants of `crates/renderer/kit/src/icon.rs`. Hover text is a `Tooltip`. Shown text goes
  through `t!("...")`. Use `data-testid` for test selectors. (Enforced by review.)
- **Cross-platform parity.** Code and tests must behave identically on Windows, macOS, and Linux.
  No hardcoded OS paths, tests that write only to temporary folders, and no
  pixel-exact or bare-timeout assertions. (Enforced by review.)
- **No personal info.** The repo is public. Never hardcode usernames, emails, or home-directory
  paths; use generic placeholders like `C:\Users\dev` in tests and examples. See
  [What never goes into a commit](#what-never-goes-into-a-commit).
- **Reuse before reimplement (DRY).** Search for an existing utility before adding a new one, and
  extract duplicated logic into a shared module instead of copying it. (Enforced by review.)
- **Docs stay in sync.** When a change makes a page under `docs/` wrong, update that page.
  (`cargo tools docs` finds a page that names something that is gone.)

### What never goes into a commit

A commit is public as soon as it is pushed, and deleting the line later does not take it back.
[no-personal-info.md](.claude/rules/no-personal-info.md) has the full rule. In short:

- No usernames, email addresses, home folders or other paths of your computer
- No keys, tokens or passwords
- No names of clients, customers or employers, and nothing that says where a bug was found
- No recording or transcript of your own agent sessions. Make the content up
- No description of a security problem, in the commit message either. Report it as [SECURITY.md](SECURITY.md) says

A `pre-push` hook looks for home folders, email addresses and keys in what you push (`cargo tools public-scan`). It does not find everything, and the first time it takes a few seconds to compile.

### Testing

See [docs/contributing/rust-app.md](docs/contributing/rust-app.md#tests) for where a test goes and how to write one.

- **One crate** (its logic, its markup, its recordings of the original): `cargo test -p <crate>`
- **Lints of one crate:** `cargo clippy --all-targets -p <crate>`
- **Screens** (`crates/port-tools/screen-tests/` and `tests/app/screens/`, a browser, a stand-in core): `node scripts/port-spec.mjs <files>` for some of
  them, `npm run test:screens` for all
- **The whole program** (`crates/port-tools/screen-tests/tests/end_to_end/`, mock agents): `npm run test:end-to-end`, in the test container

A test that starts an agent or ends a process is marked `#[ignore = "needs the VM"]` and runs only in the test
container, with `node scripts/port-box.mjs ignored <crate>`. Never run one directly on your computer. The container
plays the last commit, so commit first.

Stay scoped to what you changed while iterating (run only the tests you added or touched). Before you
open a PR, the quick local pass is:

```bash
node scripts/port-format.mjs
cargo test -p <crate> <name>
```

GitHub checks the rest for your pull request. For a change over many crates, `node scripts/port-check.mjs main --own` finds most of it
before that. It plays the lints and all tests of the crates you changed, and ends on `Rust checks: passed`.
When you changed a recording or its `record.ts`, run `node scripts/port-record.mjs <record.ts> --check`. No job on GitHub compares it with the original.

### Commit Messages

Commit messages must follow [Conventional Commits](https://www.conventionalcommits.org/): a
`commit-msg` git hook runs commitlint with `@commitlint/config-conventional` and rejects messages
that do not conform. The same hook also refuses a message identical to the previous commit's,
unless the commit is an amend, a merge, or a cherry-pick being finished. The format is:

```
type(scope): subject
```

Allowed types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`,
`revert`. Keep the subject short and in the imperative mood.

The scope is optional and is not checked by the hook. When you use one, prefer a scope already in use
over a new spelling of one (`agent` not `agents`, `session` not `sessions`, `db` not `database`).
These are the ones in most active use:

`agent` `session` `pty` `terminal` `command-terminal` `board` `backlog` `ui` `renderer` `ipc` `db`
`git` `worktree` `browser` `mcp` `activity` `mobile-bridge` `protocol` `settings` `changes` `pr`
`ci` `test` `e2e` `deps` `release`

The list is illustrative, not exhaustive. A new subsystem gets a new scope. Examples:

- `fix(session): resume when worktree branch is deleted`
- `feat(board): add keyboard shortcut for moving tasks between columns`
- `docs: clarify the E2E test setup`

## Propose before you build

Bug fixes and maintenance go straight to a PR. A new feature, or a change to Kangentic's design (what
people see) or architecture (how it works underneath), starts as a proposal, even a small one, so we
agree on its shape before anyone writes the code.

This repository takes no new feature and no redesign, because the port keeps the behavior of 0.74.0. Such a
proposal is for the desktop repo. A change to how the Rust app works underneath is proposed the same way.

### What needs a proposal

A UI or UX change that:

- adds a control, panel, dialog, menu, settings tab, or title-bar item
- moves, removes, or renames something people already use
- changes how the board, a task window, or the Command Terminal lays out or behaves

Or any change that:

- adds a feature, a setting, or a concept people have to learn, or changes a default
- adds a subsystem, or changes how an existing one works (sessions, worktrees, column automations,
  the activity engine)
- changes what Kangentic stores (a database migration, a `kangentic.json` field) or what agents are
  given (an MCP tool, a hook)
- adds a runtime dependency or a background process

If you are not sure, ask in Ideas. A short question there costs less than a rewrite.

No proposal is needed for bug fixes, maintenance, docs, tests, copy fixes, spacing and alignment,
translations, or bringing code or a screen in line with the conventions above. For a
visual fix, include a before and after screenshot in the PR.

### What a proposal holds

Post it in [Discussions > Ideas](https://github.com/Kangentic/kangentic/discussions/categories/ideas),
or on the feature's issue if it has one. It needs two things:

- **The problem.** What someone is trying to do and where Kangentic falls short today.
- **The shape of the change.** For a UI or UX change, draw it on the real screen it lands on: an
  annotated screenshot, a mockup, a short clip, or a link to a design canvas. Any tool is fine.
  The installed app, or the web demo (`npm run build:demo`, then `npm run demo:serve` and open
  `/demo/stage.html`), gives you a real screen to draw on. For anything else, describe how it works: which parts of Kangentic it touches,
  what changes for someone using it, and what it stores, migrates, or adds.

More detail helps if you have it, and can be worked out in the thread if you do not. For UI, that is
the empty and error states, the narrow window (the app's floor is 964x600), and the exact copy. For
anything else, it is the alternatives you considered.

A UI or UX change is judged against the UI conventions above and the rule files behind them:
[ui-conventions.md](.claude/rules/ui-conventions.md),
[settings-card-design.md](.claude/rules/settings-card-design.md),
[toast-shape.md](.claude/rules/toast-shape.md), and [one-tooltip.md](.claude/rules/one-tooltip.md).

A maintainer answers with a go-ahead, changes to the shape, or a reason it does not fit. The go-ahead
in that thread is the sign-off. Link it from your PR, and build to the shape that was agreed.

### PRs that skip the proposal

These are still welcome. Sometimes working code is the clearest way to show an idea. Review then
starts with the shape rather than the code, and the outcome can be:

- a request to reshape it before the code is reviewed
- a maintainer reworking it on your branch
- the idea folded into a maintainer's own change, with credit to you
- a decline, when it does not fit where the product is going

None of these is a judgment of your code. A shape that changes in review usually means rewriting much
of the code behind it, and a proposal is the cheaper place to find that out.

## Pull Requests

1. Create a branch from `main` in your fork. For a feature, design, or architecture change,
   agree on its shape first (see [Propose before you build](#propose-before-you-build))
2. Make your changes and add or update tests for them
3. Run the quick local pass above
4. Sign the CLA on your first PR, as [above](#contributor-license-agreement-cla)
5. Open the PR once the change is ready for review. Work in progress stays on your branch until
   then, not in a draft PR. The template prompts you for What / Why / How / Tests and a short
   checklist
6. Put `Fixes #<n>` in the description for the issue it resolves, so the merge closes it

### What to expect

- The check `Complete` on GitHub has to be green before your branch can merge. Say in
  the PR what you ran, and on which system.
- A maintainer may push follow-up commits to your branch for polish or hardening before merging.
  This is normal and not a reflection on your work; it is how we keep the bar consistent. A change
  that skipped the proposal can need more than polish (see
  [Propose before you build](#propose-before-you-build)).
- Small, focused PRs are easier to review and merge faster.

### Approvals and merging

A maintainer reviews your PR and, once it is approved, **merges it**. Contributors do not
need write access to the repository and are not expected to merge their own PRs; opening the PR from
your fork is all that is required from you.

An approval means the PR is accepted. The maintainer handles the final merge, and may push small
follow-up commits or wait to batch it with other changes first. If anything was applied to your branch,
the approval is a good moment to skim it. If you want to hold the merge (more changes are coming, or
you want a different squash), just say so in the PR thread.

Repeat contributors may be given the Triage role, which lets you assign issues (see Finding Work).
Merging stays with the maintainer.

### Agent-specific contributions

Kangentic supports many agent CLIs, and we do not hold a subscription to all of them. Anything
that needs a live, authenticated CLI is measured where we can and recorded honestly where we
cannot, so the gaps are written down rather than hidden. If you use one of these agents daily, you
are better placed than we are to close them.

The clearest example is auto_command delivery. Kangentic confirms that an injected command actually
became a user turn, and an agent only earns the last-resort recovery (restarting the session) once
two things have been proven for it. The per-agent status, what each one is still missing, and a
step-by-step recipe are in
[docs/architecture/automations/command-injection-support-matrix.md](docs/architecture/automations/command-injection-support-matrix.md#per-adapter-support-matrix). Partial results
are welcome: measuring an agent and reporting the numbers is useful on its own. Measure with the released app and
report to the desktop repo, because the Rust app starts no agent CLI of yours unless you ask a preview for it (`--real-agents`).

Bug reports for this area are most useful with the agent name, the task's `auto_command_state`, and
whether the session was local or remote.

## Finding Work

Anyone can work on an open issue that has no assignee. An assignee means someone already has it.

- Comment on the issue to say you are taking it, and a maintainer assigns it to you. GitHub only
  lets a maintainer assign someone who has commented on the issue or has access to the repository,
  so if you go straight to a PR, leave a short comment on the issue too.
- Contributors with the Triage role can assign an unassigned issue to themselves. A maintainer
  gives that role to regular contributors.
- Issues labeled **good first issue** are a good place to start.
- For a feature, design, or architecture change, agree on its shape first: comment on its issue, or
  start a discussion in [Ideas](https://github.com/Kangentic/kangentic/discussions/categories/ideas)
  if there is no issue yet (see [Propose before you build](#propose-before-you-build)).
- Put `Fixes #<n>` in your PR description, so merging the PR closes the issue.
- If an assigned issue goes quiet, a maintainer may reassign it.

## Code of Conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md). Report unacceptable behavior to
support@kangentic.com.

## Questions?

Ask in [Discussions > Q&A](https://github.com/Kangentic/kangentic/discussions/categories/q-a) or comment on the relevant issue.

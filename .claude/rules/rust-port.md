---
paths:
  - "crates/**"
  - "**/*.rs"
  - "Cargo.toml"
---
# Rule: Rust in this port

Many agents port at once, each in its own crate, and land on one `main` with no person reading every
diff. The rule keeps their crates from colliding, and keeps "the same as the original" something a
test proves. Porting one piece, step by step, is `.claude/skills/port-module/SKILL.md`.

## The rule

**A task stays inside its own crate.**

- One folder under `crates/`, where `src/` has the original: `crates/main/git/core` ports files of `src/main/git`. Its name says what the original's folder is called.
- **A new crate has one or two lines in the root `Cargo.toml`:** its path under `[workspace.dependencies]`, in the order of the
  alphabet, and one under `members` when no `*` there takes its folder in. But for them and a feature (below) never edit that file, another crate, or a
  shared list to add yours. A dependency your crate alone needs goes in its own `Cargo.toml` with a version. All that is listed
  in the root, crates too, is taken with `.workspace = true`.
- **A feature of a library in `[workspace.dependencies]` stands there too,** never in your crate. Else Cargo compiles that library,
  and all above it, once more for each choice of crates. When `port-check` names a library with more sets than one, run
  `node scripts/port-check-features.mjs --write`. Two kinds stay in your crate: one for Linux or macOS alone, and one that only
  tests need, such as `tokio/test-util`. That one is also in `tests` of `crates/port-tools/library-features`, so that all tests have it.
  A new crate outside of `crates/libraries/` that uses none of ours takes `kangentic-library-features.workspace = true`.
  `crates/port-tools/repo-tools` does not, so that `cargo tools` compiles in seconds in a new worktree.
- **What stands in for a JavaScript library lies in `crates/libraries/`** and needs nothing of the app: no store, no message to the
  core, no setting, no text for the user. Whoever uses it hands these in. It may use others in `libraries/` and plain helpers of
  `shared/`. Its `README.md` says what it stands in for. Look there before you write such a part.
- **The app's crate stays small:** `crates/app` starts the program and holds its window, `crates/main/core` connects the parts, and a subject's code lies in its own crate.
- Every crate has `[lints] workspace = true`, and names its originals under `[package.metadata.port]`, and nowhere else.
- **Use what has landed.** A crate already on `main` is taken with `.workspace = true`. `crates/shared/types` holds the
  app's shared types, defaults and message names. Never copy a type or a helper that is on `main`.
- **Take what has not landed.** For a function another unfinished task owns, take a trait or a closure and
  list it under `open` in your `Cargo.toml`: `open = [{ name = "removeWorktree", from =
  "src/main/git/worktree-manager.ts" }]`. Never wait for it and never port it yourself. A joining task
  connects it, and `node scripts/port-coverage.mjs --open` lists them all.
- Only a task whose card says so changes another crate or a shared file, the root `Cargo.toml` included,
  and only the ones it names. The lines of a new crate, a feature and what `--write` writes are the exceptions above.
- **No two crates use each other,** not through a dev-dependency either. Cargo allows that one, but then no logic edit of a crate below them
  reaches an open preview. A test or example that needs both lies in the crate that uses the other.
- A crate a screen uses compiles for `wasm32-unknown-unknown`: no threads, files, processes or C library
  in it.
- No JavaScript. A script that has to stay JavaScript, because another program loads it as JavaScript,
  is named in the commit body with that program.

**Where new code goes, and how it begins.**

- **A module lies in the folder of its subject,** and a subject has the same name in `main`, `renderer` and the app. It is `name.rs`, never
  `name/mod.rs`, and a line has 100 characters. A folder with more than 25 files gets folders by subject, unless it is one plain list, such as the types, the tables or the tabs.
- **A folder says what it holds:** the first line of its `name.rs`. A name that needs a second look to be understood is the wrong one.
  Never `helpers`, `utils`, `common` or `misc` for a new one.
- **A test lies with what it tests:** in `mod tests` at the end of the file, or in `name/tests.rs` once it is long. What needs the whole crate, or a
  recording, goes below `tests/` in the folder of its subject. A script, a style or a picture lies beside the module that uses it.
- **A helper lies where it is used.** Two modules share one in the nearest folder above both. Two crates share one in the lower of them, or in the crate of its
  subject in `shared/`. What a part needs of the app (its projects, databases, settings, sessions) is a trait of `crates/main/app-traits`.
- **An error is an enum of its subject,** such as `WorktreeError`, in `error.rs` or beside the one function that returns it. A variant says what
  failed, and holds the error below it as its source. Its text is what a user or an agent reads, so it keeps the words of 0.74.0. No
  `Result<_, String>` and no `Box<dyn Error>` in a new signature. Old ones stay until their crate is cleaned up.
- **The first lines say what the module is for,** in one or two sentences, to somebody who never saw the Electron app. They name no original, no card and no history.
  Then comes what a reader would get wrong without being told. A function that only reads has no `get_` in front.
- **A commit that moves code changes nothing else.** `node scripts/port-moved.mjs <commit>` shows what is more than a move, and its numbers go in the body.
  It does not see two pieces that changed places.

**Every library is one we can rely on.** Look it up on crates.io and its repository before you add it.

- At least 1,000,000 downloads in the last 90 days or 1,000 stars, a release or a merged change in the
  last 12 months, and not archived. For a binding, the library it wraps counts for the stars. Say so in your report when
  the last release is over 12 months old.
  Such a library stays when it is finished (a set of types, a binding), and else we write that part ourselves.
- A license `cargo tools licenses` clears. Take a package as published, never a fork or a patch.
  The one exception is `vendor/rustwright-core`, the engine of the screen tests: `vendor/README.md` says what we changed and how it
  gets back to its project. Only `crates/libraries/browser-page` calls it, and no program of the app has it.
- `[workspace.dependencies]` first, and one library per job. A new one goes in the commit body with its numbers.
- When nothing passes, write the small part you need. Never write a cipher, a hash or a key exchange:
  end on `Needs owner:`.

**The original decides behavior.**

- Port what 0.74.0 does, bugs and exact text included. Mark a kept bug with a comment that begins with
  "Kept from 0.74.0:" and says what happens, and name it in the commit body. Never fix one. One that
  somebody could misuse goes in no comment, test name or commit. Name it only in your report, where the card says. Without a card,
  report it as `SECURITY.md` says.
- Expected values come from the original, through a recording (`scripts/port-record.mjs`) or from the
  original's own test. Never work one out by reading your port, and never edit a recording by hand.
- A new behavior gets its row in `tests/app/tests-plan.json` with its test. `test-value.md` has the levels and the bar.
- Code without an original, such as a cache, a pool or a part that stands in for a library, has no recording to hold
  it. Each of its lines gets a test that fails when the line is wrong. For a library the library is the judge: record its answers.
- **A part in `crates/libraries/` has all its lines run by tests of its own.** A screen that uses it does not count. A decision goes
  into a plain function with a native test. What only calls the browser gets a test in `tests/page/*.spec.ts`, which plays with a real
  mouse on the library's page and on ours (`scripts/port-page/test.ts`). A line for another system stands in `tests/app/lines-not-run.json`
  with that system. A line no test can reach goes out.
- **No claim inside a component.** Dioxus catches a panic there, so an `assert!` in a component or a `use_hook` fails no test. Bring the value out and
  compare it there, or run the claim with `VirtualDom::in_scope`.
- JSON keeps its key order and its missing keys. Files, databases and messages the Electron app wrote
  have to load here, and the other way round.

**Anything that reaches outside the process goes behind a trait.** Disk, clock, environment, processes,
network, databases and windows. The logic takes the trait, the tests pass a fake, and the real one is a
thin type with no decisions in it. A test that needs the real one, and starts an agent or ends a
process, carries `#[ignore = "needs the VM"]`. The VM is the test container, `scripts/port-box.mjs`, and a Windows machine for
what only Windows shows. `cargo tools safety` finds a test without the mark, and then no
test runs. The same goes for a test that listens on every network address (`0.0.0.0`, `::`): Windows covers
your screen with a firewall prompt for each new program that does. Listen on `127.0.0.1`, or mark
it for the VM. A test that is harmless for another reason says so above it: `// runs-here: <why>`.

**Errors, panics and unsafe.**

- A crate returns its own `thiserror` enums. No `unwrap`, `expect` or `panic!` outside tests, which clippy
  denies. For a true invariant, override it on that one item with
  `#[expect(clippy::expect_used, reason = "...")]`. Use `expect`, not `allow`, so a stale override shows.
- **No failure is dropped without a reason.** `let _ =`, `.ok();`, `drop(it.send(..))` and an empty `Err` arm need a `//` comment right above or on the line that
  says why nobody has to hear of it, or what happens instead. One comment covers the drops that follow it without a gap. Where the original
  reports, report. A few kinds need no comment, such as a message to a receiver that has gone. `KINDS` in `scripts/port-dropped.mjs` has them, each with its
  reason. Never add a kind to get a place through.
- `unsafe` only to call the operating system or a C library. It sits in one small module behind a safe
  function, and each block has a `// SAFETY:` comment saying why it holds.
- Never hold a lock across an `.await`. Work that blocks goes to `spawn_blocking`.

**Write Rust, not TypeScript in Rust.** An enum for a union of string literals, a newtype for an id, a
struct and functions for a class with one instance, `Option` for a missing value. The shape is yours. The
answers are not.

**Fast where it runs often.**

- Measure with `node scripts/port-speed.mjs <part>`, before and after. The parts are the files of `scripts/port-speed/parts/`. A change that shows no gain goes out again.
- Never copy a list, a cache or a text to read one part of it. Take the ids once, ask for one entry, share by `Arc` or `Rc`.
- Read a large JSON through `json_view` of `shared-domain`, and copy only what you keep.
- On each chunk or line look for the byte first, and use a pattern only for the rare form. Prove it with a property test.
- Make a formatter, a statement's columns and a parsed file once, and keep them until their source changes.
- In a screen, an effect that measures and then sets a signal sets it inside `spawn`. Else each row lays the page out again.

The error, unsafe and trait rules follow Microsoft's
[Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/) (MIT).

## Enforcement (self-maintaining)

- **Script:** `node scripts/port-check.mjs` runs format, clippy, the tests of every crate the branch
  touches, the recordings and the coverage claims. With `--own` it takes the changed crates alone, for a large or risky change in Executing. With
  `--short` it compiles none of them, and Code Review plays that. No job of a pull request or of the night asks the Electron code whether a
  recording is still what it answers, so Code Review is the place that does. Only the recordings of `packages/protocol` are played for each pull request. After a pass it looks only at what changed since, a rebase
  included. Write reports and commit while it runs. A crate you edit meanwhile is looked at next time. Keep your turn open while it, or any long command, runs in the background: when
  memory is short, Claude Code stops the background commands of a session whose turn has ended. Wait with
  `node scripts/port-wait.mjs <output file> <pattern>`, again after ten minutes. The check goes on after an error and
  names it only at the end. So start this beside every check, in the background too, and mend a failure as soon as it
  names one, while the rest still runs: `node scripts/port-wait.mjs target/port-check.log '\.\.\. FAILED$|^error(\[|:)|^Rust checks:' 60 --new`. `cargo tools licenses` and `cargo tools safety` are two of its steps.
- **Script:** `cargo tools safety` also fails on an `assert!` or an `.assert_..()` that stands in a component, in a `use_..` function, in the
  start of a `use_hook` or in a closure given to `VirtualDom::new`. It reads text, so a claim in a helper that a component calls gets past it,
  and one in a handler that stands in a component is refused too.
- **Script:** `cargo tools circles`, a step of it too, fails on crates that use each other in a circle, and names each link of it. It also fails on a crate
  that uses what lies above it, such as one in `shared/` that takes one of `main/`, and on one that lies inside of another.
- **Script:** `node scripts/port-own-parts.mjs <part>` names each line of a part that none of its own tests runs, in a page too. It is a step
  of `port-check` without `--short` for a part the branch changed: all lines of the parts in its list `HELD`, and the changed lines of the others.
  Its list `ELSEWHERE` has the parts outside of `crates/libraries/`: git, the start of a terminal and the texts.
- **Gap:** GitHub plays the page tests of a part by night only (`Own Parts`), and `port-check` none of a part that only uses a changed crate. After a change of such a
  crate, such as `crates/libraries/page`, play its users with `node scripts/port-page-tests.mjs <part>...`.
- **Script:** `node scripts/port-coverage.mjs --check`, a step of it too, fails on a crate that covers an original from outside the
  folder its place stands for, and on one in `crates/libraries/` that asks for something of the app. The exceptions are two lists
  at its top, each row with its reason.
- **Script:** `node scripts/port-check-features.mjs`, a step of it when a `Cargo.toml`, `Cargo.lock` or that script changed, fails when a library comes to other
  features in one of our crates than in another, and when the lists of `library-features` are out of date. It works out what Cargo would do,
  for Windows, Linux and the page, and builds nothing. macOS is not looked at.
- **Script:** `node scripts/port-crate-size.mjs`, a step of it too, fails when one of those two crates has more lines than its limit there, or a test
  program beside its unit tests, which makes Cargo compile it twice at once.
- **Gap:** nothing checks where new code goes, how an error is named or what the first lines say. `/code-review` reads for these.
- **Script:** `node scripts/port-dropped.mjs`, a step of it too, fails on a failure that is dropped without a reason. It cannot tell whether
  the reason is true, so `/code-review` reads it. Clippy's own lints for this read no comment, so they are not used.
- **Lints:** `[workspace.lints]` in the root `Cargo.toml` denies `unwrap`, `expect`, `panic!`, `todo!`,
  `dbg!` and an unsafe block with no comment.
- **Review:** the correctness finder in `/code-review` reads the originals a crate names and compares.

## Scope

Rust in this repo. It does not govern the TypeScript under `src/`, which is a frozen reference.

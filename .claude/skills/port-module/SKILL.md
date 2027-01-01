---
name: port-module
description: Port one piece of the Electron app to a Rust crate with the same behavior, proven against recordings of the original. Use for any task that names TypeScript originals and a crate under crates/.
---

# Port a module

Turn the TypeScript originals that the card names into one Rust crate that gives the same answers. The card's text
is your brief. A large one goes in pieces: port a group of files, prove it, commit it, and go on. After a long
pause, `git log` and `sources` say where you were.

The card, this skill and `.claude/rules/rust-port.md`, which has the rules for the crate itself, are all you need to
start. Read that rule first. Leave the source of `port-record.mjs` and `port-check.mjs` until a question sends you there.

## 1. Read the original

- **Read one group at a time.** Pick the few files you port next, read them, port them, prove them, commit,
  and only then read more. At about 350,000 tokens the client shortens your conversation, and what you
  read and have not used yet is gone. Cards that read everything first paid for it two or three times.
- **Look things up first, open the originals last, then write at once.** Collect the names you need from other
  crates before you open the group. Do not open the next group while a check still runs on this one, unless
  you go on to write it. Cards that did had to read the same file up to ten times.
- **Read copies without comments.** They cost about half:
  `node scripts/port-read.mjs <your scratchpad>/read <file or folder>...`, then open the copies it lists
  with the Read tool. The code in them is the original's, token for token.
- Read part of a file with the Read tool and an offset. A `sed` or `grep` pattern with a `$` goes in single
  quotes: in double quotes the client asks the user for permission, and the card stands still.
- Open the original itself where the code does something you cannot explain, because its comment usually
  names the bug behind it, and for every **outside** function (below), because no recording proves those.
- The script also lists the rules in `.claude/rules/` that protect these files. A copy does not load them,
  so read the ones about behavior your crate has, up to `## Enforcement`.
- **Of the tests that import it, read the titles, not the files.** A card's tests are up to nine times as long as
  its originals. `grep -nE '^ *(it|test|describe)\b' <test files>` lists what they cover, and each title is
  an input for your recording. Open one case, with `grep -n -A 40 '<its title>' <file>`, only when the title does
  not tell you the input, or when nothing can be recorded. `git grep -l '/<file name without .ts>' -- tests/unit` lists the tests of a file.
- **Never read the source of a crate you only call.** `shared-types` alone is 160,000 tokens. Ask for its
  names, then for the few you use: `cargo tools api shared/types`, then
  `cargo tools api shared/types Task Swimlane`. Put `--from <branch>` in front of the crate when it
  has not landed. The first 40 lines of a crate's `lib.rs` say how it is meant to be used.
- Grep for its callers in `src/`. They show which inputs really arrive, and which quirks are relied on.
- Sort its functions: **compute** (answer comes from the arguments), **clock** (also reads time, random
  numbers or the environment), **outside** (disk, process, network, window). Port all of them. Only
  the proof differs.

## 2. Make the crate

```toml
# crates/<place>/Cargo.toml, where <place> is the folder of the originals below src/
[package]
name = "kangentic-<name>"
version.workspace = true
edition.workspace = true
publish.workspace = true
rust-version.workspace = true
description = "<what it does>"

[package.metadata.port]
sources = ["src/main/git/worktree-porcelain.ts"]

[lints]
workspace = true

[dependencies]
serde.workspace = true

[dev-dependencies]
kangentic-port-fixtures.workspace = true
```

It needs one line under `[workspace.dependencies]` of the root `Cargo.toml`, `kangentic-<name> = { path = "crates/<place>" }`, and
one under `members` when no `*` there takes its folder in. A part that stands in for a JavaScript library goes to
`crates/libraries/`. The rule for those is in `rust-port.md`: each of its lines is run by a test of its own, and
`node scripts/port-own-parts.mjs <part>` names the ones that are not.

Where a module, a test and a helper go in the crate, and what an error and the first lines look like, is in `rust-port.md` under "Where new code goes".

A function another unfinished task owns goes under
`open = [{ name = "...", from = "src/..." }]`, and your code takes it as a trait or a closure.

`sources` holds the files this crate covers completely. A file you cover in part goes under
`partial = [{ path = "...", left = "what is not ported" }]`. `node scripts/port-coverage.mjs --check` fails
on a wrong path, or a file two crates claim.

## 3. Record the original

Write `crates/<place>/fixtures/record.ts`. Its way to `src/` has one more step up for each folder the crate lies deeper:

```ts
import { parseWorktreePorcelain } from '../../../src/main/git/worktree-porcelain';

export default {
  'parse-worktree-porcelain': {
    call: parseWorktreePorcelain,
    inputs: [[''], ['worktree /r\r\nHEAD abc\r\n\r\nbare\r\n']],
  },
};
```

Run `node scripts/port-record.mjs crates/<place>/fixtures/record.ts`, and commit the `.json` files it
writes. Each entry of `inputs` is one call's argument list. `call` can be a wrapper: for a class or a
state machine, build it, feed it a list of events, and return its state as plain data. For a **clock**
function, set the time in the wrapper, or pass it in when the original takes it as an argument.

A name the original does not export can be imported all the same. A recording can also set:

| Field | What it does |
| --- | --- |
| `files` | The original reads and writes these files in memory. Each case holds them before and after: `case.files()` and `case.assert_files(&left)`. |
| `now` | Holds the clock, and makes random ids count up from `00000000-0000-4000-8000-000000000001`. |
| `platform` | `'win32'`, `'darwin'` or `'linux'`, for `process.platform` and the `path` module. |
| `timeZone` | UTC unless you set it. Record code that shows or reads local time in a second zone too. |

Database code runs for real: `new Database(':memory:')`, then `runProjectMigrations(db)`, gives the
0.74.0 tables. Return the rows the call left. For timers, use `mock.timers` from `node:test` in the
wrapper.

Take the inputs from the case titles of the original's tests, then add the empty value, the longest path through each
branch, text outside ASCII (an accent, an emoji), Windows and Unix line ends and paths, and malformed
input. When a function reads `process.platform`, write one recording for each platform.

The recorder cuts the original off from the real disk, processes and the network, and stops when it uses
one. Prove an **outside** function another way: copy the cases of its TypeScript test, and run them
against a fake.

A script that tries something out goes in your scratchpad, never under `node_modules`. That folder is a
link into the main checkout, so writing there asks the user for permission, and your card stands still.
To load a library from the scratchpad:
`createRequire('<your worktree>/package.json')('marked')`, with `createRequire` from `node:module`.

## 4. Port it and compare

```rust
for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "parse-worktree-porcelain") {
    case.assert_returns(&parse_worktree_porcelain(&case.argument::<String>(0)));
}
```

`assert_result` compares a `Result`, error text included. Add a `proptest` when the function has a
property that holds for every input, such as "parsing what was written gives it back".

Where JavaScript and Rust part ways:

| JavaScript | In Rust |
| --- | --- |
| `text.length`, `slice`, `charAt`, indexes | They count UTF-16 units. Rust counts bytes, and `chars()` counts something else again. Use `encode_utf16()` when the number shows or cuts the text. A cut can split an emoji. |
| `/\w/`, `/\d/`, `/\b/` | ASCII only in JavaScript, Unicode in `regex`. Write `[0-9A-Za-z_]`, or `(?-u:\w)`. |
| `/./` | Stops at `\n`, `\r`, U+2028 and U+2029. Rust's stops at `\n`. |
| Lookahead, lookbehind, backreferences | `regex` has none. Use `fancy-regex`. |
| `/\s/`, `trim()` | Includes U+FEFF and not U+0085. Rust's `trim()` is the other way round. |
| `array.sort()` | Compares UTF-16 text, numbers included: `[10, 9]` stays as it is. `localeCompare` follows the locale. |
| `JSON.stringify` | Insertion order, with keys that look like integers first. Drops `undefined`. Writes `1.0` as `1`, and `NaN` as `null`. |
| `undefined`, `null`, a missing key | Three cases. When the original tells them apart, use `Option<Option<T>>` with `skip_serializing_if`. |
| `value \|\| other` | Also replaces `''`, `0` and `NaN`. `??` does not. |
| Numbers | All `f64`. Past 2^53 they round, `\|` and `<<` wrap to 32 bits, and `parseInt('12px')` is 12. |
| `Math.round(-2.5)` | -2. Rust's `round()` gives -3. |
| `toFixed`, `toLocaleString`, `Intl` | Record many cases. Do not assume the `format!` output matches. |
| `new Date(text)` | Accepts more than ISO 8601, and reads a date and time with no zone as local time. |
| `toLowerCase()` | Usually equal to Rust's. Record a final sigma and a dotted capital I if names pass through. |
| `Buffer.toString('utf8')` | Bad bytes become U+FFFD, the same as `from_utf8_lossy`. |
| `Map`, `Object.keys` | Keep insertion order. Use `IndexMap` when the order can show. |
| `await` in a loop | Runs in order. Two async calls can interleave only at an `await`, and some originals rely on that. |
| SQLite turning a decimal into text | The recorder's SQLite writes 15 digits, the app's and Rust's 17. Record the number, not its text. |
| Half an emoji | JavaScript text can hold one, Rust text cannot. Use U+FFFD, except where the text goes back into a file: keep those bytes. |
| `JSON.parse('"\\ud83d"')` | Works. `serde_json` refuses the whole document, so read such files with a reader that replaces it. |
| `/^/m`, `/$/m` | Also match at `\r`, U+2028 and U+2029. Rust's match at `\n`. |

To see whether a test would notice a mistake, break the port in the few places that decide most, one at a time, and
put each back. **Never build several copies at once.** Five such runs took a computer to its last 2 GB
of memory. Where you compared the code with the original line by line, skip it.

Each behavior you ported has a row in `tests/app/tests-plan.json`: `node scripts/port-tests-plan.mjs find <word>` shows it. Write the
test that proves it into its `tests`. A behavior without a row gets one. A new file below `tests/` gets its `mod` line in
`tests/main.rs`, or it never runs.

A case that differs means the port is wrong. When you cannot match the original, keep the case, skip it
in the test with a comment on what differs, name it in the commit body, and carry on. An input no caller
can send may be left out. Say why in the commit body.

## 5. Check and commit

Run `node scripts/port-format.mjs`, and play the tests you wrote or changed: `cargo test -p <crate> <name>`. Run `cargo check --tests -p <crate>`
only for a changed crate that has no test to play. A test build takes nothing from a check, so Cargo would compile any other crate
twice. A new or changed recording needs `node scripts/port-record.mjs crates/<place>/fixtures/record.ts --check`.

In a new worktree run `cargo tools libraries take program` once before your first `cargo`. It brings the outside libraries that another worktree has
compiled. The scripts `port-check`, `port-spec` and `port-preview` do it themselves.

**How much more you compile is your judgment.** The pull request plays clippy, all tests, each new line and the crates that use yours,
on Linux and Windows. So a compile here only finds the same earlier. That is worth it when a failure is likely, or hard to mend for the agent
that meets it two columns later without what you know now. Weigh the size, the risk and how sure you are:

- One function in one crate, and its test passes: hand it over.
- A public type in `shared/` that forty crates use, or a change over many crates: `cargo check --tests --workspace` finds the ones that no longer fit, and
  `node scripts/port-check.mjs main --own` plays all tests and lints of the ones you changed.
- Code for Linux, or a new library that has some: this computer cannot show it, so `/run-on-github` with those crates.

A part that stands in for a library is played whole here when you changed it: `node scripts/port-own-parts.mjs <part>`. No pull request does.
That is each one in `crates/libraries/`, and `git-core`, `pty-host` (the start of a terminal) and `i18n`.

Commit with `/commit`, and name in the body any bug you kept and anything you left out of `sources`. A bug that
somebody could misuse stays out of it, as `rust-port.md` says. The body of the last commit also has one line, of 100 characters at most, for the
review: `Checked here: port-own-parts git-core. Left to the pull request: clippy, its users.` A report goes where the card says.

When a test fails, mend that and play it alone until you trust it, 20 times for one that fails only now and then.

One pass is enough. When `main` moves after it, do not rebase and do not check again: the Testing column
rebases, and GitHub checks everything, whatever landed. Rebase earlier only for something you need from `main`.

A `Cargo.lock` conflict in a rebase has one fix, and it needs no thought: take the version already on
`main`, let cargo add your crates, and go on.

```
git checkout --ours -- Cargo.lock
cargo metadata --format-version 1
git add Cargo.lock
git -c core.editor=true rebase --continue
```

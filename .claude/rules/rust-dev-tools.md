---
paths:
  - "crates/app/Cargo.toml"
  - "crates/app/build.rs"
  - "crates/shared/app-link/src/dev.rs"
  - "crates/app/src/tooling/live.rs"
  - "crates/main/core/src/developer.rs"
  - "crates/main/core/src/developer/**"
  - "crates/main/core/Cargo.toml"
  - "crates/app/src/tooling/preview.rs"
  - "crates/app/src/tooling/preview/**"
  - "crates/app/src/screen/developer.rs"
  - "crates/port-tools/preview/**"
  - "crates/devtools/main/**"
  - "crates/devtools/screens/**"
---
# Rule: tools for developers are never in a build for users

The inspection server clicks, types and reads in the running app for whoever asks it. 0.74.0 as it is shipped has none of
that, because `__KANGENTIC_DEV__` takes it out of the build (`dev-tooling-build-exclusion.md`). In the Rust app the
feature `devtools` does, and a preview is nothing without it.

## The rule

- **One switch.** The feature `devtools` of `crates/app`, read through `crate::dev::IS_DEV`. Never `debug_assertions`: a page
  is built in a profile of its own, and there it says something else than in the program. Never a setting that turns the tools on
  in a build that has none.
- **Another crate** with something of the kind takes `is_dev_build` as a parameter, and the app or the core hands its `IS_DEV` in. A
  feature makes Cargo compile that crate, and all above it, once for a preview and once for the tests. Only where code itself has to
  be missing does it get a feature `devtools` of its own, off by default, which `crates/app/Cargo.toml` turns on together with its own.
- **The code has its places:** `crates/devtools/main`, `crates/devtools/screens`, `crates/main/core/src/developer/` and `screen/developer.rs`.
  `Developer` has the same functions with and without the feature, so a shared file calls it and needs no condition. Add a
  function to both `here.rs` and `nothing.rs`.
- **Nothing exists twice for the tools.** They ask the artifacts, sessions, index and engine that the app has running.
- **A preview has them in every part:** the program that opens it, the page, and the program it builds again. All three take
  the words from `features(IS_DEV)` of `live.rs`, and the launcher refuses to start without them.
- **The tools find a preview by `.kangentic/preview.lock` in its worktree,** also after a change of the core. So the folder
  comes from `started_for()`. `facts().launch.folder` is empty in a core that carries on.
- **The server listens on `127.0.0.1` alone.** No seed reads the app that the user works in (`SeedParts::real_app` is `None`), and none
  writes the agents' settings in the home folder. The one exception is `--real-agents`: a preview then changes what `.claude.json` says of its
  own folders, and nothing else in it (`ClaudeTrust::change_only_below`).

## Enforcement (self-maintaining)

- **Test:** `crates/app/tests/rules.rs` fails on a file of the app that uses the tools' crates without the switch, on a new use
  of `debug_assertions`, on a crate that has `devtools` on by default, and on a new crate that is built on one of the five that are
  compiled twice.
- **Test:** `crates/main/core/src/tests/developer_asked.rs` asks a build with and one without the feature for the tools and for
  each `dev:*` message. A pull request plays both.
- **Build:** `crates/app/build.rs` stops a release program without the tools around a page that has them.
- **Script:** `node crates/app/drive/preview-check.mjs board` works in a minimized preview through the server, before and after a
  change of the core and after a restart. Windows only, and nobody runs it by itself.
- **Gap:** nothing sees a tool that another crate offers without a feature. `/code-review` reads for that.

## Scope

The two crates of the tools, what connects them in `crates/main/core` and `crates/app`, and the commands that build a page or a program.

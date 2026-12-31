# Code of others that we changed

A library that fits is taken as it was published. What lies here did not fit yet, so we keep a copy and change it, until its project has
what we need. The workspace leaves this folder out. Our format, our lints and our counts do not look at it.

## rustwright-core

The core of [Rustwright](https://github.com/Skyvern-AI/rustwright), a browser engine for tests in Rust. MIT, see its `LICENSE`.
`crates/libraries/browser-page` is the only crate that calls it.

- **Where it is from:** folder `src`, `README.md`, `LICENSE` and `Cargo.toml` of commit `ab065eca92660dd328564ed074b40d9540b5503d`,
  2026-12-22, version 0.3.3. That is the core alone, without the packages for Python and Node.
- **Why no release:** the last one, 0.3.2, passes an assertion that saw nothing, and finds some elements that Playwright does not.
  Both were mended after it.
- **What we changed** is the difference to the commit that brought it in, `build(vendor): take the core of Rustwright as it is`.
  Each new version comes in with a commit of that subject, and the newest of them counts:
  `git log --oneline -- vendor/rustwright-core` names it. In short:
  - `src/native_locators.rs` is ours. It opens to a Rust program what only the Python side could reach.
  - Names, descriptions, states and the place of a click are those of Playwright 1.66.1. Our code for them in `src/lib.rs` follows its source
    (Apache-2.0, Copyright (c) Microsoft Corporation). `THIRD_PARTY_NOTICES` names it and has the license.
  - An assertion always ends its first look.
  - The page looks once more at the moment the pointer comes. When something else is there by then, it hears nothing of the click, and the click
    is tried again.
  - A listener can be asked whether it has heard all, and hears of it when events were lost.
  - A listener can hear the frames of other sites too, as Playwright does with the console and with errors.
  - A page can be held weakly, so that a thread that answers its requests ends with it.
  - One command can go out many times in a row, and the answers are awaited after the last is sent.
  - A page that starts to listen to its console no longer stands still for five seconds when another page closes at that moment.
  - A command that waits for a page or a frame that goes away fails at once. The browser may never answer it, and it waited its full time.
  - Each step that opens a page has 30 seconds, not 5 or 10. On a computer at full load 5 were too few.
  - A page that starts to listen copies only what came and went out of the engine's log, not all of its 8,192 events. In a browser that has had
    many pages that made each new one slow.
  - A look into a frame of a busy page waits as long as it was told to, not 250 ms.
  - An element counts as still only after two frames that were drawn. No timer ends that wait, so a click in a window that draws none runs into
    its limit, as in Playwright. The way an element is scrolled into view changes only after a try that scrolled it.
    Playwright changes it with each try, also with one that found the element moving.
  - A program can take a browser that runs already without the disguise by which the engine makes a page look as if nobody drove it. Such a
    page still counts as focused, and a choice of files goes to the engine.
  - The report of its use to its makers is a feature, `telemetry`. We build without it.
  - So is `tls`, for a browser on another computer. With it, our programs would come to a second library for encryption.
- **What holds it:** the tests of `crates/libraries/browser-page` ask it 6,231 questions that Playwright has answered.

To take a new version, put its files over these in a commit of their own, then apply the difference again. Run
`cargo test -p kangentic-browser-page` and `node scripts/port-spec.mjs playwright_answers_rust_only browser_page_rust_only`. The first one
passes without a browser too, and the second one never does. A change of ours goes to the project too, one subject at a time, so that it can leave from here.

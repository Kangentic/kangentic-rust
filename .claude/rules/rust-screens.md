---
paths:
  - "crates/app/**"
  - "crates/libraries/**"
  - "crates/renderer/**"
---
# Rule: screens in the port

More than 20 tasks write screens at once, and `crates/app` puts them into one page. They fit together
when each is laid out, holds its state, talks to the core and is compared with the original the same way.
The library is `dioxus` 0.7.

## The rule

**Layout.** `crates/renderer/kit` has the look, `Icon` and the way to the core. `crates/libraries` has what stands in for a
JavaScript library, such as dragging, the charts and the lists that draw only what is in view. Those know nothing of the app.

- A screen crate takes `dioxus` and `kangentic-ui-kit` with `.workspace = true`, and compiles for
  `wasm32-unknown-unknown` and natively. The browser goes through `web-sys`, as in `ui-kit`.
- One component is one `#[component]` function with the original's name, in a module per original file. Past
  about 6,000 lines a crate is slow to change under live updates, so split it into two when you can.
- It has example pages in `examples/pages/main.rs`: `Pages` with one `Page` for each screen, made-up data and a
  `FakeCore`. Copy `ui-kit`'s, and its `dioxus` line under `[dev-dependencies]`.
- `cargo run -p kangentic-app -- live` shows the app, and `live --pages kangentic-<crate>` shows one crate's pages. Add
  `--unfocused`, so the window never takes the keyboard from whoever is typing. Stop it with the task that started
  it, before `port-check.mjs`: Windows cannot replace a program that runs. Start it again after a change of a
  `Cargo.toml`, and stop it whenever you do not use it. `dx serve` was seen at 9 GB of memory. Never
  type `dx` yourself: the one on the path can report its use to its makers, and the commands of `crates/app` use
  a copy that cannot. In the background, end the command with `# --kangentic-no-activity-hold`, as `AGENTS.md` asks. It never ends, so no
  notice says that it is ready. Start `node scripts/port-wait.mjs <its log> 'Build completed|(^|\s)error\b'` in the
  background after it, and wait for that one.

**Look.**

- Copy each class from the original, as a whole word. Tailwind reads the Rust source, so
  `format!("text-{tone}")` gives no style and no error. Write both names and pick one.
- Keep elements, their order and their attributes. Text that JSX writes as two parts (`#{number}`) stays two
  parts in `rsx!`: `"#"` and `"{number}"`.
- Two rows with one key panic in a debug build, and React only warns. Where the data can hold a name twice, such as a
  label, take the keys from `unique_keys` of `ui-common`.
- Never edit `styles/original.css`. An icon is a constant of `ui-kit::icon`, never an SVG of your own.
- Never write `transform` or `transition` on a sortable element. The drag does (`crates/libraries/drag`, reached as `ui-kit::drag`).
- `DragArea` takes the original's `press_distance` and, with no `KeyboardSensor` there, `by_keyboard: false`.
  `DragOverlay` takes the `style` of the original's.

**State.**

- A store of the original is a `GlobalSignal<Store>` with a plain struct in it. Its logic is methods of that
  struct, which take what they need and are tested with no browser.
- **Never a `thread_local!` or a `static` cell.** A logic edit resets them, and resets what a component holds in
  `use_signal` and the root's context too. Only a `GlobalSignal` stays.
- What only one component needs is `use_signal`. A component that reads one field of a store reads it through
  `use_memo`, so another field does not draw it again. In a list of many, tell only the rows that
  changed.
- Never hold a `read()` or `write()` across an `.await`.
- **A store whose actions also ask the core or another store** is a `Store` of `crates/renderer/stores/board`, with no
  `dioxus` in it. `show_store` puts its state in the `GlobalSignal`, and a component reads one part with `use_shown`.
  Those two and all that the next three name come from its `src/screen.rs`. Never write a second copy. The two effects lie in
  `crates/libraries/page`, and a part in `crates/libraries` takes them from there.
- A `useEffect` with dependencies is `use_effect_on`. `use_effect` runs again for each signal it reads. A parent's
  effects run before its children's, and in React after them: `use_effect_after_children` where that matters.
  One with no list is `use_effect_each_drawing`, never `queue_effect`: that one runs after every `use_effect_on`,
  also one named later.
- A key, a timer or a message from outside reads no signal and calls no `Callback` before it has entered
  `Screens::here()`, taken in the component. Without that it panics. `Screens::spawn` starts work from there.
- Never hand a property `if open { close } else { show }` with two callbacks that live as long as the component. It keeps
  the first one it got. Put the choice inside one new closure.
- `client_coordinates()` gives whole pixels, and the original has parts of one. Where a pixel decides, as on a timeline,
  read `clientX` from the browser's own event.
- Work that a gone component started asks its `Life` before it shows anything.
- A timer rings inside the component that set it. One that can ring after that component is gone, such as one set while
  it closes, panics when it writes a signal. Set it from the root:
  `Runtime::current().in_scope(ScopeId::ROOT, || timers.set_timeout(..))`. End a walk by closing the screen, which shows it.

**The core.**

- A screen asks with `use_core().request(&message)` and hears a state with `follow`, and does nothing outside
  the page itself. It never waits for an answer before it shows what 0.74.0 shows at once.
- A message is a struct with `kangentic_core_link::Request`. `NAME` is the channel's constant in
  `crates/shared/types/src/ipc.rs`. Its fields are the parameters of the method in `ElectronAPI`, by those names in
  camelCase, and the values are types of `shared-types`. The two ends are ported by different tasks and meet
  on that JSON.
- It stands in `messages.rs` of the first crate that sends it, a store crate where there is one. Never write a
  second copy.
- The answer can come before the change it made. Show what the followed state says, and never read it right
  after an answer. A removal is a change of its own.
- Keep the `Following` as long as it should hear. Dropping it stops it.

**Text.** Through `crates/shared/i18n`: `t!("Cancel")` where it is drawn, `msg!` in a list. Never keep a shown text in
a signal or a memo. After `set_language`, call `ui_kit::redraw_everything()`. A language change keeps all state.

**Compared with the original.** Both pages in the Kangentic browser, at the same size, in `night` and `light`:

1. The original: `npm run build:demo -- --original`, then
   `npm run demo:serve -- --dist=dist/demo-original # --kangentic-no-activity-hold` in the background, then its view
   from `demo/README.md`.
   The live command prints the address of the port's page.
2. Fill both with the same data. `scripts/port-trials/board-record.js` reads what the demo shows.
3. Run `scripts/port-trials/board-layout.js` in each page with `kangentic_browser_eval` and `saveToFile`, and take a
   screenshot of each. It also takes away the demo's own fonts. It reads the board, which it finds by
   `[data-board-lanes]`. For another screen set `window.layoutRoot` to that screen's selector first.
4. `cargo run -p kangentic-ui-kit --example look -- <original> <port>` compares two layouts, or two pictures.
   Every element, box, line of text and computed style has to be equal. Name in the commit body what is not.

Compare the look with `still=1` in the demo's address, and movement, scrolling and timing without it: it stops
`setInterval` and sets every transition time to zero, so a list there never scrolls at its edge.

**Clicks and keys, by walks.** `scripts/port-walk.ts` plays the same steps in the page of the original and in the
port's, and writes down the markup, boxes, styles, focus and questions to the core after each. Then
`node scripts/port-walk-compare.mjs <original.json> <port.json>` names each step that differs. Its head says which
three files a crate writes, and how to run it. `crates/renderer/components/dialogs/forms/examples` has them.

- Never write a recorder or a comparison of your own. A step it lacks goes in the shared one.
- Write the walks from the cases of the `tests/app/screens/` specs, and draw each component by itself. What a walk
  compares, look included, needs no second comparison by hand. The four steps above are for the whole screen, once.
- Play all of them once in `night` and once in `light`, then only the ones you changed (`start(walks, '<name>')`).
  A page is light when its `<html>` has the class `theme-light`. Let the example page read `?theme=light` for that.
- The original's styles have no class that only your example uses. Give its frame a `style` instead.
- Serve the original with `node scripts/port-walk-serve.mjs <port> # --kangentic-no-activity-hold`. In a worktree
  `npx vite` never sees an edit, and plays the walks from before it.
- Load a page again before each recording, and save no file of the crate until it is done. Both pages load again by
  themselves some seconds after a save, `examples/` and tests included, and the recording is lost.
- Two `kangentic_browser_wait` calls sent together wait side by side. Send the second when the first has ended.

A browser pane nobody looks at draws once a second, so never measure a time in it. `scripts/port-trials/drag-frames.rs`
measures in a real window.

**Tests.**

- Logic and stores: a recording or the cases of the original's test, as in the `port-module` skill.
- Markup: `dioxus_ssr::render_element` natively, against a recording. In `fixtures/record.ts`, `drawn(element)` of
  `scripts/port-record-page.ts` draws an original with its texts, what its stores hold and its portals. A part another
  crate has gets a stand-in, as the head of `scripts/port-record.mjs` says. Write no recorder of your own:
  `port-check.mjs` checks `record.ts` alone. See `crates/renderer/kit/tests/render.rs`.
- What it asks the core: give it a `FakeCore`, and look at `asked()`.
- What only a browser shows (focus, clipping, dragging) is compared by walks as above, or gets a case in
  `tests/app/screens/`. `docs/contributing/rust-app.md`, "Screen tests and end to end tests", says which and how.
  The page tests of a part in `crates/libraries` lie in that part, and `scripts/port-page-tests.mjs` plays them.

## Enforcement (self-maintaining)

- **Script:** `node scripts/port-check.mjs` runs clippy for `wasm32-unknown-unknown` on every crate the branch
  touches that uses `dioxus`, `ui-kit` or `wasm-bindgen`, its examples included.
- **Test:** `crates/renderer/kit/tests/styles.rs` fails when the styles are not the original's.
- **Review:** `/code-review` reads for state outside a `GlobalSignal`, a class put together from parts, and
  text that is not in `crates/shared/i18n`. Nothing checks those by itself.

## Scope

`crates/app` and the crates below `crates/renderer/` and `crates/libraries/`. A task that has to add to this rule says so
in the commit body.

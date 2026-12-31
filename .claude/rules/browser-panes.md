---
paths:
  - "crates/app/src/*.rs"
  - "crates/main/browser/**"
  - "crates/main/pop-out/**"
  - "crates/main/task-detail/**"
  - "crates/renderer/components/browser/**"
  - "crates/renderer/window-manager/**"
---
# Rule: Browser panes and windows

A Browser pane holds a page where the user is signed in, and an agent can drive it while the user works beside it. A window
can be over the board, in a window of its own, or out of sight with its page alive. Most of what can go wrong is a second way to do
something that has one place, and no test sees a second way.

## The rule

**Driving a page.**

- **Each `kangentic_browser_*` tool that touches a page goes through `with_guest`** (`crates/main/browser/sessions/src/pane_driver.rs`). It checks what the
  settings allow, that the pane belongs to the caller's project, and that one call runs at a time, and it shows the user that an agent is at work. A call past it
  has none of that.
- **Only `crates/main/browser/cdp` speaks the debugging protocol,** and a function there that acts on the page asks `assert_may_act_on_page` first. That is
  what keeps a call that only watches from clicking, typing or scrolling.
- **Work that a call starts on the side goes through `start` of that crate.** It keeps what the call may do. A plain `tokio::spawn` loses it.
- **No call takes the keyboard or raises a window.** `rust-agents.md` has the rule.

**Sign-ins.**

- **Cookies are copied by `jar_seeder.rs` and `cookies.rs` alone** (`crates/main/browser/sessions/src/`). Each task has a jar of its own, and a project's sign-ins are
  shared through one more. A cookie of this computer's own servers goes neither way, because two tasks run two dev servers on one name.

**A window keeps its page.**

- **A window with an open Browser pane is hidden with `opacity-0`** and stays in the page, on the Backlog, after a project switch and when it is closed.
  `display: none`, `visibility` or taking it out ends the page or its picture, and what the user had typed there.
- **Which task is open where is one complete list from each host,** compared with the last one (`use_detail_ownership_sync`). The board's is reported by
  `BoardBridges` (`crates/renderer/window-manager/src/components/window_layer.rs`), the others by the page's layout. Each stands once, and stays as long as its windows do. Two reporters, or one
  that goes first, leave a task that does not open, or opens twice.

**Windows of their own.**

- **Each one is made in `crates/app/src/pages.rs`** and is a kind of `crates/main/pop-out`. That gives it its saved place, the changes it follows and its end.
- What ends a task or a project closes its windows too, and the end of the app closes all.

**A click outside closes a task's window** (`crates/renderer/window-manager/src/bridge/use_click_outside_to_close.rs`).

- A button, a link, a field and whatever shows the hand as its pointer are left out. A handle to drag or resize shows another pointer, so it carries
  `data-no-dismiss`.
- What lies over the page (a dialog, a menu, a toast) is mounted outside of the element with `data-dismiss-layer`. Inside, a click on it closes the window behind.

## Enforcement (self-maintaining)

- **Test:** `crates/main/browser/sessions/tests/sessions/driving.rs` holds what `with_guest` refuses and that a watching call cannot press, and `cookies.rs` beside it which
  cookies are copied.
- **Test:** `browser_pane_park_on_close.rs`, `browser_pane_agent_input_focus.rs` and `agent_open_pane_focus.rs` of `crates/port-tools/screen-tests/` hold
  that a page stays, and that an agent takes no focus.
- **Gap:** nothing sees a tool that goes around `with_guest`, a second reader of a jar, a second reporter of open tasks, a window made elsewhere, or a new handle
  without `data-no-dismiss`. `/code-review` reads for these.

## Scope

The Browser pane, its driver and its cookies, the windows over the board, and windows of their own. The original's rules have the history: `browser-automation-driver.md`,
`cookie-jar-sharing.md`, `retained-pane-never-remounts.md`, `derived-detail-ownership.md`, `pop-out-surface-registry.md`, `light-dismiss-denylist.md` and
`agent-driven-focus.md`.

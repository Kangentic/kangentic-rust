---
paths:
  - "crates/app/src/window.rs"
  - "crates/app/src/window/**"
  - "crates/main/agent/mcp-http/src/tools/browser_tools*"
  - "crates/main/agent/mcp-http/src/tools/browser_tools/**"
  - "crates/main/browser/**"
  - "crates/main/core/src/browser*"
  - "crates/main/core/src/browser/**"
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

- **Each `kangentic_browser_*` tool that touches a page goes through `with_guest`** (`crates/main/browser/sessions/src/drive/pane_driver.rs`). It checks what the
  settings allow, that the pane belongs to the caller's project, and that one call runs at a time. For a call that does more than watch it also shows the user that an
  agent is at work. A call past it has none of that.
- **What an agent's call does on a page goes through a function of `crates/main/browser/cdp`,** and one that acts on the page asks `assert_may_act_on_page` first.
  That is what keeps a call that only watches from clicking, typing or scrolling. The app itself also sends messages of the debugging protocol elsewhere, for the user's
  clicks and for the pane.
- **Work that a call starts on the side goes through `start` of that crate.** It keeps what the call may do. A plain `tokio::spawn` loses it.
- **A page only its user has is driven by nobody** (decision 58 in `docs/architecture/embedded-browser/decision-log.md`). `passkeys.rs` knows who has a page, by project and owner
  and never by cookie jar. Five things hold it:
  - What a new command leaves on a page is switched off in `Session::switch_off` (`crates/main/browser/cdp/src/let_go.rs`), or the table of that decision says why it stays.
    Nothing is reset by itself, because the pane's own parts go on with the same connection.
  - A call connects and arms inside `with_guest`, in its own turn. Before that the call ahead may let go, or the user may press.
  - After each new wait in `with_guest` the page is asked again whether it is still there (`still_there`). A page that closed is `surface-gone`, and never a report.
  - Each way a page ends drops the mark, and so does an open that brought no page. Only a pane that takes a lane's place keeps it.
  - `Driven::note` reaches the agent from every caller of `with_guest`, beside an error too. It is told once, so who drops it leaves the agent untold.
- **No call takes the keyboard or raises a window.** `rust-agents.md` has the rule.

**Sign-ins.**

- **Cookies are copied by `jar_seeder.rs` and `cookies.rs` alone** (`crates/main/browser/sessions/src/`). Each task has a jar of its own, and a project's sign-ins are
  shared through one more. A cookie of this computer's own servers goes neither way, because two tasks run two dev servers on one name. The cookie tool for developers
  (`crates/devtools/main/src/cookie_jars.rs`) uses the same `copy_cookies`, and takes such cookies only when asked.

**A window keeps its page.**

- **A window with an open Browser pane is hidden with `opacity-0`** and stays in the page while the Backlog shows, after a project switch and after the window is closed.
  `display: none`, `visibility: hidden` or removing it ends the page or its picture, and loses what the user had typed there.
- **Which task is open where is one complete list from each host,** compared with the last one (`use_detail_ownership_sync`). The board's is reported by
  `BoardBridges` (`crates/renderer/window-manager/src/components/window_layer.rs`), the others by the page's layout. Each reporter is mounted once and stays
  mounted as long as its windows exist. Two reporters for one host, or one that is unmounted before its windows, leave a task that does not open or opens twice.

**Windows of their own.**

- **Each one is made in `crates/app/src/window/pages.rs`** and is a kind of `crates/main/pop-out`. That gives it its saved place, the changes it follows and its end.
- What ends a task or a project closes its windows too, and the end of the app closes all.

**A click outside closes a task's window** (`crates/renderer/window-manager/src/bridge/use_click_outside_to_close.rs`).

- A button, a link, a field and whatever shows the hand as its pointer are left out. A handle to drag or resize shows another pointer, so it carries
  `data-no-dismiss`.
- What lies over the page (a dialog, a menu) is mounted outside of the element with `data-dismiss-layer`. Inside of it, it needs `data-dismissable-layer` or
  `use_register_open_overlay`, or a click on it closes the window behind.
- A press on a toast is never a click outside. The board under it gets the press, so the place of the pointer decides (`is_press_on_toast`).

## Enforcement (self-maintaining)

- **Test:** `crates/main/browser/sessions/tests/sessions/driving.rs` holds what `with_guest` refuses and that a watching call cannot press, and `cookies.rs` beside it which
  cookies are copied.
- **Test:** `browser_pane_park_on_close.rs`, `browser_pane_agent_input_focus.rs` and `agent_open_pane_focus.rs` of `crates/port-tools/screen-tests/` hold
  that a page stays, and that an agent takes no focus.
- **Test:** `passkeys.rs` and `turns.rs` beside it hold when a page is let go, `crates/main/browser/cdp/tests/driver/letting_go.rs` what is switched off, and the example
  `chromium_session_check` both with a real page.
- **Gap:** nothing sees a command whose effect `switch_off` does not know, a tool that goes around `with_guest`, a second reader of a jar, a second reporter of open tasks, a window made elsewhere, or a new handle
  without `data-no-dismiss`. `/code-review` reads for these.

## Scope

The Browser pane, its driver and its cookies, the windows over the board, and windows of their own. The original's rules have the history: `browser-automation-driver.md`,
`cookie-jar-sharing.md`, `retained-pane-never-remounts.md`, `derived-detail-ownership.md`, `pop-out-surface-registry.md`, `light-dismiss-denylist.md` and
`agent-driven-focus.md`.

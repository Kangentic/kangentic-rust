---
type: Reference
title: Terminal ownership and clipboard
description: "How the bottom panel and task-detail windows share one terminal per session (dialog_session_ids, the focused set), the may_take_arrival_focus keyboard arbiter, and terminal I/O: bracketed paste, image paste and file drop, copy, OSC 52 clipboard writes, and terminal links (OSC 8, printed URLs and paths, a click for the chosen browser and Ctrl or Cmd click for the other)."
tags: [terminal, ownership, focus, paste, clipboard]
sources:
  - resource: crates/renderer/utils/board/src/terminal/terminal_arrival_focus.rs
  - resource: crates/renderer/window-manager/src/bridge/use_window_session_claims.rs
  - resource: crates/renderer/utils/text/src/terminal/panel_sessions.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_force_collapse.rs
  - resource: crates/renderer/utils/board/src/terminal/focused_sessions.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_clipboard.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/terminal_link_handler.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_links/buffer_line_text.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_links/link_gesture.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_links/link_path_cache.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_links/link_providers.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_links/link_tip.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_links/link_targets.rs
  - resource: crates/renderer/utils/text/src/links/link_open.rs
  - resource: crates/renderer/utils/text/src/links/pop_out_link_browser.rs
  - resource: crates/main/browser/sessions/src/pane/pop_out.rs
  - resource: crates/main/agent/common/src/terminal_links/resolve_link_path.rs
  - resource: crates/main/agent/common/src/terminal_links/link_path_service.rs
  - resource: crates/libraries/terminal-view/src/model/links.rs
  - resource: crates/shared/domain/src/terminal/ansi.rs
  - resource: crates/main/agent/adapters/claude/sessions/src/claude/command_builder.rs
    title: hyperlink_environment
  - resource: crates/renderer/app/src/hooks/use_terminal_file_drop.rs
  - resource: crates/shared/domain/src/terminal/paste.rs
  - resource: crates/main/pty/lifecycle/src/write_queue.rs
  - resource: src/shared/browser/external-url.ts
    title: TERMINAL_LINK_SCHEMES
  - resource: crates/shared/domain/src/browser.rs
    title: TERMINAL_LINK_SCHEMES
---
# Terminal ownership and clipboard

## Terminal Ownership Handoff

- Each session has one terminal in the terminal host, and one agent CLI runs in it.
- The bottom panel and the task-detail windows share that session. One of them draws it at a time.
- In a project with several boards the panel has the sessions of the board on the screen alone. A session
  of another board keeps running, and its tab comes back with its board.
- `dialog_session_ids` in the session store lists every session an open task-detail window owns, in any
  window layer (board, Command Terminal, Agent Monitor, Workflows page). A page has one such list, so
  `use_window_session_claims()` settles it across all layers at once.
- When a window claims a session, the panel removes that session's terminal and its tab, so a detached
  task leaves no tab that would select an empty pane. The panel keeps every other tab live.
- `resolve_terminal_force_collapse()` says which of three reasons holds the panel closed:
  - `every-session-detached` when no tab is left.
  - `no-sessions` while the board on the screen has no session.
  - `detail-windows-restoring` while a project switch brings its task windows back.

  The first two take the panel to zero height (`takes_no_height()`), since it has nothing to draw.
  Closing the window animates it back up, and the first session to start opens it at the saved height.
  The restoring one keeps the 36px strip and snaps. The panel also keeps its strip when the user closed
  it and a tab is left, because the strip has the tabs and the expand control.
- Until the page's first session list arrives (`sessions_hydrated`), every project reads as having no
  session. So the list's arrival counts as a switch, and the panel snaps to its height. The toggle
  shortcut is off while `no-sessions` holds, since a press would change the saved state out of sight.
- A task can sit in a system window of its own (**Open in new window** in the task's header, pop-out kind
  `task-detail`). That window has its own page and tells the core that it is host `task-pop-out`, so the
  board's copy closes and the main window's panel drops the tab. Asking for the task from a card, search
  or a notification brings that window forward. Closing it frees the session, and the panel draws it
  again.
- When the window releases the session, the tab returns, still selected, and the panel builds the
  terminal from the terminal host's snapshot.
- Two terminals of one session would send sizes against each other. One owner prevents that.
- The panel and a window can each show a live terminal, of different sessions. So
  `derive_focused_session_ids()` names the windows' sessions and the panel's own. A window takes output
  only for the sessions in that set.
- **Which of them gets the keyboard when it arrives is decided, not raced**
  (`crates/renderer/utils/board/src/terminal/terminal_arrival_focus.rs`). Opening a task claims its session, so the
  panel mounts a terminal for a different session at the moment the window mounts its own. Each waits
  150 to 400 ms for its snapshot. If each took the focus at its end, the last one would win, and a user
  who opened a task and typed could type into the panel's agent. `may_take_arrival_focus()` decides from
  what the user did:
  1. A terminal the user cannot see is refused (`hidden`). `is_arriving_terminal_visible()` tests five
     points of it against its pane (`data-terminal-host`), so a dialog over the panel keeps the panel's
     terminal from taking the keyboard.
  2. A claim decides next. A click on a panel tab or an expand of the panel names a terminal that does
     not exist yet, and the panel is no window, so nothing else would show that intent. A claim lasts
     30 s, or until the focus moves to another window. A grant does not use it up, because one arrival
     can ask more than once.
  3. Else the focused window decides, in all three layers (`resolve_focused_window_terminal()` in
     `dictation_target.rs`). A window with no session yet still refuses the others.
  4. Else a terminal may take the focus unless the user is typing somewhere. After one did, no other
     does for 500 ms (`ARRIVAL_BURST_MS`), because a restored workspace brings several at once.

  A mismatch at a claim or a window refuses and never falls through, so two terminals that arrive in one
  frame cannot both pass. Focus that the user asked for directly (a press in the frame, a dropped file, a
  maximized window) does not ask. See `.claude/rules/rust-agents.md`.
- **A replay owes its arrival an answer.** It takes the debt on at its start and settles it through
  `focus_on_arrival()`: at both normal ends, when the watchdog ends a stuck replay, and when the question
  to the terminal host fails. Without that, a replay cut short left a terminal that looked ready and never
  got the keyboard. A reload with `skip_focus` does not settle it, since coming back into view is no
  arrival.
- **The Artifacts view keeps the task's terminal mounted under it** (#1489), so the terminal is ready when
  the view slides away in 180 ms. A new terminal would wait 150 to 400 ms for its snapshot, longer than
  the slide. Under the view the body is `inert` and `aria-hidden`, the first check above refuses the
  covered terminal, and closing the view focuses it when the slide ends. When the view's agent bar can
  show the task's own session (`use_drawer_may_hold_task_session()`), the terminal under it goes, since
  one session has one terminal.
- A session with no terminal on the page has to be out of the set. A collapsed panel draws no terminal, so
  `derive_panel_session_id()` gives nothing for it. Otherwise the window would take output nobody draws,
  and the session would take the first WebGL slot ahead of the visible windows. The terminal host keeps
  what is printed meanwhile, and the panel reads it when it expands. A terminal that stays mounted and
  only leaves the set reads its snapshot again when it comes back
  ([Focus catch-up](output-streaming.md#focus-catch-up-and-mouse-reports)).

## Terminal Paste Strategy

A paste goes through the terminal's own `paste()`. It puts `ESC[200~ ... ESC[201~` around the text exactly
when the program has turned on mode 2004, and leaves it plain otherwise.

- **Ctrl+V or Cmd+V.** The key handler reads the clipboard and pastes.
- **Ctrl+V with an image on the clipboard.** The core saves the image as a temporary PNG
  (`clipboard:readImage`), and its quoted path is pasted. What is pasted, the bare path or the agent's
  fallback text, comes from the agent's `PastedImageCapability` (`resolve_image_paste_text()`).
- **A dropped file.** `use_terminal_file_drop()` pastes one path per file, so each is a packet of its own.
  Path form, quoting, image text and the split into packets are in
  `crates/shared/domain/src/terminal/paste.rs`. The core uses it for a phone's upload too, so a phone's
  file reaches the agent as a dropped one does.
  - While the agent is at a permission prompt a drop pastes nothing and shows a "File not sent" toast. The
    prompt would take the path as its answer, and Claude Code was seen keeping bracketed paste on there.
    The state is read again after the PNG copy below.
  - An image in a format the agent cannot attach from a path (`needs_image_normalization()`) is first made
    a PNG in the page (`encode_image_file_as_png()`) and saved through `clipboard:saveImage`.
- **A session on an SSH host.** The file or image is first copied to the host (`session:copyFileToHost`),
  and the host's path is pasted, quoted for the host's shell. A copy that fails shows a toast and pastes
  nothing.
- **The context menu.** It reads the clipboard and pastes in the same way.
- **A paste from the core.** The core has no terminal to ask, so it keeps the program's mode 2004 as the
  terminal host reports it (`bracketed_paste_mode()`). A phone's upload writes nothing while that is off,
  because a dialog may have the focus. It also writes nothing while the session is at a permission prompt
  (`permission_prompt_open()`).
- **The browser's own paste is stopped** at the terminal's text box. Otherwise one key would paste twice.

Images depend on the brackets. Claude Code looks in a pasted packet for words that end in
png, jpg, jpeg, gif or webp and attaches each file as an `[Image #N]` chip, so the image reaches the model
with no `Read` call. It never looks at typed text. The write queue
(`crates/main/pty/lifecycle/src/write_queue.rs`) keeps a packet whole, and a snapshot turns mode 2004 on
again, so a terminal that comes back brackets the next paste.

## Terminal Copy Strategy

A copy goes to the system's clipboard through the core (`clipboard:writeText`). The page's own clipboard
refuses while the page has no focus, and that is the case during a click in a native menu and when a
program copies.

- **Ctrl+C with a selection, or Ctrl+Shift+C.** The key handler reads the selection, joins lines the
  terminal had wrapped, and writes it.
- **Copy in the context menu.** The menu tells the page, and the terminal under the pointer writes its
  selection.
- **OSC 52.** A program such as Claude Code copies with `ESC]52;c;<base64>BEL`. The page decodes it and
  writes it. A request to read (`?`) is ignored, so no program reads the user's clipboard.
- **A replay.** What a terminal shows again may hold an OSC 52 of an earlier copy. The replay takes it out,
  so opening a session never replaces what is on the clipboard now.

### Terminal hyperlinks (OSC 8)

A program can print `ESC]8;;<url>ESC\` to make text a link. The bytes are the agent's, with no intent of
the user behind them, so opening one is guarded. `terminal_link_handler.rs` opens it only on a click the
link gesture accepts, checks the URL against `TERMINAL_LINK_SCHEMES` (`http:` and `https:` only, no
`mailto:`), and sends an allowed one to the browser that click names. Anything else is dropped with a
warning in the log.

### Terminal links

A terminal has three sources of links, and an earlier one wins where two overlap: OSC 8, printed URLs,
then printed paths. A path shows in its folder on Ctrl or Cmd click (Cmd alone on a Mac, because Ctrl+click
is a right click there).

**Which browser.** A click on a URL opens the browser that "Click opens links in" names (Settings >
Behavior > Links, `linkClickTarget`, the default browser unless changed). Ctrl click (Cmd on a Mac) opens
the other: the system's default browser through `shell:openExternal`, or the Kangentic browser beside that
terminal. The setting swaps the browsers and not the clicks, so there is no shortcut to rebind. A PR pill
and a task's artifacts follow the same rule, and a link on a board card always opens the default browser
(#1452) (`plan_link_actions()` in `link_open.rs`).

The host of the terminal says whether a Kangentic browser is beside it (`link_browser`). A task window
offers its pane while the pane can show, and a Command Terminal its slot's pane. Neither does with the
project's switch off, and the bottom panel and the Workflows pane offer none. With none, both clicks open
the default browser. Opening shows the pane as its Browser pill does and puts an entry in the session
store's `browser_navigate_requests`, which the pane loads. That is the user's navigation, so it does not go
through the agents' driver, which would mark the pane as driven by an agent.

A pane popped out into a Browser window is still the Kangentic browser. That window has its own page and
its own store, so the click goes to the core (`browser:popOutNavigate`). The core sends the URL to that
window (`browser:navigateRequest`, `crates/main/browser/sessions/src/pane/pop_out.rs`) and raises it, because a
link that loads behind the app looks as if nothing happened. While the window still loads its page, the
core holds the URL. If the window has closed, the core answers false and the default browser opens the
link.

**A plain click has three guards**, because a terminal is also where text is selected and where programs
read the mouse (`terminal_links/link_gesture.rs`):

- A press that moves more than 4 px (`LINK_CLICK_DRAG_THRESHOLD_PX`) is a selection and opens nothing. The
  program then gets the press report that was held back, so a drag that starts on a link still selects in
  an agent that reads the mouse.
- A press on a terminal without the keyboard only brings it forward.
- A click that opens a link drops its press and release reports, so the agent does not open the link too.

A Ctrl or Cmd click has none of the three. It opens from any terminal, and a small drift does not cancel
it. Shift and Alt clicks stay the terminal's (extend the selection, select over a program that reads the
mouse) and open nothing.

**The hover tip.** A path shows "Show in folder". A URL shows what each click does, "Open in default
browser" and "Open in Kangentic browser", the plain click first, each with its keys. With no Kangentic
browser beside the terminal it shows one row. An OSC 8 link whose text is not its URL adds the URL on a
muted line above. `Tooltip` wraps an element, and a link is painted cells, so `link_tip.rs` decides and
`crates/renderer/app/src/hooks/use_terminal/web_link_tip.rs` draws the same tip over the cells. A repaint
over the link's row leaves the link and enters it again at once, so a leave closes the tip only in the
next step. Without that a busy agent started the wait anew on every frame and the tip never showed. A
press, the wheel, Escape (which still reaches the agent) or the end of the terminal closes it at once.

**Why Claude sessions carry `FORCE_HYPERLINK=1`.** Claude Code prints OSC 8 only when it knows the
terminal. On Windows it looks for `WT_SESSION`, elsewhere for a known `TERM_PROGRAM`, and the app's
terminal has neither. Measured on 2.1.319: no OSC 8 without the variable, and the same OSC 8 with
`WT_SESSION` or `FORCE_HYPERLINK=1`. It is worth having for a markdown link whose label is not its URL,
and OSC 8 gives the whole target on both rows of a wrapped URL. Only Claude gets it
(`hyperlink_environment()`), because the adapters of other agents read those agents' output and only
Claude was measured.

**Claude would open the link too.** Its documentation says it leaves links to terminals it knows as
xterm.js, by `TERM_PROGRAM=vscode` or an answer to XTVERSION. The app gives neither, so on a click Claude's
own handler would open the link a second time. `link_gesture.rs` prevents it: it claims the press on a
hovered link before the terminal reports it, and the page drops that click's reports. It reads the page's
own event, because the mouse protocol has no Cmd key, and on a Mac a program would see a plain click. Text
with no link under it is not claimed, so Claude still handles what the app does not link.

**OSC 8 does not survive a replay.** A snapshot of the screen has no links, so a reopened window shows them
as plain text until the agent draws those cells again. An idle session draws nothing. The URL source then
links what is printed.

**Links work without the agent's help.** Every agent gets the plain URL and path sources. Most agents draw
their own screen and wrap a long link themselves, indenting the next row, so the terminal sees two lines.
`continues_on_next_row()` (`buffer_line_text.rs`) reads that shape: the row's text runs close to its edge,
its last word holds a path separator, and the next row opens at a small indent with a word too long for the
gap. A border is no text, so the gap is measured to it. Copilot wraps seven cells short of its panel's
border and Claude one cell short of the grid. The guess can be wrong. A URL near the edge above a long
unrelated word joins it, and that click opens a wrong address on the same site. A very short tail in a
narrow column can read as separate, and then the URL opens cut short. An agent's own OSC 8 link wins over
the guess.

**Printed paths are resolved in the core, by session id** (`crates/main/agent/common/src/terminal_links/`).
The page sends text and never a path to act on, and the core resolves it again at the click. A click shows
the file in the file manager and never opens it, because opening a printed `.exe` would run it. `:line` is
read so that the path resolves, and is not used otherwise.

- A hover asks `session:resolveLinkPaths` once per row at most, when the pointer enters the row. A cache
  per terminal answers repeats: 3 s for a missing path, so a file an agent just wrote links soon, and 60 s
  for one that exists.
- `link_place_of_session()` links nothing when in doubt. A session on an SSH host links no path, since that
  host's paths are not on this computer.
- **A UNC path is never looked up.** Reading `\\host\share\x` from an agent's text would send the user's
  Windows credentials to that host when the pointer passes over it. `\\?\` and `\\.\` are refused too. The
  one share allowed is that of the session's own WSL distro, and only while the distro runs, since a read
  would start it.
- A WSL session maps `/mnt/c/...` to the drive and other Linux paths through `\\wsl.localhost\<distro>`. A
  bare `wsl` shell asks `wsl.exe -l -v` for the default distro.

**What OSC 8 costs a reader of the output.** A link's URL is in the bytes, and every full repaint sends it
again, so whoever reads the bytes has to treat it as a sequence.

- The terminal host's screen drops OSC 8, since no snapshot has links.
- The page's terminal keeps a link once and each cell holds its number. Links that no cell uses any more
  are removed from time to time (`crates/libraries/terminal-view/src/model/links.rs`), so a long session
  does not grow with each repaint.
- A piece of the output can start inside a sequence. `find_safe_start()` and the replay skip the rest of a
  cut one with `skip_truncated_string_sequence()`, and the transcript holds a sequence that is cut at a
  chunk's end for the next chunk.
- A phone's live feed drops OSC 8 and keeps the labels (`HyperlinkStripper`), because a tap on such a link
  has no safe place to go there.
- `crates/main/pr/src/linking.rs` calls `expose_hyperlink_targets()` before it searches output for a pull
  request, since a stripper takes away the only copy of a URL behind a short label.

Two limits are accepted. `ssh` typed by hand in a local shell cannot be noticed, so a remote path that also
exists here links to the local file. The app does not follow the shell's folder (OSC 7), so a relative path
printed after a `cd` is resolved against the session's first folder and usually does not link.

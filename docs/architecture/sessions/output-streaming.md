---
type: Reference
title: Output streaming
description: "How a terminal's output reaches a window and a phone (a window joins the terminal at the terminal host and takes output at once, a phone's stream leaves on a 16 ms flush), what holds a program back when nobody draws, the 2 M ring and how a window gets its end first, why alt-screen sessions replay the parsed grid, the grid-width mechanisms (one fit, the frame hold, the manager-resize gate, resting grid, echo re-assert, repaint settle, held live output), what find can reach, and the terminal trace."
tags: [terminal, output, scrollback, replay, geometry]
sources:
  - resource: crates/main/pty/output/src/buffer/manager.rs
  - resource: crates/main/pty/output/src/buffer/manager/settle.rs
  - resource: crates/main/pty/output/src/buffer/spawn_handoff.rs
  - resource: crates/main/pty/output/src/buffer/backpressure.rs
  - resource: crates/main/pty/output/src/buffer/headless_frame.rs
  - resource: crates/main/pty/output/src/buffer/scrollback.rs
  - resource: crates/main/pty/output/src/buffer/transcript.rs
  - resource: crates/main/pty/output/src/buffer/output_peek.rs
  - resource: crates/main/pty/output/src/buffer/mode_reset.rs
  - resource: crates/main/pty/host/src/core/output.rs
  - resource: crates/main/pty/host/src/core/precise_sleep.rs
  - resource: crates/main/pty/host/src/core/input.rs
  - resource: crates/main/pty/host/src/core/windows.rs
  - resource: crates/main/pty/host/src/core/questions.rs
  - resource: crates/main/pty/host/src/core/history_view.rs
  - resource: crates/main/pty/host/src/spawn.rs
  - resource: crates/main/pty/host/src/transcripts/store.rs
  - resource: crates/main/pty/host/src/entry/remote_screens.rs
  - resource: crates/main/pty/sessions/src/manager/grids.rs
  - resource: crates/main/pty/sessions/src/manager/resizing.rs
  - resource: crates/main/pty/sessions/src/manager/spawning.rs
  - resource: crates/shared/core-link/src/output.rs
    title: TerminalOutput and OutputLimits
  - resource: crates/app/src/window/bridge.rs
  - resource: crates/app/src/window/pages.rs
  - resource: crates/renderer/app/src/session_line.rs
  - resource: crates/renderer/app/src/hooks/use_terminal.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/replay.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/held_grid.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/frame_hold.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/pty_echo.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/find.rs
  - resource: crates/renderer/app/src/hooks/use_terminal_refit.rs
  - resource: crates/renderer/utils/text/src/terminal/fit_addon.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_layout_transition.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/terminal_repaint_wait.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/incoming_write_queue.rs
  - resource: crates/renderer/utils/text/src/terminal/terminal_init_queue.rs
  - resource: crates/renderer/app/src/hooks/use_terminal/write_batcher.rs
  - resource: crates/renderer/utils/board/src/terminal/focused_terminals.rs
  - resource: crates/renderer/window-manager/src/terminal/manager_resize_gate.rs
  - resource: crates/renderer/components/common/src/failures/error_boundary.rs
  - resource: crates/main/ipc/task-handlers/src/sessions/session_grid_persistence.rs
  - resource: crates/shared/domain/src/terminal/width.rs
---
# Output streaming

## Transcript Capture

What a terminal prints is kept twice: in the ring that a terminal is drawn from again, and as text in the project's database.

The transcript writer (`crates/main/pty/output/src/buffer/transcript.rs`) runs in the terminal host. It takes the escape sequences out, leaves out what a full-screen program draws on the alternate screen, and hands the text on every 30 seconds, or earlier when a session has 64 K waiting. Each time is one INSERT into `session_transcript_chunks` in the database of the session's own project. The project's id comes with the start, and the writer keeps it for the last chunk after the session is removed. The text stays after the session's row is gone. Command Terminals and a workflow's agent have no such transcript.

The host's terminal thread only hands the chunk over. A thread of its own (`crates/main/pty/host/src/transcripts/`) opens the databases and writes. In an earlier Electron version one slow open held the terminal thread for at least 15 s, and every terminal froze.

- **The connection.** It opens after the core has brought the file up to date, and never checkpoints by itself, since the search worker does that. A database file that is gone (a deleted project) drops the chunk and is not made again.
- **A lock.** A statement waits 100 ms for another connection's lock. Then the chunk stays in the queue and is tried again a second later. Each project has its own queue, so a locked one holds no other's. A backlog is written 16 ms at a time. A queue past 8 million characters loses its oldest text.
- **The end.** The host exits when its terminals have ended and every chunk is written, inside one bound (`shutdown_wait.rs`). A chunk still locked out then is lost.
- **A project delete.** `close_project_in_host()` is answered once the connection is closed, and a later chunk for that project goes nowhere.
- **The fallback.** A worker that dies starts again at the next chunk, without what it had queued. After three deaths the terminal thread writes the chunks itself, and `transcript_worker_fallback` is reported.

Agents read it through the `raw` format of the MCP tool `kangentic_get_transcript`. A handoff to another agent does not use it: the next agent is pointed at the source agent's own session file ([Cross-agent handoff](../../integrations/agents/handoff.md)).

## Output pipeline

The first half of this section runs in the [terminal host](crash-recovery.md#pty-host). A window has a connection of its own to that program, beside the one to the core. The core relays a phone's stream and asks for the rest.

### Input and echo path

Neither a key nor its echo goes through the core. In an early version of the Electron app they did, and whatever held the main process held every terminal: with it held for about a second, a key's echo took 913 to 920 ms.

- **A window joins a terminal.** The page asks the host for a snapshot (`pty-host:snapshot`), which is the terminal's content and its place in the output, both taken in one moment. The window then joins the output at that place. So nothing is missing and nothing comes twice (`TerminalSnapshot` in `core/windows.rs`, `HostLine` in `session_line.rs`).
- **Output goes to a window at once.** The host reads a chunk into the session's screen, and in the same call adds it to what the windows read. There is no timer between them. The 16 ms flush below is for phones and for the program on an SSH host.
- **Only for what is shown.** The page takes output for the sessions in its focused set. A session that leaves the set leaves its line. When it comes back, it waits up to 500 ms for its terminal to load again, and else the line draws it anew.
- **A gap.** A window that fell too far behind is told so, clears its terminal and starts from a new snapshot. A terminal whose host was lost is asked for again after 50 ms, then in doubling steps up to 1 s.
- **Typed text goes first.** The window sends what is typed before it asks for more output (`crates/app/src/window/bridge.rs`). Text typed before the terminal is known waits in order.
- **One write queue, in the host.** A window's keys and the core's writes (an injected command, a paste, dictation) share the terminal's queue (`crates/main/pty/lifecycle/src/write_queue.rs`), so a key never lands inside a large paste.
- **The draft.** The host records each write in the order of the queue and tells the core of changes, which `pending_draft()` answers from. When the prompt empties, the report says whether Enter did it, and that starts the clock of a Design agent's turn. Whoever types into an agent asks the host itself, so a key that arrived just before counts.
- **The user was here.** The host reports a write that has a person's key in it, the first one at once and then at most every 10 s. `last_user_input_at()` can therefore trail the last key by 10 s. Writes of the app never move it. Workflow recovery takes input in the last 5 minutes as the user being there.
- **An agent that ends.** Before the core lets go of a terminal it calls `seal_user_input()`. The host then writes no more keys into an agent that is exiting, while the core's own exit sequence still goes through.
- **The replay stays ordered.** The snapshot is asked for only after the core has answered the new size, so it has the size it was asked for. The page hands both questions to its window in one call (`pty-host:snapshotAfter`), and the window sends the second one by itself. When the host has no snapshot, the page still hears what the core said to the size. A page that is drawing a task's window hears no answer until that is done, and so lost 15 to 20 ms between the two.
- **No other program starts on the terminal thread.** Short programs, CLI runs and process lists start on a thread of their own (`crates/main/pty/host/src/spawn.rs`). An earlier Electron version started them on the terminal thread. Single git starts of up to 6.9 s were recorded there, and each held every terminal.
- **Questions of a program.** Windows' newer console hands a program's questions about the terminal on. The host cuts them out and answers from its own screen (`core/questions.rs`), so an answer needs no window. Questions about colors get no answer. The question for the terminal's name (XTVERSION) stays in the output, and no window answers it.
- **A terminal on an SSH host.** It runs in the app's program on that host. Its output gets a place in the terminal host here too, and a window joins it in the same way (`entry/remote_screens.rs`).

There is no terminal without this program. 0.74.0 ran the terminals inside its main process when the host could not run. The app does not, because a crash of theirs would then reach the databases. After the fifth crash in a row the terminals are unavailable until the app starts again.

**The page's own work between keys.** A key and the drawing of its echo wait for the page's one thread, so a redraw or a new terminal between two keys holds the second. Two things keep that short:

- A board that loads again keeps the lists that did not change (`keep_if_unchanged()` in `crates/renderer/stores/board/src/board/structural_sharing.rs`), so an agent's update draws its card and lane and not the whole app.
- A new terminal is built between keys: one per frame, none during a card drag, 40 ms after the last key and at most 500 ms late (`terminal_init_queue.rs`). 0.74.0 waited for a pause of 500 ms, up to 3 s, because its terminal took 21 to 130 ms to build. The app's takes about 10 ms. When a window takes the terminal that the bottom panel showed, the panel falls back to another one. That one steps back: it is built when the opened one shows, or after 250 ms.

Measured on one computer, a key while three other terminals print is on the screen after 9.75 ms, against 25.8 ms in 0.74.0. Four terminals that print without a break are drawn at 104.8 frames a second, against 27.0.

### Buffering and the scrollback ring

- **What a window holds back.** The host keeps up to 2 MiB of a terminal's output for windows that are behind (`OutputLimits` in `crates/shared/core-link/src/output.rs`). It stops reading the program when a window is 1 MiB behind, and goes on at 256 KiB. The page on its side takes no more while a million characters wait to be drawn, and goes on at 256 K. So a program that floods is slowed to what the page can draw, and typing still reaches it.
- **A window that stopped drawing.** A window that takes nothing for 10 s no longer holds the program back. It does again only when it is 8 MiB behind, until it takes something. Without this limit a page that hung once left an agent and a phone's mirror paused for 10 minutes. The 10 s are longer than anything a working page waits for.
- **The root error boundary lets go of its window's terminals.** It publishes an empty focused set, since the page's terminals are gone. Try again draws the page anew, and the set comes back. The boundary of one panel releases nothing.
- **The flush for phones and SSH hosts.** Output collects per session and leaves every 16 ms, at most 256 K at a time (`MAX_UNITS_PER_FLUSH`). In the alt screen, output that comes within 250 ms after input leaves on the next turn of the loop, so a key's echo does not wait for the timer. A normal-buffer agent keeps the timer: it answers a key by clearing and printing itself again in about 6 chunks, and the timer keeps those in one picture. A session with no one listening drains whole, since the cut protects a receiver.
- **Backpressure for them.** The program is paused at 1 million characters that were sent and not acknowledged, or at 4 million that still wait, and goes on below 256 K. A pause that nobody answers for 10 s is released, and the next one then comes at 8 million, until an acknowledgement shows a receiver again. Each release writes a warning to the log. A pause for what still waits stays, because it protects the host. Before the Electron app had these limits, waiting output once grew until the host died, and every session had to resume.
- **The ring.** Each session keeps its last 2 M characters (`MAX_SCROLLBACK`, 512 K in 0.74.0). Lines drawn for an old size leave it as soon as 512 K follow them.
- **A window gets the end first.** At an opening the host answers with the last 512 K (`SCROLLBACK_AT_OPENING`) and says whether that is cut (`is_cut`). All of it takes the page about 35 ms more to read, so the page asks for it (`whole`) only when somebody looks for it: when the view comes within 200 lines of the oldest one, when the find bar searches, or when a terminal returns to a place further up.
  - The old picture stays until all of it is written, and the view keeps its distance from the end.
  - While something is selected, and on the alt screen, scrolling loads nothing. After a change of size it does not either, because the answer is then the parsed screen with fewer lines than the terminal shows.

**Alt-screen sessions replay the parsed grid and not the bytes.** So do other sessions whose ring has output of two sizes. A tail of bytes is no picture. A full-screen program draws its fixed cells once (box lines, labels), and when those bytes have left the ring, a replay has holes that nothing repaints. A ring with two sizes is the same problem in the normal buffer: Claude Code's default view addresses rows for one size, and Windows' console repeats even plain output that way, so bytes of one grid in another mix two pictures.

- `replay_snapshot()` answers with the parsed grid when the session is in the alt screen or its ring has two sizes, and with the bytes otherwise. A plain shell's history is its bytes.
- `geometry_changed_at` marks the place in the ring where the size changed. It moves along when the ring is cut. Once 512 K follow it, the part before it is cut away, so a session returns to its full history by itself. A respawn takes the mark with it.
- The grid comes from `HeadlessFrame`, the host's own screen of each session. It holds 500 lines of history in a snapshot.

**The shell's start is kept out of a replay**, in two ways that do not depend on each other:

1. The command that starts an agent begins with the shell's own clear (`build_spawn_clear_prelude()`: `Clear-Host; `, `cls & ` or `clear; `). The shell then erases its greeting and the typed command itself, in the output that everyone reads.
2. The host watches for the clear with which the program takes over: the first `\x1b[2J`, `\x1b[3J` or blank repaint after printable output. It then adds one `\x1b[3J` for its own screen, the windows and the phone, never for the ring, and marks the place as `tui_start`.

   The three forms are needed. `Clear-Host` and `cls` arrive as erased rows and `\x1b[3J`, a POSIX `clear` sends both escapes, and Windows 10's own console sends neither but repaints every row blank ([Windows](../../platforms/windows.md)). The launch overlay finds the handoff by the same definition.

The second way works once per start and only in the first 15 s (`PRE_TUI_TAKEOVER_WINDOW_MS`), so a later clear never erases real history. Command Terminals and a workflow's agent do not use it, since the first way is enough and a late clear would cost the user's history. Neither does an alt-screen session or a ring that a respawn carried over.

**Do not cut the bytes at the last full clear.** It was tried and taken back. It made a replay of 1.5 KB from a full ring and left a terminal black after a quick close and open, because a clear may have nothing after it yet.

**One table of character widths.** The host's screen and the page's terminal are the same code (`crates/libraries/terminal-view`), and both measure by Unicode 11 (`wcwidth_v11()`), as agents do. A table that counts an emoji as one cell moves every wrapped row by one column per emoji.

**A huge repeat count is cut short.** A program can ask for one letter up to 2,147,483,647 times, and xterm.js prints them all. This
terminal prints as many as still change the screen and the history (`repeats_that_show` in `crates/libraries/terminal-view/src/model/terminal.rs`).
Cells can differ from 0.74.0's only for a repeated letter that carries marks.

### Grid width and fit

- **One width per mount.** `describe_proposed_dimensions()` (`crates/renderer/utils/text/src/terminal/fit_addon.rs`) reads two things: the box of the container and the cell of the renderer in use. It must read nothing else that can change while a terminal mounts, because every other column count costs a resize and a full repaint that the user watches. A fit that took the scrollbar's space back in the alt screen once made each open refit by two columns. The space is measured and the same in both buffers. The terminal's own padding is 8px at the left, top and bottom.
- **A user's layout change shows at once, and each terminal holds its frame until the agent's is in (the frame hold).** Without the hold a new grid shows the old frame reflowed, then the console's repaint of the old screen, then the agent's frame. Measured with Claude Code on Windows, the console repaints within 65 ms and the agent's frame lands 98 to 181 ms after the resize.
  - A gesture that resizes terminals goes through `run_layout_change()` (`terminal_layout_transition.rs`): maximize and restore, a snap, a drop that docks, a released edge or seam, closing a tiled window, a task window's panel toggles, the changes of the Command Terminal panel, and the bottom panel's height.
  - The change runs at once and opens a landing on the nearest `data-terminal-layout-scope`. Once a terminal in it has fitted (`note_terminal_fit()`), the landing lasts at least 150 ms and until two frames pass with nothing moving. Until one has, it waits up to 500 ms. All of it ends by 700 ms, or by 5 s on a page that has not drawn 8 frames yet.
  - During a landing every terminal refits at once, and one whose grid would change holds its frame: it keeps its grid, its drawn screen and the agent's output, and marks its host `data-terminal-frame-hold`. Where the old frame still fills the smaller box, it stays, pinned to the bottom, where the agent has its input. Where the box grew, it is not drawn.
  - After one still frame the terminal sends its new grid once and waits for the repaint (`terminal_repaint_wait.rs`). The wait ends 20 ms after the first synchronized update (mode 2026) that comes at least 90 ms after the send. With none it ends after 190 ms and 40 ms of quiet, and in every case by 500 ms.
  - Then the terminal takes the new grid, reads the held output and is shown, so the next frame is the agent's. In a box that grew it fades in over 80 ms, or at once with Animations off.
  - A hold ends early for a replay, a grid the core holds, a terminal that leaves view and another session, and by itself after 2 s. There is none while the window is hidden, or for a change that an agent or the core makes.
- **A new size reaches the program after 200 ms.** Outside a landing the page waits until the box has been still for 200 ms, then fits and sends at once (`use_terminal_refit.rs`). 0.74.0 waited 200 ms twice, so its programs heard after 400 ms.
- **A window drag holds every refit, and closes itself (the manager-resize gate).** The window manager moves frames with every pointer move, so each drag of an edge or seam opens a gesture in `manager_resize_gate.rs`. While one is open no terminal refits, and the last one to close asks for one refit, so a drag ends in one resize.
  - A gesture left open would freeze every grid. So while one is open the gate listens on the window, and the first pointer event with the button up, or the window losing the focus, ends it. There is no timer, since holding still in a drag is a drag.
  - The page sees no pointer while the user drags the edge of the app's own window, only resizes. A second resize within 150 ms (`WINDOW_RESIZE_SETTLE_MS`) opens a gesture, which closes when the size has held that long. A single resize refits at once. Someone who pauses in such a drag can send a size in between.
  - A refit that was asked for before the gate opened asks the gate again when its time comes (`resolve_refit_timer_action()`).
- **Fit only on the renderer the terminal keeps.** A terminal draws through WebGL, and at most 8 do at a time (`WEBGL_ATTACH_BUDGET`). The others draw on a plain canvas, and a lost graphics card also moves one there. In the app both use the same cell size (`crates/libraries/terminal-view/src/draw/size.rs`). In 0.74.0 the fallback's cell was wider, and the same box gave about 10% fewer columns. The order and the checks from that time are kept.
  - The page therefore hands out WebGL before it says which terminals are back in view, and a mounting terminal gets it before its first fit.
  - The normal buffer reflows on a resize and the alt screen never does, so a frame written at the wrong width stays wrong until the agent repaints. A reload compares the width at the write with the width after it and replays once more when they differ (`resolve_replay_width_action()`). The first replay of a mount has no such check, as in 0.74.0.
  - A terminal at a held grid (below) runs at another font size, so it cannot measure its own cell. When the renderer changes, `renderer_changed()` scales the cell it remembers and fits the held grid again.

### The resting grid and phone-streamed sessions

- **A session nobody shows goes to the resting grid.** A terminal has one grid, and every place that shows it fits it to its own box. A session last shown in the bottom panel was left 14 rows high. Its agent went on working in that strip, and a paired phone, which mirrors the grid and cannot change it, had 14 rows to show. The `SessionManager` moves such a session to 210x48 (`RESTING_COLS`, `RESTING_ROWS`) after 1 s. It is wide on purpose: a grid as narrow as a phone was built, tried and found harder to read.
  - It happens only for a session that a phone streams (`has_stream_subscriber()`). Without a paired phone it never happens.
  - It happens only when nothing holds the session: it is in no focused set and no page has a terminal mounted for it (`session:setMounted`). A mounted terminal out of view counts, because it sends its size only when its own size changes, and would disagree with the program for good.
  - It never touches a grid that a phone holds (`is_size_held()`).
  - The resize has the origin `park` and does not become the size that a phone's `release-size` returns to. After a release the decision is made again (`reconsider_grid_after_phone()`).
  - A phone that subscribes gets it at once (`park_resting_grid_for_phone()`), before its first picture is taken. That also passes over a focused set with no terminal behind it, and a grid below 20 rows.
- **A session that nobody has laid out yet** starts at 120x30 (`DEFAULT_PTY_GRID`) when it has no grid to inherit. The decision is made again when a program starts (`reconsider_resting_grid()`). For a queued session the resting grid is kept until its start, so nothing reshapes it while it boots. A resize that arrives during that start is dropped once the new row is there (`discard_pending_resize()`), and a resume, which has a new id, drops the grids kept for the row it replaces (`forget_session_grid()`).
- **A phone-streamed session is not in the bottom panel, and never has fewer than 20 rows.** The phone mirrors the grid, so the panel's strip would become the phone's. Three things hold that:
  1. Only a phone that shows the terminal counts. A connected phone has a list subscription for every session, and counting those would move the whole board to the resting grid.
  2. The panel drops the tab. The core tells the page which sessions a phone streams (`mobile:terminalStreamsChanged`), and `derive_panel_sessions()` leaves them out as it does a session a task window owns. The tab returns when the phone lets go. A task window still shows the terminal, and its grid wins while it is open.
  3. `resize()` refuses a desktop's size below 20 rows (`MOBILE_USABLE_MIN_ROWS`) while a phone streams. It remembers that size for when the phone lets go.

### Width self-heal and geometry re-assert

- **The page notices when the program has another size.** A terminal sends its size only when that changes. When something else reshapes the program, every frame is drawn for the wrong width, and the rows run into a staircase. So the core sends `session:ptyResized` to every window whenever the grid really changed, with its origin (`desktop`, `mobile`, `park` or `spawn`).
  - The terminal compares it with its own grid. When they differ it waits 150 ms, sends its own size again and replays.
  - `resolve_pty_echo_reassert()` decides, in this order: the sizes agree, a phone or the park holds the grid, the core refused, the terminal is out of view, a replay runs, a resize of its own is on its way, the budget is used up.
  - While a replay runs or the terminal is out of view, the decision waits for the end of the next replay (`settle_replay()`) and is not lost.
  - The budget is 2 for the same difference in 10 s. A success does not reset it, because in a fight of two places each success is the other's difference.
- **A refused size.** `resize()` answers `refused` with the grid it keeps (`SessionResizeResult.held`). The page then asks nothing more for 10 s, and the terminal takes the held grid (`conform_to_held_grid()`): it scales its font down until the grid fits and never above the configured size, so the user sees the whole frame.
  - It starts from an estimate and steps by a quarter of a pixel, up to 12 steps down or 16 up, since a cell does not grow evenly with the font.
  - Each fit of the container asks the core again with the size the pane would have. The first accepted one ends the hold and brings the configured font back.
  - When the pane cannot show the grid at 4px or more, the terminal keeps its own fit.
- **What the trace says of a resize.** The page writes `resize-request` with its origin (`mount`, `flush`, `reload`, `echo-reassert`, `debounced-onResize`, `frame-hold`). The core writes the outcome: `resize-applied`, `resize-noop`, `resize-refused`, `resize-stash`, `resize-ignored`, `resize-invalid` or `resize-failed`. A resize for a queued or suspended session is kept for its start, never one of a phone. One for a session that ended is ignored.
- **The size is sent again after the boot.** A resize while the agent still starts can be lost in Windows' console, and the agent then draws for the size it started at while everything reads as healthy. `resize()` marks a resize that came before the program was in the alt screen (`resize_applied_before_tui_ready`). At the first output, and at the first entry into the alt screen, `reassert_grid_of_booting_program()` sends the width less one column and then the width. That goes to the terminal directly and not through `resize()`, which would see no change and skip it. A program that leaves the alt screen and comes back can get it once more than needed, which does no harm.

### Scrollback replay

- **The snapshot waits for the repaint.** A full-screen program repaints some time after a resize, so a snapshot right after one would show the old size (`settle.rs`).
  - It waits for `\x1b[2J` in the output after the resize, outside an open synchronized update. A bare cursor home does not count, since programs send it for small updates.
  - A repaint without that clear counts after 150 ms, once the output has been quiet for 50 ms. Claude Code repaints that way while it is idle.
  - Nothing waits longer than 400 ms. A session with no live program does not wait at all.
  - A ring with no clear in it waits 50 ms for a shell that stays silent, and 150 ms at most. That covers a full-screen program that has not drawn yet and keeps a Command Terminal quick to open.
  - A wait below 100 ms ends on time on Windows too. Its clock ticks every 15.6 ms, and a wait ends at a tick, so the host asks for the 1 ms clock while such a wait is under way (`core/precise_sleep.rs`). For a longer one, and at rest, it does not.
  - A second resize while the first repaint is still due needs both the clear and quiet, because the first clear may belong to the earlier size.
  - Two that ask after the same resize share one wait.
- **Where a start gets its grid.** The order is: the size its caller names, a size kept for the same id, the grid of the row it replaces (`successor_grid_of()`), the grid recorded on the replaced session record (`restored_grid()`), and then 120x30.
  - The row it replaces must be running or suspended. A resize kept while it was suspended comes first, else the last grid applied to it that was not a phone's.
  - A grid below 20 rows carries over only while something still shows the old session.
  - The record's grid serves a start after the app was gone, or after the terminal host crashed ([Crash recovery](crash-recovery.md#crash-recovery-session-recovery)). `session_grid_persistence.rs` writes it at every change.
  - Without this an agent started at 120x30 and was reshaped while it booted.
- **The Agent Monitor's peek does not wait.** `output_peek()` reads a few lines twice a second from the parsed grid, and a sample in the middle of a repaint is right again at the next one.
- **Reset terminal** (`terminal.reset`, a shortcut with no key by default) clears stuck modes without a restart.
  - The host treats the clearing bytes (`mode_reset.rs`) as if the program had printed them, so its screen, the ring, the windows and a phone all get them. The activity engine and the transcript do not. The page then loads the terminal again.
  - A session with a live agent keeps its alt screen and input modes, because an agent does not set them again by itself. A bare shell or a session that ended clears everything.
  - Only a session on the alt screen is asked to paint again. The replay of a normal screen is already whole, and on a full PowerShell screen the shorter grid of a repaint made the Windows console scroll the top row out for good.
  - The repaint is two resizes of the rows, 60 ms apart (`TERMINAL_REPAINT_LEG_GAP`), and never a key, so nothing is typed into the agent. Only a running session in the alt screen gets it.
  - On Windows the console never saw the reset, so text that a stuck alt screen held can come back. Modes do not.
- **Modes come back with a replay.** A reload clears every mode of the page's terminal, and the bytes that set them have often left the ring. The host follows them (mouse reports, bracketed paste, cursor keys) and puts them in front of the replay. It also closes a synchronized update that a sample cut open.
  - A session in the alt screen gets a frame that switches to it, after the normal buffer's content.
  - Mouse encodings are added to every frame. Without them the wheel was dead in a reopened terminal until the program set its modes again.
  - `HeadlessFrame`'s `serialize()` ends with the scroll region and then the cursor's absolute place, in that order, because setting a region moves the cursor home.
  - Lines of the alt screen are cut when the grid gets narrower, so old cells do not come back when it gets wider or show in the peek. A reader of the page's terminal goes through `read_viewport_lines()`, which cuts them too.
- **Live output is held during a replay and not dropped.** The page's incoming queue keeps what arrives and writes it in order when the replay is written.
- **What came before the snapshot is dropped.** Held output that is already in the snapshot would draw an old frame over the new one, and a program that sends only differences never repairs that. So the page empties the queue when the answer arrives and before it writes it, and traces the count as `replay-drop-held`.
- **A replay never leaves a terminal blank.** A reload clears the terminal directly before it writes the new frame, so the old one stays until then and also when the replay fails. A watchdog ends a stuck replay after 5 s and starts it once more. The trace has `replay-start`, `-write`, `-abort`, `-done`, `-error` and `-watchdog`, each with its number.

**What find can reach** follows from the replay. A search covers what this terminal holds. That is up to 20,000 lines (`TERMINAL_SCROLLBACK_LINES`, 5,000 in 0.74.0). A terminal that opened with the end of a long output loads the rest at the first search, and the search runs again over all of it. Where the first fit of a window has changed the grid, the replay is the parsed grid with about 500 lines, until 512 K follow that change. The alt screen has no history. The find bar therefore promises nothing: its line for no matches names the lines the terminal holds (`read_reach()`), or says "on screen". A search starts at the newest match, and "older" goes up.

**The history view** lifts the limit of the alt screen for an agent that can write its conversation out. For Claude Code that is Ctrl+O and then `[` (`crates/main/agent/adapters/claude/sessions/src/claude/history_view.rs`).

- Opening the bar sends `session:openHistoryView`. The host types the keys (`core/history_view.rs`), each only when its own screen shows that the agent is ready for it, and goes back when the agent does not answer. A Ctrl+O that opens a view the host does not know is pressed again and reported as `unrecognized-view`.
- The agent writes the conversation since its last compaction into the normal buffer, and the bar searches all of it. From the first key until the agent is back, the transcript, the parsers and the activity engine do not hear that output.
- The page raises its limit to 50,000 lines (`HISTORY_VIEW_SCROLLBACK_LINES`). It empties the history when the agent leaves the alt screen, so an earlier write-out is not counted twice, and again when it returns.
- Closing the bar types Ctrl+O. The host also closes the view of a window that is gone.
- The view is a snapshot. A turn that runs meanwhile goes on and shows when the bar closes. A long Claude Code session wrote 7,269 lines in 2.3 s.

### Focus catch-up and mouse reports

- **A terminal that comes back into the focused set loads again.** The window takes no output for a session outside the set. A terminal out of view hears of its return through `on_reveal()`. A session can also leave the set while its terminal stays in view, such as one whose task window another window owns, or one behind a closed command bar. For those `focused_terminals.rs` has the second signal (`sync()`, `on_terminal_refocus()`). Both load the snapshot with no resize and without taking the focus, and neither interrupts a replay that runs.
- **Mouse reports go out like any input.** Typed input is collected for one turn of the page and sent in one write (`write_batcher.rs`), so a fine wheel can give a program several reports at once. From August to December 2026 the Electron app sent each report by itself, 16 ms apart, because Claude Code's full-screen view dropped rows on a fast wheel. A check with Claude Code 2.1.334 found no lost row in about 60,700, and the workaround went. The rig is `scripts/probe-claude-wheel-omission/`. Run it against the Claude Code of the day before you bring such a workaround back. The press on a link is still held back until it is clear whether it opens the link (`is_button_report()` in `terminal_links/link_gesture.rs`).
- **Where a wheel tick's time goes.** Measured in 0.74.0 on Windows 11 with Claude Code 2.1.310: the agent answered a report after 2.5 to 3 ms at the median, and the picture was there after 7.5 ms, mostly the wait for the display's next frame. The app adds no flush for a window to that.
- **What the trace says of the focus.**
  - `focus-union-gained` and `focus-union-lost` come from the core, `terminal-unfocus` and `terminal-refocus` from the page.
  - `arrival-focus` has the answer to a terminal that asked for the keyboard, the reason (`hidden`, `claim`, `claim-mismatch`, `window`, `window-mismatch`, `occupied`, `burst-taken`, `unclaimed`), the `site` that asked, and what the answer was based on.
  - `arrival-claim` and `arrival-claim-clear` say when a claim was made. No `arrival-focus` at all means that nothing asked ([Terminal ownership](terminal-ownership.md#terminal-ownership-handoff)).

  `kangentic_devtools_terminal_state` shows them in one line of time with the resizes and replays. `kangentic_devtools_terminal_forensics` shows one session's rows on the page, the host's grid and the raw bytes side by side, which tells what the agent never sent from what the app lost.

### Traces and the launch overlay

- **The core's trace survives a restart, in builds with the developer tools.** Every entry is also a line of `<configDir>/logs/terminal-trace.jsonl` (`crates/devtools/main/src/terminal/trace.rs`), up to 8 MB and one older file `.1`. `process` says whether the core (`main`) or the terminal host (`pty-host`) wrote it. The page's own list is not kept.
- **Does the agent draw at the size it was given?** In builds with the developer tools, one second after a session's last resize, `composed_width_sampler.rs` measures the width the agent draws at, for a session in the alt screen. The entry `composed-sample` has it beside the grids of the core and the host. `matchesPty: false` with two equal grids names an agent that did not follow. Trust that verdict over the number, which can be a multiple or a fraction of the true width.
- **The launch overlay waits for the agent.** A terminal lifts it when the core says that the session's agent is on the screen (`mark_agent_ready()`), or when it exited. The sign is the agent's first text after the shell ran the command, its first entry into the alt screen, its SessionStart hook, or 15 s. The first output is no sign, because a shell's greeting is output too. The terminal is mounted under the overlay, drops output until then, and replays. See [The launch overlay](../../integrations/agents/adapter-interface.md#the-launch-overlay).
- **A veil covers a warm mount.** A running session shows no overlay, so its fit, replay and refit could be seen as a flash. A plain cover in the terminal's background color stays over it until the first replay has settled. Every way a replay can end goes through `settle_replay()`, so the veil always lifts.

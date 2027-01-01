---
type: Reference
title: Embedded browser pane
description: Which browser draws the Browser pane on each system and how a page is held apart from the app, how cookie jars are keyed per task, how numbered annotations (selected elements and drawings, each with a note) are drawn into the page, saved as a draft and sent as one XML-tagged prompt through the paste engine, how agents drive the pane with kangentic_browser_* tools, and its settings, limits and zero-quota preview.
tags: [browser, chromium, capture, paste-engine, agent-driving]
sources:
  - resource: crates/renderer/components/browser/src/
  - resource: crates/main/browser/pane/src/
  - resource: crates/main/browser/chromium/src/
  - resource: crates/main/browser/pane-link/src/
  - resource: crates/main/browser/cdp/src/
  - resource: crates/main/browser/sessions/src/pane/annotation_drafts.rs
  - resource: crates/shared/domain/src/browser/automation_config.rs
  - resource: crates/main/browser/sessions/src/drive/agent_input.rs
  - resource: crates/main/browser/sessions/src/cookies.rs
  - resource: crates/main/browser/sessions/src/drive/dev_server_error.rs
  - resource: crates/main/browser/sessions/src/pane/downloads.rs
  - resource: crates/main/browser/sessions/src/drive/drive_queue.rs
  - resource: crates/main/browser/sessions/src/pane/guest_policy.rs
  - resource: crates/main/browser/sessions/src/registry/guest_stores.rs
  - resource: crates/main/browser/sessions/src/lanes/idle_sweep.rs
  - resource: crates/main/browser/sessions/src/cookies/jar_seeder.rs
  - resource: crates/main/browser/sessions/src/cookies/jar_sweep.rs
  - resource: crates/main/browser/sessions/src/lanes/lane_handoff.rs
  - resource: crates/main/browser/sessions/src/lanes.rs
  - resource: crates/main/browser/sessions/src/cookies/loopback.rs
  - resource: crates/main/browser/sessions/src/pane/pane_detach.rs
  - resource: crates/main/browser/sessions/src/drive/pane_driver.rs
  - resource: crates/main/browser/sessions/src/pane/pane_opener.rs
  - resource: crates/main/browser/sessions/src/drive/passkeys.rs
  - resource: crates/main/browser/sessions/src/pane/pop_out.rs
  - resource: crates/main/browser/sessions/src/registry.rs
  - resource: crates/main/browser/sessions/src/registry/state_files.rs
  - resource: crates/main/browser/sessions/src/drive/throttle.rs
  - resource: crates/main/browser/sessions/src/drive/viewport.rs
  - resource: crates/main/browser/sessions/src/guest_page_script.rs
  - resource: crates/main/core/src/browser/browsers.rs
  - resource: crates/main/browser/window-panes/src/
  - resource: crates/app/src/window/panes.rs
  - resource: crates/app/src/screen/page_panes.rs
  - resource: crates/main/startup/src/windows/guest.rs
  - resource: crates/main/startup/src/windows/open_policy.rs
  - resource: crates/main/startup/src/windows/popup.rs
  - resource: crates/main/startup/src/windows/permissions.rs
  - resource: crates/main/ipc/handlers/src/browser.rs
  - resource: crates/main/ipc/handlers/src/browser/capture.rs
  - resource: crates/main/ipc/handlers/src/browser/browser_payload.rs
  - resource: crates/main/ipc/task-lifecycle/src/files/session_captures.rs
  - resource: crates/main/ipc/task-lifecycle/src/messages/paste_error_message.rs
  - resource: crates/main/ipc/task-lifecycle/src/command_terminals/command_terminal_browser.rs
  - resource: crates/main/pty/sessions/src/typing/paste_engine.rs
  - resource: crates/main/pty/lifecycle/src/terminal_submit.rs
  - resource: crates/main/pty/lifecycle/src/write_queue.rs
  - resource: crates/main/agent/mcp-http/src/tools/browser_tools.rs
  - resource: src/shared/browser/external-url.ts
  - resource: crates/shared/domain/src/browser.rs
  - resource: crates/shared/domain/src/browser/partition.rs
  - resource: crates/shared/domain/src/browser/owner.rs
  - resource: crates/shared/domain/src/browser/guest_shortcuts.rs
  - resource: crates/shared/domain/src/browser/zoom.rs
  - resource: crates/shared/content/src/keybindings/combo_match.rs
  - resource: crates/renderer/window-manager/src/bridge/use_browser_pane_request_bridge.rs
  - resource: crates/renderer/hooks/src/input/use_browser_mouse_navigation.rs
  - resource: crates/renderer/utils/board/src/browser/browser_navigation_registry.rs
---
# Embedded browser pane

A pane beside the terminal in the task-detail window. It shows a real web page, takes a picture of it with the user's annotations and what they point at in the page, and sends that to the task's agent as one prompt.

A "decision N" below is entry N of the [decision log](decision-log.md).

## User-facing flow

1. Open a task whose agent runs and click the **Browser** button in the window's header. It and **Changes** take the same place, so only one shows. The button only shows and hides: a hidden pane's page goes on for the agent. Editing the task covers the pane with the form and keeps the page the same way. A badge on the button, and a green globe at the right end of the card's title row, both say that a page is on for the task (showing, hidden, parked or offscreen). The badge is a pulsing green Play while an agent drives the page and a still green clock while none does, and the button's tip says it in words. A page nobody can see closes by itself after 30 minutes unused (decision 57). **Close browser**, the red-tinted button at the far left of the pane's navigation bar and an item of the task menu, ends the page and frees its memory. The next show opens the saved address fresh. A page that closes itself (`window.close()`) closes the pane too, and its address is forgotten (decision 49).
2. The first time in a project the pane asks for an address. Pick one of `localhost:3000`, `5173`, `4321` and `8080`, or type one. It is saved as the project's default.
3. The address bar has back, forward, reload, "use for the project" and "use for this task". The mouse's back and forward buttons work too, in every window, whether dictation is on or off (`use_browser_mouse_navigation.rs`). A press inside the page reaches the app only as `browser:guestMouseButton` (decision 25), which goes to the window that hosts the page and names it. A button that push-to-talk holds is left to dictation, where a tap navigates and a hold dictates. A pane that can go back goes back, and only one at the start of its history, or no pane, hands Back to the app's own page, such as an open workflow.
4. **Annotations.** A small bar floats over the page with **Mark** (`Ctrl/Cmd+Shift+C`) and **Undo**. It can be dragged to any corner, and the corner is kept per project. Mark is one mode: a press that moves 4px or more (`CLICK_SLOP_PX` in `crates/shared/content/src/artifacts/marks.rs`, the same as in the Artifacts view) draws a stroke, and a shorter one picks the element under it. It stays on until `Esc` or its button again. While it is on, a canvas with a picture of the page takes every press, so the page sees none and a menu it has open stays open to be marked. A click asks the page what is under the point (`pick_at_point_script`), a moving pointer outlines that element, one question at a time, and the wheel and a drag with the middle button scroll the page. Ctrl+wheel zooms the pane. Turning Mark on moves the keyboard to the note, which blurs the page's window, so a page menu that closes on that still closes. Every picked element and every stroke joins the ACTIVE annotation, which is any number of elements and drawings under one note. Picking an element that is already in it takes it out. A stroke that touches one of the annotation's drawings joins it, so an arrow's head and shaft are one drawing. Numbered badges are drawn into the page, so they scroll with it (decision 45).
5. **The composer.** With nothing marked the pane has one note row. The first mark turns it into the composer: a header with the count, which folds the list, one row per annotation (number, note, a summary that opens its items so one can be removed, and an X), a dashed **New annotation** row, and a fixed row with **Clear** and **Send**. Text already in the single row becomes annotation 1's note, and a push-to-talk hold that writes there follows it. `Enter` in a note starts the next annotation, `Ctrl/Cmd+Enter` in any note sends, and `Ctrl/Cmd+Z` in an EMPTY note takes back the last mark. At 20 annotations (`MAX_ANNOTATIONS`) the New annotation row is gone. The list gives way before the page does, down to one row.
6. **Send** (the button, `Ctrl/Cmd+Enter` in a note, or `Enter` in the single row) takes a picture of the page with its badges and any selected text, builds the prompt and submits it to the agent's terminal through the paste engine. A failed Send keeps every annotation. One that lands clears them. A press on the canvas or the composer does not send the keyboard back to the terminal (`KEEPS_PANE_FOCUS_ATTRIBUTE`), and a click into the terminal does.
7. **A page that stops says so** (decision 48). A cover over the page reads "This page stopped" with "It ran out of memory." or "It crashed.", and a **Reload** button (`browser_crashed_state.rs`). The next page that loads lifts it, whoever reloaded. The button's badge and the globe on the card, in the Agent Monitor and in a Command Terminal's Running row turn red with a tip, so a hidden pane's crash shows too. The core pushes those marks (`browser:crashedSurfaces`), so they show in the main window for a hidden page and for a pane in a window of its own.
8. **Nothing is lost.** The annotations are saved per task as they change, with one picture of the visible page for each, taken when an item joins it. An annotation that later scrolls out of the screenshot, or was made on another page, is sent with that picture. A page load keeps the list: each mark is drawn again where its selector, or else its test id or tag and accessible name, still finds exactly one element, and its row reads **Not on page** otherwise. A restart brings the draft back when the pane opens. While an agent drives the pane, the badges hide.

## Architecture

### Which browser draws it

| System | Browser | Where it runs |
|---|---|---|
| Windows and Linux | the Chromium the app brings along (CEF), in a program of its own, which [draws the app's page](../../platforms/chromium.md) too | `crates/main/browser/chromium/src/helper/` |
| macOS | the same Chromium inside the app | `crates/main/browser/chromium/src/in_app/`. On GitHub's Macs it has drawn the app's page. Nobody has tried a pane there yet |

Both answer to `PaneSystem` and `Pane` (`crates/main/browser/pane/src/pane.rs`). The window program holds the panes, because a pane is a window inside it. The core decides everything about them: it opens a page, answers what the page asks for, and drives it. The two talk over a line of their own (`crates/main/browser/pane-link`).

**A pane is a window of the system that lies over the app's page,** not an element in it. The page of the app says where it is and what lies over it (`page_place.rs` and `page_cover.rs`). A menu, a tip, a toast or another task window over the pane shows through a hole in it. So does the line around a link's live page while the task's Designer works, and the page goes on taking the mouse. A still picture of the page stands in for it in Mark mode, behind a dialog that dims the whole page, and while the pane moves. A pane nobody can see is put out of sight and its page goes on running. On Windows and Linux a pane takes no input while a message box is open over its window.

**A page is held ready.** When a window with a Browser button has been in front for half a second and its task has no page, the core copies the project's sign-ins into the task's jar and makes one blank page of that jar. The pane takes it when it opens. It costs 9 to 18 MB and goes ten seconds after the window is no longer in front.

### Security model

What a page may do is decided in the core and not in the app's page:

- **It runs apart.** A page has processes of its own and cannot reach the app's page or core. The app reads something in a page only by running a script there, which Mark, the badges and dictation do, or through the driver.
- **One script runs in every page before its own** (`guest_page_script` in `crates/main/browser/sessions/src/guest_page_script.rs`). It gives the page nothing. It hides passkey autofill (`mediation: 'conditional'`) and holds such a request open, so that a sign-in page does not open the "Choose a passkey" dialog of Windows as it loads (decision 51).
- **Addresses.** A pane opens and follows only http and https (`GuestRules::may_navigate` in `crates/main/startup/src/windows/guest.rs`). Any other start address becomes `about:blank`.
- **Popups.** `window.open` and `target=_blank` to http and https open a framed window in the pane's own jar, and every other scheme is refused (decisions 10 to 12). A middle click by an agent opens nothing (decision 53).
- **Permissions and downloads.** All permission requests are refused but one (decision 14), and a download goes to the Downloads folder (decision 13). `GuestPolicy` answers for a pane, its popups and a hidden page alike.
- **Dialogs.** The browser draws no JavaScript dialog of a page. It is answered at once by what the agent last armed (see `kangentic_browser_handle_dialog` in [Browser actions](../../integrations/mcp-server/browser-actions.md)).
- **Zoom** belongs to a site within one jar, because Chromium keeps one zoom for each host of a profile. Each task has a jar of its own, so its zoom does not reach another task's pane on the same dev server. Two panes of one jar, such as two Command Terminals of a project, share it.
- **Chromium asks for nothing by itself.** On Windows and Linux only a page's own requests leave the computer, held by the check `quiet` of `pane_check` in `crates/main/browser/app-window`. So no form and no password is looked up at Google, and a name is looked up as the system does it. A system that is set to find its proxy by itself still has the name `wpad` looked up, because a page behind such a proxy needs it. The switches are in `crates/main/browser/chromium/src/helper.rs`, the setting of a profile in `helper/page.rs`.
- **Links of the app's own page** never open a window of the app. An address with an allowed scheme (`EXTERNAL_OPEN_SCHEMES` in `crates/shared/domain/src/browser.rs`) goes to the system's browser.

Keys that the user types into the page go to the page. `GuestRules::takes_key` takes these first:

- `F5`, `Ctrl+R` and `Cmd+R` reload the page.
- The wheel zooms the pane while `Ctrl` is held (`wheel_zoomed` in the same file), unless the page calls `preventDefault` on it. A pinch on a touchpad reaches the page as the same event, and the pane does not zoom. On macOS the wheel zooms no page yet.
- Tab and Shift+Tab go from the app into the page, to where its keyboard was last. In 0.74.0 they went to its first and its last control. At the end of the page they go back to the app.
- Mark's key runs Mark in the pane that hosts the page (`browser:paneShortcut`), because the pane cannot see a key typed into the page. That costs the page its own use of it: a web terminal that copies on `Ctrl+Shift+C` does not get it. Undo and Send stay with the page, whose text fields use the same keys.
- While an agent drives the pane, the user's keys go to their terminal and not to the page. Only a key in the middle of a composition (an input method or a dead key) stays with the page, because taking it would break what is being composed. A chord with no safe form for a terminal is dropped, so a reload does not happen in the middle of a drive (decision 17).

**Cookie isolation:** the jar is keyed PER TASK by `browser_partition_for_task` (`crates/shared/domain/src/browser/partition.rs`), which gives `persist:kng-<projectId>-<taskId>` with the hyphens of the ids taken out. The key is the task and not its worktree path, so the jar follows the task when its folder moves. A browser scopes cookies to the HOST and not the port, so two tasks with dev servers on `localhost:4200` and `:4300` would overwrite each other's session in one jar. So loopback hosts (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`) stay in the task's jar, and an identity jar for each project (`persist:kng-<projectId>-identity`) shares all other sign-ins (decision 33). The names say whose jar it is, which is what the sweep and Clear browser data read. The old single jar `persist:kangentic-browser` is still used with no project, and Clear browser data clears it too. A project's Command Terminals share one jar, `persist:kng-<projectId>-terminals` (decision 43): `browser_partition_for_owner` gives it for a Command Terminal and the task's own for a task.

### Capture and prompt payload

`crates/main/ipc/handlers/src/browser/capture.rs` handles the message:

1. It refuses a `sessionId` that is not a UUID, and refuses while the session's agent is still starting, before it writes a file: the shell would swallow the paste ([Held messages](../sessions/held-messages.md)).
2. It writes the picture to `<projectRoot>/.kangentic/sessions/<sessionId>/captures/capture-<timestamp>.png` and waits until it is there. `projectRoot` is the TASK's project, so a pane of a project in the background writes into its own. The folder and the agent's path come from `session_captures.rs`, which the long diff of a Changes comment uses too.
3. It works out the path the agent gets, relative to the folder the core recorded for the session's agent. The pane's own idea of that folder counts only for a session the core does not know. A worktree sees `../../sessions/<sid>/captures/foo.png`. On another drive of Windows it is the absolute path, with a warning in the log.
4. With no annotations, `build_prompt_payload` gives the note, a line `Screenshot: @<path>`, and a `<browser_context>` with `<url>` and, when there is one, `<selected_text>`.
5. With annotations, `build_annotations_payload` gives two plain sentences (each number matches a badge in the screenshot, and coordinates are CSS px of the whole page), the screenshot, one `@` line per picture of an annotation the screenshot does not show, copied from the draft folder, and then one block:

   ```
   <annotations url="..." viewport="1280x720" scroll="0,640" scale="1.5">
     <annotation n="1">
       <note>...</note>
       <element role="button" name="Save" tag="button" testid="save" rect="32,256,118,34">
         <selector>...</selector>
         <classes>...</classes>
         <styles>...</styles>
         <ancestors>...</ancestors>
         <outer_html>...</outer_html>
       </element>
       <drawing strokes="3" box="250,270,220,62" start="470,332" />
     </annotation>
     <annotation n="3" url="..." on_page="false">...</annotation>
   </annotations>
   ```

   The note comes before what it points at. Role, accessible name, tag, test id, id and rect are attributes, because the agent searches the code for them. The selector is text, because selectors carry quotes. An annotation repeats `url` only when it was made on another page. A drawing is its stroke count, box and first point, and nothing guesses which element it means. `scale` is the picture's width against the viewport's. Past `ANNOTATIONS_INLINE_LIMIT` (6,000 characters) each element's `styles`, `ancestors` and `outer_html` move to `annotations-<stamp>.xml` beside the screenshot, named on a line of its own. Notes, identity and selectors never move.
6. It submits the prompt as a bracketed paste with the source `browser-capture`.

Captures live in the session's folder, so they go with it: when the task moves to To Do or the Backlog or is deleted, except while the session still runs. The next time the project opens, a sweep takes what was left.

### Annotation drafts

`crates/main/browser/sessions/src/pane/annotation_drafts.rs` keeps a task's unsent annotations in `<projectRoot>/.kangentic/browser-annotations/<taskId>/`: `draft.json` with the notes and items, and a `capture-<id>.png` for each picture. The pane saves 500 ms after the last change, and saves a picture when it is taken. A save deletes the pictures the draft no longer names, once they are a minute old. Clear and a Send that landed discard the folder, and so do a task that is reset, demoted or deleted and a Command Terminal that ends. Every file is written beside its place and then renamed. The colons of a Command Terminal's key are replaced, to make one folder name.

### Paste engine

`crates/main/pty/sessions/src/typing/paste_engine.rs` pastes a message into an agent's terminal and makes sure it was sent. `crates/main/pty/lifecycle/src/terminal_submit.rs` calls it.

1. **Chunks.** The text goes in chunks of 1024 characters, and the rest of the app goes on between two of them. The size is one that Windows ConPTY's reader reliably takes in one read.
2. **Settle.** It waits until the agent has been quiet for 250 ms after its first output, for at least one second, and up to a limit that grows with the text.
3. **Enter goes through the queue** of the session, as a person's key does. Claude Code took one that went past the queue for something else.
4. **Evidence.** After Enter, something has to show within 3 s that the agent took it: the adapter's check (`submission_verifier` for a paste, which no agent has today), a change of the session's activity, or at least 50 bytes of output. Any one is enough, and a check that says no does not rule out the others. Output does not count at first for an idle session whose agent tells of a turn through hooks (`expects_turn_after_submit`), because the agent can redraw the paste after Enter. A slash command, a session in the middle of a turn and the second try always count it. With no evidence it presses Enter once more and waits 2 s. When that shows nothing either, the send fails with a toast (`paste_error_message.rs`), unless at least 50 bytes came after the first Enter. An agent that exits meanwhile ends the send at once.
5. **A prompt that opened meanwhile.** When the agent turns bracketed paste off during the call, a permission prompt or a dialog has the keyboard. Then Enter is not pressed again, because it could confirm something destructive, and the toast says so.
6. **Packets ahead of the text.** `leading_packets` are written first, each as a packet of its own, with one settle and one Enter after the text. `paste_packets` writes packets and presses no Enter, which is how a dropped file lands in the prompt. A phone's uploads use both ([Scope](../../integrations/mobile-bridge/scope.md)). The phone writes nothing while the session has bracketed paste off or is at a permission prompt, because raw bytes would then reach that prompt.

The engine never asks which agent it is. A slash command typed for an automation has a check of its own (`command-injection`), which most agents provide.

**It needs no window that shows the terminal.** It reads the output of the session itself, so it works the same for a session nobody looks at. Messages from an agent or a phone often go to such a session.

### Capture and Drawing

All of these are in `crates/renderer/components/browser/src/`:

- `capture_composite.rs` takes the picture for Send and draws a stroke that is still being drawn onto it. Finished strokes and badges are already in the page.
- `guest_capture.rs` has the limits on every wait for the page. A picture that does not come in 3 s, or holds no pixels, is asked for again: three times for Send, which then fails with "The page gave no screenshot", and four for an annotation's own picture. Send goes on without the selected text or the state of a mark when the page does not answer.
- `use_drawing_overlay.rs` holds a stroke only while it is drawn. On release it turns the stroke into page px (divided by the zoom, plus the page's scroll) and adds it to the active annotation. The canvas keeps the ink until the page has drawn it. A left press with another button held, such as push-to-talk, comes as a move of the pointer, so `chorded_stroke_change` starts and ends the stroke there.
- `inspect_script.rs` has Mark's scripts. They run in the page, so they stay JavaScript, in `scripts/`. None of them dispatches an event or leaves a listener. Each selector is made unique when it is picked, by adding `:nth-of-type` from the leaf up until the page has one match. A press on a badge finds the element beneath it.
- `annotations/annotation_model.rs` is the list as plain data, with every edit as a function.
- `annotations/annotation_layer_script.rs` and `crates/renderer/components/browser/src/scripts/annotation-layer.js` are the badges in the page. They have one element with a CLOSED shadow root, so the page's CSS never styles them and no lookup in the page, an agent's included, finds them. The app hands over the whole state at each change, and the layer draws again by itself on a scroll, a resize or a change of the page. The app keeps one `nextBadgeClick()` call open, which answers when a badge is pressed. The press stops inside the layer, so a page menu that closes on an outside press stays open.
- `annotations/use_browser_annotations.rs` loads and saves the draft, takes the pictures and answers a click on a badge. `annotation_composer.rs` and `annotation_bar.rs` are the composer and the bar.

### URL persistence

- A task's or a Command Terminal's own address is in `<projectPath>/.kangentic/browser-urls.json`, a flat `{ [ownerKey]: url }` (`crates/main/browser/sessions/src/registry/state_files.rs`). The key is a task's id or `command-terminal::<projectId>::<slot>`.
- The project's default is the setting `browser.defaultUrl`, in the project's `config.json`.

Both are read and written for the project the pane names, never for the one that happens to be open, because a pane in its own window or in a kept window outlives a project switch.

The task's address wins over the project's, and with neither the pane shows the empty state. Every page the pane goes to becomes the task's address. The project's default changes only by "use for the project" or in Settings. A task's first navigation used to set it, and then every other task opened on the wrong dev server.

The pane does NOT default to a port the app chose. That would be a number the user never configured, and a project has its own ports in `angular.json`, a vite config or a compose file. So the list of ports answers a question an agent asks (`kangentic_reserve_dev_ports`) and assigns nothing (decision 30).

### Agent automation (`kangentic_browser_*`)

Agents drive THIS pane with 27 tools (`crates/main/agent/mcp-http/src/tools/browser_tools.rs`): open, screenshot, click, type, query the DOM, read the console, wait, navigate, and eval when it is allowed. So an agent can check its own work against the dev server the user has open.

- **Opening and closing.** An agent opens its OWN pane with `kangentic_browser_open_pane` and closes it with `kangentic_browser_close_pane`. The page of the app owns which panes are open, so `pane_opener.rs` checks everything in the core first (the open project, the project's `browser.enabled`, the task, the address), saves the address, pushes `browser:paneOpenRequest`, and then waits until the pane has REGISTERED a page. A mere answer "I set the flag" would not mean that the pane can be driven. In the page, `use_browser_pane_request_bridge.rs` opens the pane, or holds it behind the terminal for an `own-work` call (decision 46), and when no window has the task it opens one that is parked. It never shows, raises or focuses a window (decision 44). A task that has not reached the board yet is waited for. See [Browser panes](../../integrations/mcp-server/browser-panes.md#browser-automation-tool-surface-kangentic_browser_) for the arguments.
- **Registration.** `registry.rs` gives each page a HANDLE (`pane_<8hex>`, or `lane_<8hex>` for a hidden page) with its task and the session that owns it. The handle names one page for its whole life: a session that starts over takes the page along, another page always gets a new handle, and a handle whose page is gone answers `surface-gone` and names the replacement (decision 34). `kangentic_browser_list_panes` reads the address from the page itself, so it is right after a single-page app changed it.
- **Driving.** `pane_driver.rs` finds the page, attaches the Chrome DevTools Protocol to it and runs the helpers in `crates/main/browser/cdp/`. Calls on one page take turns (decision 26). Only `interact`, `navigate` and `eval` calls take the pane from the user and arm the passkey guard. The driver stays on the page only while the agent has it. The person's first press or key takes it off, and a call that only watches a page the person has lets go again at its end (`let_go_of_users_page` in `passkeys.rs`, decision 58). A pane under a `set_viewport` size keeps it until Reset. An `observe` call takes no pane and arms nothing, and a click or key inside one is refused (decision 50, and [which tools lock the pane](../../integrations/mcp-server/browser-panes.md#which-tools-lock-the-pane)).
- **Command Terminals** have this pane too, under `command-terminal::<projectId>::<slot>` (`crates/shared/domain/src/browser/owner.rs`) wherever a task has its id. The address of the agent's tools names its session, so it drives its own pane. The panel is taken down each time it hides, so `command_terminal_browser_host.rs` keeps the pane outside it and lays it over its place (decision 43). Its layout is saved per project and slot, and the core closes pane, pop-out and hidden page when the terminal ends. See [Command Terminal](../renderer/command-terminal.md#browser-pane).
- **A task's Design agent** never drives this pane. It has a hidden page of its own under `design-agent::<taskId>`, in the task's jar, open only while one of its turns uses it (`design_browser.rs`). Neither side can list or drive the other's page (`surface_reach.rs`), and the globe and the Browser button stay with the task's own (decision 56). See [A Design agent's hidden page](../../integrations/mcp-server/browser-panes.md#a-design-agents-hidden-page).
- **Gating.** The global **Browser automation** settings are read at every call. `eval` is off by default. See `.claude/rules/browser-automation-driver.md`.

## Cross-platform notes

| Platform | Concern | Status |
|---|---|---|
| Windows | ConPTY takes 1 to 5 ms for each write | Adds about 500 ms to 1 s to a paste past 100 KB. Not a bug |
| Windows | The agent's path to a capture on another drive | The absolute path, with a warning in the log |
| Windows | A dev server in WSL that `localhost` does not reach | The empty state gives the hint `wsl hostname -I` |
| Linux | Grey tint over the page while an agent drives | None. X11 has no see-through window inside a window. The ring and the label show |
| All | Sound and video in H.264, H.265 and AAC | Not played, because the bundled Chromium comes without them |
| Linux | Wayland | The app runs through X11 there too |
| macOS | The whole pane | Built and never run on a Mac |
| All | A dev server with its own HTTPS certificate | The browser shows its warning page |
| Windows, Linux | A server that asks for a client certificate | The browser shows its own box to pick one, where the user sees the page and no agent drives it. A page that an agent opened gets the box once the user has touched it. A Design agent's page never does. Else the page loads without a certificate |
| macOS | A server that asks for a client certificate | The page loads without one |

## HMR and dev servers

The page runs in a normal Chromium, so WebSocket, ES modules and fetch all work. A dev server that patches the page in place does so silently. One that reloads it keeps the annotations: each is drawn again where its selector still matches, and one made on the previous page keeps its own picture.

## Settings

- `browser.defaultUrl` (per project): the address when the task has none of its own.
- `browser.enabled` (per project, default on): when off, the Browser button is hidden AND `kangentic_browser_open_pane` refuses with `browser-pane-disabled`. The core checks it, because a pane opened with the setting off would have no button to hide it with.
- **Clear browser data** clears every jar of the project: one for each task, the identity jar, the Command Terminals' and the old shared one. `project_partitions` (`crates/main/browser/sessions/src/cookies/jar_sweep.rs`) finds them by their names. It asks first, and that question has no "don't ask again". The addresses of tasks and the project's default stay, because they are part of the work and not of the browsing. An open pane has to be reloaded to see it. Jars of deleted tasks and projects go at the next start (decision 32).

These three are in the Browser tab, which is saved per project.

- **Browser automation** is a tab of its own for all projects (`browserAutomation`): `enabled`, `allowInteraction`, `allowNavigation`, `allowEval` (default off) and `restrictNavigationToLocalhost` (default off). It is a security policy across projects, so it is global.

## Limitations and future work

| Item | Status | Notes |
|---|---|---|
| Per-adapter submission verification | Commands only | An adapter answers for a context through `submission_verifier`. For a paste no agent has a check, so activity and output are the evidence |
| Clear browser data in settings | Done | See Settings above |
| Orphaned cookie jars from deleted tasks and projects | Done | Removed at the start of the app. See decision 32 |
| Carrying an IdP login across a project's tasks | Done | Through the identity jar, loopback hosts left out. See decision 33 |
| Pop-out window for a second monitor | Done | See decision 7. The page moves as it is. Dictation and the mouse's Back and Forward work there ([Dictation](../dictation.md#every-window-dictates)) |
| DOM tree picker | Future | Nice to have |
| File downloads | Done | Saved to the Downloads folder with a toast. See decision 13 |
| Permission requests (camera, mic, geo) | Done | Refused. See decisions 5 and 14 |
| `window.open` / `target=_blank` popups | Done | A framed window in the pane's jar. See decisions 10 to 12 |
| First-party Google sign-in inside the pane (navigate to `accounts.google.com`) | Works | Checked by hand on 2026-08-26 with 0.74.0's pane. See decisions 15 and 33 |
| Google OAuth "Sign in with Google" popup (third-party federated) | Unverified | Google refused the popup of 0.74.0 while its user agent named Electron (decision 15). The app's user agent never does (decision 41), and nobody has tried the popup again |
| An agent's open putting a window over the user's work | Done | The pane opens in a parked window. See decision 44 |
| Focus moving into the pane while an agent drives it | Done | The keyboard stays with the app through an agent's clicks and keys, and the pane shows the drive. See decisions 16 to 19 |
| `type` / `keypress` without a selector | Works | The key reaches the page, wherever the keyboard is. 0.74.0 refused it with `pane-not-focused`. See decision 18 |
| A navigation the page's `beforeunload` refuses | Reported | The page stays, and the call answers `navigation-refused-by-page`. `kangentic_browser_handle_dialog` with `accept: true` and then navigating again gets through |
| Dictation into the pane's note input | Done | A focused text field wins over every terminal. See decision 21 |
| Dictation in the rest of the app | Done | Any focused text field is a target. See decision 21 |
| Auto-submit committing a half-written form | Done | Release presses Enter only where Enter commits ONE field. See decision 21 |
| Dictation into a text field inside the page | Done | It fills and never submits, and a password field refuses. A field in a frame of another site stays unreachable. See decision 24 |
| The dictation chip covering pane controls | Done | It anchors to the field or to the terminal's own pane. See decision 23 |
| Scrolling | Done | `kangentic_browser_scroll` sends a real wheel. See decision 40. PageUp, PageDown, Home and End arrive without their default action, so `keypress` does not scroll |
| `keypress` chord on a digit or punctuation key | Done | The event names the real key, such as `Digit1` for `Ctrl+1` (`crates/main/browser/cdp/src/key_combo.rs`). A character with no key of its own on a US keyboard carries no `code` |
| Modifier-click (Ctrl/Shift+click) | Future | `click` takes no modifier |
| Google refusal signature (`/signin/oauth/error`) | Unverified | Written from Google's documentation, never captured from a live `disallowed_useragent` bounce. When it is wrong, no message box appears |
| Devtools for the page | Future | More useful, less safe |
| Capture history / thumbnails | Future | Feature polish |
| A real passkey device | Unverified | Every check used a virtual one |

## Driving the browser tools in a `/preview` (zero quota)

A preview answers the `kangentic_browser_*` tools as the app does. What they need is a CALLER SESSION:

1. **`kangentic_browser_open_pane` refuses a connection with no caller session** (`no-caller-task`), on purpose. The tool takes no `taskId`, so it can only open the caller's own pane (`.claude/rules/browser-automation-driver.md`). The address `/mcp/<projectId>` gets the refusal, and `/mcp/<projectId>/<callerSessionId>` works.
2. **A pane belongs to a session that runs.** The session is the owner in the registry, and names the folder of the captures and the terminal Send pastes into.

On Windows a preview has a mock agent that costs nothing, so moving a task into a column that runs an agent gives it a session. The mock agent leaves by itself after two minutes. A preview on macOS and Linux starts no agent. Then talk to the address of that session:

```
# The address and the token are in <project>/.kangentic/mcp-config.json, once the project is open.
# The projects of a preview are clones in preview-projects/, in the folder that its log names.
POST http://127.0.0.1:<port>/mcp/<projectId>/<sessionId>
  X-Kangentic-Token: <token>
  Accept: application/json, text/event-stream
  {"jsonrpc":"2.0","id":1,"method":"tools/call",
   "params":{"name":"kangentic_browser_open_pane","arguments":{"url":"..."}}}
```

Two things cost time when forgotten:

- **A change of the core closes the open Browser panes.** The preview builds it and starts a new core behind the open window, and the log says when it has taken over. Before that line you still test the old one.
- **A check of who has the keyboard proves nothing in a minimized window.** A preview opens minimized, and a window that is not in front has no keyboard to lose.

## Test coverage

- **The paste engine:** `crates/main/pty/sessions/src/recordings/typing.rs` compares the paste, its waits, the second Enter and the failures with recordings of 0.74.0.
- **What a page may do:** `crates/main/startup/src/windows/guest/tests.rs` and the tests in `open_policy.rs`, `popup.rs` and `permissions.rs` beside it.
- **Sessions of the browser:** `crates/main/browser/sessions/tests/sessions/` has the driver and its refusals (`driving.rs`), turns (`turns.rs`), opening and closing (`opening.rs`), the registry, hidden pages, cookies, jars, downloads, drafts, passkeys, sizes and the terminal's keys, all with a fake page.
- **The driver's protocol:** `crates/main/browser/cdp/tests/` has the mouse and key messages, focus, screenshots, what letting go of a page switches off, and that a watching call cannot act.
- **The pane on the screen:** `crates/renderer/components/browser/tests/` has the annotation list, the addresses, the scripts, the canvas, the pictures and the markup. `crates/renderer/utils/board/tests/recorded/fields.rs` and `focus.rs` have the text targets, the chip's place and where dictation goes.
- **The core's side of a pane:** `crates/main/core/src/tests/panes_asked.rs`.
- **With a real browser,** started by hand: the examples `pane_check`, `session_check` and `page_check` in `crates/main/browser/app-window`, and `crates/app/drive/drive-panes.mjs` and `crates/app/drive/drive-agent-page.mjs`, which play the whole app.
- **Not tested by a machine:** whether Google's refusal address still matches, a real passkey, and everything on a Mac.

## Files

```
crates/main/browser/
  pane/              what a page of a browser is: PaneSystem, Pane, profiles
  chromium/          the bundled Chromium: a program of its own, and in the app on macOS
  pane-link/         the line between the core and the window that holds the panes
  cdp/               the one driver: input, keys, DOM, evaluate, screenshots, throttle
  sessions/          who owns which page, and all that a task's browser needs beside it
    registry.rs        open pages by handle, and the handles that are gone
    targets.rs         which page a call means
    pane_opener.rs     open and close a pane for the caller
    pane_driver.rs     one call: gate, target, turn, keyboard, passkeys, error
    drive_queue.rs     calls on one page take turns (decision 26)
    drive_log.rs       a line for each drive: caller, page, wait, outcome
    agent_input.rs     when an agent begins and ends driving a page
    lanes.rs           the hidden form of a task's one page (decision 39)
    lane_handoff.rs    keeps a driven page when its pane goes (decision 29)
    pane_detach.rs     pop out and dock
    viewport.rs        sizes (decision 38)
    throttle.rs        network, CPU and held requests (decision 55)
    passkeys.rs        who has a page: an agent's passkeys go to a virtual authenticator, and the person's
                       press takes the driver off (decisions 47 and 58)
    cookies.rs         the one place that copies cookies
    jar_seeder.rs      shares sign-ins in a project (decision 33)
    jar_sweep.rs       removes jars whose task is gone (decision 32)
    idle_sweep.rs      closes a page nobody sees (decision 57)
    design_browser.rs  a Design agent's page (decision 56)
    dev_server_error.rs  reads a build error's overlay (decision 31)
    downloads.rs, guest_policy.rs, annotation_drafts.rs, state_files.rs

crates/main/startup/src/windows/   what a page may open, ask for and do with keys; popups
crates/main/ipc/handlers/src/browser.rs   the messages of the pane
crates/main/core/src/browser/browsers.rs    connects all of it in the core
crates/main/browser/window-panes/src/   pages that show, and the windows of popups
crates/app/src/window/panes.rs     the panes in the window program
crates/app/src/screen/page_panes.rs   the panes as the app's page sees them

crates/renderer/components/browser/src/
  browser_pane.rs, pane_view.rs    the pane
  page_place.rs, page_cover.rs     where the page's window goes and what lies over it
  page_watch.rs                    after which change of the app's page that is looked at, and for how long
  browser_empty_state.rs           the address prompt
  browser_crashed_state.rs         "This page stopped"
  close_browser.rs                 the user's Close (decision 37)
  use_browser_url.rs               which address, and what is saved
  annotations/, scripts/           see Capture and Drawing

crates/renderer/window-manager/src/bridge/
  use_browser_pane_request_bridge.rs   an agent's open and close
  window_parking.rs                    parked windows and held panes (decisions 35 and 36)
  use_browser_download_toast.rs        the toast of a finished download

crates/main/dev-ports/src/lib.rs  the list of dev ports (decision 30)
crates/devtools/main/src/cookie_jars.rs  lists and copies jars, in a build for developers
```

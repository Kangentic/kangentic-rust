---
type: Design
title: Embedded browser decision log
description: "Decisions 1 to 58 behind the Browser pane, cited as decision N from source comments: task-keyed and identity cookie jars, popups, downloads and permissions, agent focus and drive rules, dictation into the pane, offscreen lanes, viewport mechanisms, the user agent, the deny hook that makes it the only browser an agent drives, the Command Terminal's pane, annotations drawn into the page, why an agent opens the pane, passkeys on an agent's page, a page that stops or closes itself, a tool that only reads leaving the pane to the user, a passkey autofill request kept silent, a Design agent's hidden page of its own, closing a page nobody sees after 30 idle minutes, and no driver on a page only a person uses."
tags: [browser, decisions, cookies, focus, lanes]
sources:
  - resource: crates/main/startup/src/windows/guest.rs
  - resource: crates/main/startup/src/windows/open_policy.rs
  - resource: crates/main/startup/src/windows/permissions.rs
  - resource: crates/main/startup/src/windows/popup.rs
  - resource: crates/main/browser/pane/src/
  - resource: crates/main/browser/cdp/src/
  - resource: crates/main/browser/sessions/src/pane/annotation_drafts.rs
  - resource: crates/main/browser/sessions/src/drive/agent_input.rs
  - resource: crates/main/browser/sessions/src/cookies.rs
  - resource: crates/main/browser/sessions/src/lanes/design_browser.rs
  - resource: crates/main/browser/sessions/src/drive/dev_server_error.rs
  - resource: crates/main/browser/sessions/src/pane/downloads.rs
  - resource: crates/main/browser/sessions/src/drive/drive_failures.rs
  - resource: crates/main/browser/sessions/src/drive/drive_queue.rs
  - resource: crates/main/browser/sessions/src/pane/guest_policy.rs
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
  - resource: crates/main/browser/sessions/src/registry.rs
  - resource: crates/main/browser/sessions/src/pane/sign_in_refusal.rs
  - resource: crates/main/browser/sessions/src/registry/surface_reach.rs
  - resource: crates/main/browser/sessions/src/drive/targets.rs
  - resource: crates/main/browser/sessions/src/drive/throttle.rs
  - resource: crates/main/browser/sessions/src/pane/user_agent.rs
  - resource: crates/main/browser/sessions/src/drive/viewport.rs
  - resource: crates/main/agent/common/src/agent/hooks/browser_policy_hook.rs
  - resource: crates/main/agent/mcp-http/src/tools/browser_tools.rs
  - resource: crates/main/dev-ports/src/lib.rs
  - resource: crates/main/browser/sessions/src/guest_page_script.rs
  - resource: crates/shared/domain/src/browser/owner.rs
  - resource: crates/shared/domain/src/browser/zoom.rs
  - resource: crates/renderer/components/browser/src/
  - resource: crates/renderer/components/command-bar/src/command_terminal_browser/command_terminal_browser_host.rs
  - resource: crates/renderer/hooks/src/agents/use_agent_drive_veil.rs
  - resource: crates/renderer/stores/app/src/agent_drive.rs
  - resource: crates/renderer/utils/board/src/browser/agent_pane_open.rs
  - resource: crates/renderer/utils/board/src/dictation/text_target.rs
  - resource: crates/renderer/window-manager/src/bridge/window_parking.rs
  - resource: crates/renderer/window-manager/src/bridge/use_browser_download_toast.rs
---
# Embedded browser decision log

Open questions resolved during the build:

## 1. Cookie isolation

Each task has a persistent cookie jar of its own, `persist:kng-<projectId>-<taskId>`. Concurrent tasks never share a `localhost` jar, and the jar survives a restart. It replaced one shared jar when agent automation shipped: with that one an agent could read another context's signed-in sessions, and concurrent worktrees overwrote each other's localhost cookies.

The key was the worktree path at first (`persist:kngbrowser-<hash(worktreePath)>`), and has been the task's identity since decision 32. Decision 33 narrows this one: `localhost` cookies stay apart, and the cookies of all other hosts are shared in the project, so a Google login is entered once per project and not once per task.

A jar is a profile of the browser that draws the pane. The app allows 64 characters in a profile's name and a jar's name has 69, so `ProfileName` (`crates/main/browser/pane/src/profile.rs`) writes a shorter one and reads the jar's name back.

## 2. Host renderer CSP

Not added when the pane was built. The page of a pane runs in processes of its own and cannot reach into the app's page, so the missing policy is no way out of the pane.

## 3. DevTools exposure

Not enabled. Mark covers the common need, and the tools would be one more way into the page. A pane also has no right-click menu of the browser. Both are switched off in `crates/main/browser/chromium/src/helper/client.rs`.

## 4. File downloads

Left to the browser's default at first. Replaced by decision 13.

## 5. Permissions

Every permission request of a page (camera, microphone, geolocation, notifications and so on) is refused. This was closed when agent automation shipped, because an agent could otherwise navigate to a page that asks by itself. Decision 14 has the one exception and the code.

## 6. Adapter capability shape

An agent's adapter answers `submission_verifier` with a check for one context, or with none. The check reads what only that agent writes, such as Claude's JSONL transcript for a command, and answers yes or no. No code outside the adapter names an agent.

## 7. Pop-out window

The pane gets a window of its own, and its live page moves there and back. It keeps its surface handle, what was typed, the scroll position and `sessionStorage`. In 0.74.0 a guest died with its place in the document, so there each move loaded a new page under a new handle.

The core holds the page, and a `Seat` (`crates/main/browser/window-panes/src/seat.rs`) says which page of the app has it. When a pane closes while its task or Command Terminal has another window, the core hides the page and keeps it for 20 s. When that window closes, it keeps it for 3 s. The next pane of the same owner takes it over. When none comes, the page ends, or stays as the offscreen page of an agent that still runs. The size, the slowed network and the zoom that an agent had set start anew, as in 0.74.0.

A page that crashed is not moved, and neither is one whose app page loads again. Then a new page opens under a NEW handle, and the old one answers `surface-gone` and names it. The closing pane unregisters only the page it registered itself, so it cannot take the newer registration out. `crates/main/browser/sessions/src/pane/pane_detach.rs` waits until the pane is in its new place, drives it once and answers with its handle.

## 8. Surviving a project switch

A task-detail window whose Browser pane is open is RETAINED when its project goes to the background. It stays in the window map, drawn in place but invisible (`opacity: 0`) and inert, so its page keeps running and the task's agent can go on driving it. It draws from a frozen task row, because the board store holds one project, and drops its terminal. Returning to the project ADOPTS the retained window and does not build it again, which keeps the page.

The page is a window over the app's page, not an element in it. `crates/renderer/components/browser/src/page_place.rs` reads the opacity and puts the page's window out of sight. The page keeps its size and goes on running, and a screenshot of it still works (26 to 34 ms). What ends a page is its pane being taken out of the app's page, which is why the window is kept. A page out of sight costs as much memory as one that shows.

On 0.74.0 the way of hiding mattered more: `visibility: hidden` and a place off the screen both stopped the compositor, and `Page.captureScreenshot` then hung until its 5 s bound.

## 9. Cross-project pane isolation

The `kangentic_browser_*` tools find a target in the caller's own project, which comes from the MCP address and not from the tool's arguments. Before that, an agent in one project could drive another project's pane by leaving `taskId` out (the default spanned every pane on the computer) or by naming a sessionId it had read from `list_panes`. The core fills in a pane's project from its session, because the page knows only the project that is open, and that is the wrong one in a pop-out after a switch.

## 10. Popups allowed

`window.open` and `target=_blank` from a pane used to be refused, so a site whose sign-in is a popup looked like a dead button with nothing to explain it. A pane's page may now open http and https addresses. Everything else is refused with a `[WINDOW_OPEN]` line in the log. The rule is `WindowOpenAnswer::for_pane` in `crates/main/startup/src/windows/open_policy.rs`, and `crates/main/browser/window-panes/src/popups.rs` makes the window.

`mailto:` is refused here and allowed from the app's own page. An agent can navigate a pane's page, and opening an address outside starts a program of the system. The page itself may not navigate to such an address either.

There is no setting for popups. It would only bring the dead button back behind a switch nobody would find. The pane says that it allows popups when it opens its page (`allows_popups`), and that word is not the trust boundary: the core decides.

## 11. Popup chrome and hardening

**The title is the origin.** The popup is a window of the system with a frame, and its title is the host of the page: `accounts.google.com`, or `Not secure - <host>` for http. The title bar is the only sign of the origin the window has, and a page that could name itself could pretend to be another. So the page's own title never shows, on any origin, and the title is set again after each navigation. The first title comes from the requested address, before the first byte loads.

**A loopback host is the exception** (2026-11-07). An image on a dev server opened a window titled `Not secure - 127.0.0.1:8765`. Chrome does not mark loopback that way, and the pane exists to show dev servers. A host that `is_loopback_host` (`crates/main/browser/sessions/src/cookies/loopback.rs`) accepts gets no "Not secure": `localhost`, `*.localhost`, all of `127.0.0.0/8` and `[::1]`. Private LAN ranges and `0.0.0.0` keep the label, because they are the phishing case it was written for. The cookie copy leaves out the same hosts by the same function, so the two cannot disagree. A loopback title also names the last part of the path after the origin: `127.0.0.1:8765 - poster.png`. That part loses control, bidi and line-separator characters, its spaces are collapsed, and it is cut at 80 characters. Every other origin stays alone, because a path like `/accounts.google.com` would read as a second host.

**The popup has the pane's rules.** It gets the same start script, permissions and downloads, and it may go only to http and https. It has its own zoom and reload: F5 and Ctrl+R are in `popup_shortcut_for_input`, and Ctrl with the wheel is the browser's own. A dialog of a popup's page shows a box on Windows. On Linux it is answered no by itself.

**HTML chrome was rejected.** It would be a second page to build and test for a window that is open for fifteen seconds.

**A popup is in no registry,** so the `kangentic_browser_*` tools cannot see it. An agent should not be able to drive a live sign-in window.

Tests: the recorded stories in `crates/main/startup/src/windows/popup.rs`, and `pane_check basics` with a real page.

0.74.0 also had to give a popup the same `sandbox` as its opener. Measured on Electron 45.0.0 (2026-10-22), a popup with another value got a process of its own and no `window.opener`. The app's popup is made from the opener's request, so there is no such setting to keep equal.

## 12. Popup cookie jar

The popup lives in the jar of the pane that opened it. This is not only about cookies. A popup in another jar is in another browsing context group, which cuts `window.opener` and the `postMessage` that almost every OAuth flow answers with, and breaks the `popup.closed` check that tells the opener the user gave up. In the app the browser makes the popup from the opener's own request (`PopupRequest::open`), so jar and opener come with it. The page of a pane that asks may be closed or moved before the window exists, and the popup is then dropped.

A popup may open one more popup under the same rules, so a chain of identity providers stays in the jar and is not sent to the system's browser. A pane has at most four popups (`MAX_LIVE_POPUPS_PER_PANE`), as a guard against a runaway page. They are counted when they are GRANTED, not when their window exists, because a burst of `window.open` calls would pass a count of windows every time. The popups of a pane close with it.

## 13. File downloads

Allowed, and saved without a question to the user's Downloads folder, with ` (1)` and so on before the extension when the name is taken. Chrome does the same by default. A refusal would protect nothing: the agent that drives the pane can already write files through its own tools, so only the person would lose. A save dialog would block a pane an agent drives.

`crates/main/browser/sessions/src/pane/downloads.rs` picks the path. The window that hosted the page when the download began shows its progress on the taskbar button and gets `browser:downloadDone` at the end, which shows a toast that names the file. A click on the toast shows the file in its folder. A page that closes with a download running is hidden until the file is there, because the browser says nothing about the end of a download whose page is gone.

One thing differs from 0.74.0. On a computer without a Downloads folder a download is refused, where 0.74.0 let the browser ask where to save. A download in a popup shows no progress on the popup's taskbar button.

## 14. Permissions on the popup

A popup asks the same rule as its pane: `is_embedded_browser_permission_allowed` in `crates/main/startup/src/windows/permissions.rs`, through `GuestPolicy` (`crates/main/browser/sessions/src/pane/guest_policy.rs`). It allows one permission, `clipboard-sanitized-write`. That one needs a press, cannot read the clipboard, and is what every browser allows without asking. Refusing it would break `navigator.clipboard.writeText` in the user's own dev server. Camera, microphone, geolocation, notifications, MIDI, serial, HID and USB all stay refused.

A page that only asks about a permission reads another word than in 0.74.0: `navigator.permissions.query` says "prompt" where 0.74.0 said "denied". The request itself is refused in both.

## 15. Google federated sign-in stays blocked

Google answers `Error 403: disallowed_useragent` to OAuth in any browser that is embedded in an app, and a popup of the app is one by that definition. So the popup work was never expected to make "Log in with Google" complete inside the pane. What it changes is the failure: a window with Google's own error in place of a dead button, and every provider without that rule works.

When a popup lands on a provider's OAuth error address, the app asks in a message box over that popup whether to open the sign-in page in the default browser. The text is honest about its limit: signing in there does not sign the pane in, so the pane's own answer is another sign-in method of that site. The detector (`crates/main/browser/sessions/src/pane/sign_in_refusal.rs`) reads the address, and the reason stands only in the page. So it means "the provider reported an error", and the text of the box says no more than that.

**Correction (2026-08-26, verified again by hand).** The title is too broad. FIRST-PARTY sign-in, navigating the pane to `accounts.google.com` and signing in, COMPLETES and gives a full session: the `SID` / `__Secure-1PSID` / `LSID` / `__Host-GAPS` / `ACCOUNT_CHOOSER` cookies were there afterwards, and Gmail showed the account. What Google refuses is the OAuth POPUP of another site's "Sign in with Google" button. The decision holds for that popup, and first-party sign-in is what decision 33 carries across tasks. The refusal's own address has never been captured from a live bounce (the `Unverified` row in [Limitations and future work](browser-pane.md#limitations-and-future-work)).

**Correction (2026-09-22).** This decision first refused to take the Electron token out of the user agent of 0.74.0. Decision 41 reversed that. The detector and its message box stay.

## 16. An agent never moves the user's keyboard focus

Measured on 0.74.0 (Electron 41) with a terminal focused, one click of an agent moved the keyboard into the page, so the rest of what the user was typing went there. `kangentic_browser_open_pane` also opened a task window whose new terminal then took the focus. Both are closed, and the shape is in `.claude/rules/agent-driven-focus.md`.

In the app the click does not take the keyboard. The page is a window beside the app's page, and the keyboard stays with the app through an agent's clicks and keys. When a drive begins while the page has the keyboard, because the user clicked into it before, `PaneDriver::with_guest` first gives it back to where the user typed last (`give_keyboard_back`). Focus emulation (`Emulation.setFocusEmulationEnabled`) makes the page BEHAVE focused meanwhile, so a page that reacts to a blur still works under automation.

The pane also hears each drive over `browser:agentInput`, and restores the user's element only AFTER the drive ends. 0.74.0 tried to restore it DURING a drive and that broke the running tool, because the page's own field lost the focus and the characters of `type` landed nowhere.

**Correction (2026-11-07).** A window that an agent opened used to carry a mark that denied arrival focus to every terminal. The mark came out with decision 44, because an agent no longer opens a window. The rest stands.

## 17. The user can keep typing while an agent drives

Giving the focus back after a drive leaves tens to hundreds of milliseconds in which the page holds it, and a user in the middle of a sentence would watch their text flow into a web form. In the app there is no such gap: the keyboard stays with the app, so what the user types lands where they were typing. That was checked with real keys: every letter typed after a drive began landed in the app, and the agent's own in the page (`pane_check basics`).

If the page had the keyboard when the drive began, keys that the browser tells the app about, such as Escape and the arrows, do not reach the page. `GuestRules::takes_key` (`crates/main/startup/src/windows/guest.rs`) encodes them for the terminal (`crates/main/browser/sessions/src/pane/terminal_keys.rs`) and DROPS what has no safe form.

The pane also takes no click of the user while its drive mark shows. On Windows the pane's window is turned off for that time (`crates/main/browser/chromium/src/app_side/window/win32.rs`). On Linux the pane's window gets an empty shape for input (`crates/main/browser/chromium/src/app_side/window/x11.rs`), and on macOS the pane's view answers that a click hits nothing of it (`crates/main/browser/chromium/src/in_app/mac/views.rs`). An agent's clicks go to Chromium without the window, so they still arrive. Nobody has tried it on a Mac.

0.74.0 reached the same end another way. Its page did take the keyboard, and it caught every key in the page. That worked because `Input.dispatchKeyEvent` fires no `before-input-event` while a real key does: zero events in a drive of about 3400 dispatched keys, measured again on Electron 45.0.0 (2026-10-22, Windows).

## 18. Selector-less `type` / `keypress` are a known limitation, not a bug to fix with focus management

**In the app a key with no selector reaches the page.** The app's browser gives a key of the driver to the page it was sent to, wherever the keyboard is, and never to the app. That is a difference from 0.74.0 on purpose. A selector is still the better call, because it also says which element of the page gets the key.

The driver keeps the check that 0.74.0 needed, `keyboard_focus_is_in_host` (`crates/main/browser/cdp/src/keyboard_focus.rs`), and refuses a key with `pane-not-focused` when it says yes. A pane of the app always answers that the focus is not in the window around it, so no tool gives that refusal today.

**Why the check exists.** On 0.74.0 Chromium gave keyboard input to whatever had the focus in the whole window. An agent sent `keypress Escape` to close a dialog while the user's terminal had the focus, and each press interrupted the agent that sent it (task #720, 2026-09-24). An unfocused key was not dropped, it was misdelivered: in one run `kangentic_browser_keypress` answered `ok: true` 278 times and delivered ONE keydown to the page. Taking the focus for the agent was built, measured and taken out again: it put the agent's own text into the user's terminal at 28, then 95, then 207 characters as mitigations were added.

**How text is typed.** The same task found that `type` did not submit a plain form. The text now rides on the keyDown, as Chromium's own keyboard and Puppeteer deliver a keystroke, and a newline is Enter carrying `\r`. So `{selector, text: "query\n"}` searches and submits in one call, a field that cancels a letter's keydown does not get the letter, and `keypress Enter` submits a form. `crates/main/browser/cdp/src/input.rs` does this, and `crates/main/browser/cdp/tests/driver/main.rs` pins it.

## 19. An agent drive is shown, not hidden

A person has to see that an agent is at work in the page. While a drive is open the Browser pane has an accent ring, and a label over the page reads "Agent is driving", or "Agent is" with the reason the agent gave. The state is in `crates/renderer/stores/app/src/agent_drive.rs`, keyed by session, and the pane finds its session from the page the signal names.

The page's window lies over the app's page, so the ring and the label show through holes in it (`crates/renderer/components/browser/src/page_cover.rs`). On Windows the page itself is tinted grey as well. On Linux it is not, because X11 has no see-through window inside a window.

On 0.74.0 the focus did move into the page for the length of a drive, and three attempts to hide that each put keystrokes on the wrong side. Showing the drive was the answer to that. The app keeps the display, though the keyboard no longer moves (decision 16).

## 20. The pane hears about a BURST, not each tool call

`AgentInputSignal::end` (`crates/main/browser/sessions/src/drive/agent_input.rs`) waits 400 ms before it says that a drive is over, and a call that comes in that time cancels it. Saying so after every call made the pane of 0.74.0 hand the focus back between each two of them: 810 `focusin` events on the terminal in one drive, against 11 with the wait. In the app it keeps the ring and the label from flickering, and a key that arrives in the quiet tail still counts as the user's.

## 21. Text can reach the pane's note input without a keyboard

The note ("What should the agent do with this?") was the one place in this workflow that needed a keyboard. Dictation could only write into a TERMINAL. `crates/renderer/utils/board/src/dictation/text_target.rs` puts text into any field of the app.

**Any focused text field is a target,** anywhere in the app: a new task's title, a search box, a rename field. It first shipped as a mark on each field. That is easier to reason about and wrong in practice, because every new field silently did nothing until somebody marked it, and no user can predict where dictation works. So the exceptions follow from the field: a `type` that holds no prose (`password` above all), disabled, read-only, and `data-no-text-target` on the field or anything around it.

**The exception that matters most is the terminal's own hidden textarea** (`xterm-helper-textarea`). It is a real textarea, so the rule would accept it. A terminal gets its text as bytes, and words written into the hidden node vanish with the next key. That would silently break the one path that already worked.

A write sets the field's value and sends an `input` event, so the screen hears it as it hears typing.

**A field wins over every window** when dictation looks for its target, because focus in a field says best what the person means. Release honors the auto-submit setting by pressing Enter on the field, which is Send in the note.

**Auto-submit depends on what is around the field.** Enter in a form with several fields commits them ALL, so dictating a title into the New Task dialog would create the task with the rest still empty. `may_auto_submit` refuses when the form around the field has more than one text input. The words still land. The chip reads the decision (`will_submit`) and not the setting, so its "Release to send" never promises what will not happen.

Fields inside the PAGE were ruled out here. Decision 24 has them.

## 22. A push-to-talk guard is scoped to the PTY it protects, and is never silent

An auto-submit pastes into a terminal, and bytes that arrive in the middle of a paste would split it. So dictation refuses a press aimed at a terminal whose paste is still landing.

That guard was one flag for the whole app at first, and wrong in both directions. A paste into one terminal also refused another terminal, the note, any field and a page, none of which can write to that terminal. And it said nothing, although the wait is not short: `crates/main/pty/lifecycle/src/terminal_submit.rs` waits for the agent to settle, which was seen to take 2.1 seconds under load. A silent refusal of some seconds everywhere is the same as a broken button, and was reported as one.

It is now a set of session ids, checked after the target is known. A refused press shows a chip that names the reason (`DictationBusyReason`) and goes by itself. The general form: a guard names the resource it protects, and a refusal a person can cause has to be visible.

## 23. The dictation chip anchors to the target, not to the window

It used to sit in the middle of the focused WINDOW. In a split task window that is the divider: measured on a real one, the window went from 538 to 2022, the terminal from 539 to 1280 and the Browser pane from 1281 to 2021. The chip lay over the seam whichever side was dictated into, and over the pane's own controls. It now anchors to where the words land (`crates/renderer/utils/board/src/dictation/dictation_anchor.rs`).

**A field is its own anchor. A terminal's anchor is its PANE, not its caret.** The caret was tried first, through the terminal's hidden textarea, which sits on the cursor so that an input method composes in the right place. That holds only while the cursor is SHOWN. An agent hides it, and the textarea then parked somewhere else and jumped onto the caret when input came: the chip slid 468px up the screen on every utterance. The band at the pane's bottom is stable and lands where the caret would have been, because an agent keeps its input box there.

**How wide the band is was measured.** On a live Claude the bottom FIVE rows are the input box, so `TERMINAL_INPUT_RESERVE_PX` clears 85px. It is an approximation either way, because the box grows with a long draft.

The lesson is worth more than the fix: an element that is placed for somebody ELSE's purpose stops being where you want it exactly when their need ends.

The chip goes below its anchor, and above when there is no room, which is the common case. It is kept inside the PANE (`data-anchor-bounds`), not inside the field: a field narrower than the chip leaves it overhanging into the neighbour. `terminal_anchor_registry.rs` says which element draws a session.

## 24. Guest-page fields ARE reachable, and the first estimate that said otherwise was wrong

Dictation into a field of the page was first left out, on the reasoning that it needed a slow question to the page at each press and a second way to drive it beside the agent's. Both were wrong. The app can run a script in the page without the agent's driver, its queue or its signal, so nothing flashes "Agent is driving" on the user's own dictation. On 0.74.0 it took 1 ms to read the focused field and 2 ms to write into it.

`crates/renderer/utils/board/src/dictation/guest_text_target.rs` has the two scripts, `guest_probe.js` and `guest_write.js`. They run inside somebody else's page, so they stay JavaScript, and they are tiny: read some facts, or write one exact text. Every DECISION stays in the app, where a test can reach it. The app's page asks the core, and the core runs the script in the pane.

A password field refuses, and the chip says so beside the field. **Dictation never SUBMITS in a page, it only fills.** An earlier version used the rule of decision 21 on the page's own form. That rule is a guess about a page we do not control: a box that says "type DELETE to confirm" is one field. Pressing Enter yourself costs one key.

**Limit:** the scripts run in the page's TOP frame, so a field in a frame of another site cannot be reached.

## 25. A guest consumes the mouse outright, so main forwards the back/forward buttons

Dictation and going back both live on `Mouse:Back`, and both were dead while the mouse was over the page. Measured with a real mouse, one press gave 31 events in the page and ZERO in the app around it.

The browsers of the app tell nothing about a mouse button. So a script in a world of its own tells the core, which the page can neither see nor call (`crates/main/browser/sessions/src/pane/side_buttons.rs`). Only a real press counts, so no page can start a dictation. The browser gives a new document the function to tell with only while an agent's driver is connected, so the core gives it to each document as it comes, a frame without an address included. `document.open()` takes every listener off a document, so the core runs the script there once more. It tells down and up apart, which is what makes push-to-HOLD possible. A button that is held counts as released when the pointer leaves the page, or the microphone would stay open.

The core passes the press on over `browser:guestMouseButton` with its OWN time, because the page's clock runs late while a press starts the microphone (a timer of 80 ms took 414 on 0.74.0), and a tap would then count as a hold. It goes to the window that HOSTS the pane. Both buttons are always sent, and the page reads the user's binding (`push_to_talk_mouse_buttons`), so a rebound push-to-talk leaves them to navigation.

Navigation lives in `use_browser_mouse_navigation.rs`, in every window, whether dictation is on or off, and finds the pane by the page the press names.

Two limits. In a frame of another site the buttons do nothing, because the script is not in such a frame. And a held button is released when the page under it goes to another one, where 0.74.0 went on recording until the person let go. The new page does not know that a button is down.

## 26. Concurrent drivers are serialized per GUEST, not per pane or per caller

Three subagents drove one pane at once. Their navigations, clicks and screenshots interleaved, each believed that it was alone, and nothing logged it. A queue for each caller cannot work: subagents take over the parent's MCP settings, so all of them present the parent's session.

So the queue belongs to what is fought over, the page (`crates/main/browser/sessions/src/drive/drive_queue.rs`). `PaneDriver::with_guest` takes a turn after it has found the page, so the signal, the work and the end of the signal all run inside it, and a call that waits announces nothing. A call waits at most 30 s for its turn and then answers `pane-busy`.

A queue makes one stuck call everybody's problem, so the long ones have a limit. `wait` takes a turn for each look and not for its whole time, which is 45 s at most. `navigate` ends after 20 s (`NAVIGATE_TIMEOUT`), and `eval` after 20 s. Only `eval` runs a script the caller wrote, such as one that never ends. The app also gives every command to the browser two minutes (`COMMAND_LIMIT` in `pane_page.rs`), which 0.74.0 did not: a page that hangs or has crashed never answers.

What no queue solves: worker A can still navigate away from the page that worker B is checking.

The case is played by `scripts/rigs/browser-contention/` against 0.74.0, with three callers on ONE session: without the queue 40 of 120 keystrokes arrived, and with it all 120. Look WHICH way it fails. Input is LOST, not mixed, so a check that only looks for mixed text passes without the queue. In the app `crates/main/browser/sessions/tests/sessions/turns.rs` holds the order.

Also measured on 0.74.0 (Electron 45.1.0, Windows): a screenshot of a minimized, hidden or covered window hung for its 5 s, and the page's other commands answered meanwhile. The app draws its pages differently, and a pane that is hidden or covered gives its picture in 26 to 34 ms.

## 27. A subagent gets its own offscreen LANE, and a lane is not a pane

(SUPERSEDED by decision 39: the `isolated` argument is gone and a task has one surface. How a hidden page is registered and how long it lives still holds.)

One pane for each task is assumed by the registry, by the store's list of open panes and by who owns a task's window, and all three mean the window a person sees. A lane has no pane on the screen, so it registers in the SAME registry under a `lane_` handle, and the driver needs no change for it. `resolve_target` ranks by kind, so a call that names nothing always finds the same page.

In the app a lane is a hidden pane in the main window (`HiddenInMain` in `crates/main/browser/window-panes/src/outside.rs`), in the task's own cookie jar, so it has the user's sign-ins. It ends with that window. 0.74.0 used an offscreen `BrowserWindow`, because there a visible window that the user covered stopped drawing.

Routing by who asks was rejected. It worked for Claude only and rested on a promise its hooks do not make. Lanes were cooperative and could not be enforced, for the reason in decision 26.

## 28. LANE_FRAME_RATE is 10, and that number was measured

A lane of 0.74.0 copied a whole picture for every frame, so its rate was held down. The first value was 2 and was wrong. A scroll took 100 ms to land without a limit, 100 ms at 10 frames a second and 300 ms at 2. At 2 an agent that scrolled and took a screenshot got the page BEFORE the scroll, a silently wrong answer, which is worse than a slow one. So `LANE_FRAME_RATE` was 10.

The app has no such number. A hidden page is a hidden pane, which copies no pictures, and the browser sets its rate. The other lesson stays: check that the PAGE received an input, never only that the command answered.

## 29. An agent's browser survives the user closing the task window

A page ends with its pane, so a subagent in the middle of a check lost its browser the moment the user went elsewhere, and reported "agent disconnected". Closing a window says something about the user's layout and nothing about the agent's work. So a page an agent controls goes on as a lane, hidden and without a reload (`crates/main/browser/sessions/src/lanes/lane_handoff.rs`). A page that only the person used ends with its pane, also while the task's agent runs. So does one they took back with a press or a key (decision 47). That is the price of not giving a person's page to an agent who never asked for it, and the agent opens it again when it needs it. Only for a page that cannot be kept, such as one that crashed, a new lane opens at the same address, which is what 0.74.0 did each time.

Only a page that went away without anybody meaning it is replaced. Not replaced are a page the registry just dropped as dead, one the agent closed itself, the user's own Close browser (`user-closed`, decision 37), a page that closed itself (`page-closed`, decision 49, because loading its address again can rebuild a form it already sent) and one closed for being idle (decision 57). The lane has a NEW `lane_` handle, and the old `pane_` handle answers `surface-gone` and names it (decision 34).

A lane lives as long as the SESSION that owns it, never as long as a subagent, because most agents do not say when a subagent ends. It also ends when the task's work ends (Done, To Do, the Backlog, a delete), when nobody used it for 30 minutes (decision 57), and with the app's main window. An end that comes while the lane is still opening stops the opening, because the copy of the sign-ins comes before the page and takes a moment (`LaneManager::destroy_all`).

Two of these ends were written first and never called. A cleanup with no caller is no cleanup, and the idle limit would have closed ACTIVE lanes without the call that marks a use. On 0.74.0 a lane that outlived the main window also kept the whole app running unseen, which crashed a second launch.

## 30. The dev-port ledger answers a question; it does not assign

An earlier version leased a port for each task when its worktree was made, and opened the task's pane on it. Both halves were wrong. A port the app chose is a number the user never configured. The first default, 4200, is Angular's, and a pane opened onto a developer's own running dashboard. A real project has its own ports, often several, in `angular.json`, a vite config or a compose file. So nothing is reserved up front. `kangentic_reserve_dev_ports` answers "give me N ports nothing else is using", `kangentic_check_dev_ports` says what a task holds and what listens, and the pane defaults to nothing.

The ledger does the one thing a project's own config cannot: it sees across all tasks and projects at once, so two agents that start a server in the same moment do not pick the same number. The table is in the global database for that reason, so it is one ledger for each data folder and not for the computer. It is keyed by the task and not by the worktree's path, which a move to Done removes, and one task can hold several ports, such as an API and a frontend.

A lease is only advice. The word of a probe that opens the port is what counts, and that is what stops a port another program holds from being handed out. Ports come from 7300 to 7499 unless the settings say otherwise, which misses the default of every common framework. A lease ends when its task or project is deleted, and nothing takes one back before that (`crates/main/dev-ports/src/lib.rs`).

## 31. A build-error overlay is reported as an ERROR, not screenshotted

`kangentic_browser_screenshot` used to return a picture of a dev server's full-screen error. The agent then spends a turn working out that the red rectangle is not the app. When several agents share one dev server, the one that reads it is usually not the one who broke the build.

`crates/main/browser/sessions/src/drive/dev_server_error.rs` looks in the same turn as the capture, so the two cannot disagree about what was on screen. It looks for the overlay's own ELEMENT and not its text, because Vite draws `<vite-error-overlay>` with a shadow root whose message never reaches the page's text. It knows Vite's overlay and Next's `nextjs-portal`, and nothing generic. No overlay it knows means "no error found", never "the page is fine". A missed overlay costs what it cost before, and a false one would break a working tool. The `dev-server-error` answer names the file when the overlay does, and says that the error may belong to another agent.

## 32. Jars are keyed by TASK IDENTITY, which fixes the intra-task logout and makes the orphan sweep a name-parse

The jar was first keyed by the worktree's PATH, so any change of the path (a move, a rename, a round trip through Done) dropped the jar and logged the user out. Keyed as `persist:kng-<projectId>-<taskId>`, with one `kng-<projectId>-identity` for the project, the jar follows the TASK.

The names also say whose jar it is. A deleted task or project leaves a jar behind with live session cookies in it, which "Clear browser data" no longer reaches. So `sweep_orphaned_jars` (`crates/main/browser/sessions/src/cookies/jar_sweep.rs`) runs at the start of the app and deletes every jar whose PROJECT is not in the project list or whose TASK is not in the project's database, read through a connection of its own that changes nothing. The old jars keyed by a path go too.

It ABSTAINS when in doubt. A project list that cannot be read ends the whole sweep, and tasks that cannot be read keep that project's jars. A jar younger than 10 minutes stays, so the sweep does not race a pane that just made one. Nothing runs when a worktree is removed, because the jar has to SURVIVE a round trip through Done. The delete of a task is the right moment, and the next start covers it.

On Windows and Linux the browser that draws the app holds a jar's folder for as long as it runs. So a delete empties the jar and notes its name, and the folder goes at the next start (`crates/main/browser/chromium/src/app_side/deleted.rs`).

## 33. A project's IdP login is shared across its tasks; the dev app stays isolated

Decision 1 keeps two dev servers from overwriting each other's `localhost` session. The same wall made the user sign in to Google, or any other identity provider, once per task. So the sharing goes by the cookie's DOMAIN. Cookies of all other hosts are shared in the project through an identity jar (`persist:kng-<projectId>-identity`). Loopback cookies (`localhost`, `*.localhost`, `[::1]`, and since 2026-11-07 all of `127.0.0.0/8`) are never copied in either direction. `is_local_cookie_domain` in `crates/main/browser/sessions/src/cookies.rs` is the one place that decides it.

**In.** Before a pane or a lane loads its first page, the identity jar's cookies are copied into the task's jar, so a task opens signed in to whatever the project last signed in to. **Out.** `crates/main/browser/sessions/src/cookies/jar_seeder.rs` looks at an open page's jar after each load and every two seconds, and copies what is new to the identity jar, so a sign-in in one task reaches the others and survives a restart. A sign-in is lost to the others only when the app quits within those two seconds.

A cookie with no end lasts as long as the app in 0.74.0. Here the browser drops it soon after the jar's last page closes. So
`crates/main/browser/sessions/src/cookies/pane_jars.rs` keeps those it last saw in memory and puts them back when the jar opens again. One that the browser does not take back stays remembered, and the jar's next page tries again.

It only ADDS. A sign-out is not passed on, and Clear browser data is the way to wipe all jars. So Google's constant change of tokens arrives as new values and removes nothing.

This was shipped on one result of 0.74.0's line of versions (2026-08-26): signing in to a real Google account in one pane, copying its 25 cookies into a second task's jar and loading `myaccount.google.com` there came up SIGNED IN with no question. A build for developers can list and copy jars for that test (`crates/devtools/main/src/cookie_jars.rs`).

**Accepted cost.** A new task's pane holds the project's sign-in cookies from the start, so an agent that drives it can act with the user's Google session.

**Limit.** Two DIFFERENT Google accounts in one project at the same time are not supported. The copy adds and never evicts, so a jar can hold cookies of both, and Google may ask "verify it's you". Clear browser data is the way out. Logins on `localhost` are never copied, so two tasks on different accounts of a dev app always work. A sign-in does not show in a page that is already open until it loads again.

## 34. A surface handle names one tab for its lifetime, and a task-bound caller never resolves to another task's pane

It was reported as "the app keeps logging me out". An agent that checked a signed-in app saw the same `sessionId` land in another tab between two `navigate` calls, with `sessionStorage` gone. The log named three causes. (1) Pages were keyed by the task's AGENT SESSION, so each new page of the visible pane took over the same key. One session's key was bound to nine pages in a row. (2) Each close and reopen of the task's window cost TWO fresh pages, the lane and the new pane. (3) A caller whose own task had no pane fell through to "the single pane in the project", so one task's agent sent another task's signed-in app to a login page.

What was decided, and where it is (`crates/main/browser/sessions/src/registry.rs` and `targets.rs`):

- A handle is made for each PAGE (`pane_<8hex>` or `lane_<8hex>`) and stays with it for its whole life. A session that starts over keeps the handle, and a new page gets a new one.
- Handles that are gone are remembered, the last 64. A stale one answers `surface-gone` with the reason, how long ago, what did not carry over, and the task's page now. A value that never was a handle answers `no-pane-open` with the same hint.
- A caller with a task gets ITS OWN task's page by default, the visible pane before a lane, and is refused when there is none. It never borrows another task's.
- `open_pane` counts only a visible pane as "already open", and `close_pane` marks what it closes as meant, so no lane replaces it.

The log has a `[browser-drive]` line for each call, with the caller, the pane and the page's number.

## 35. A closed task window PARKS its Browser pane while the agent is live

Cause (2) of decision 34 was the original complaint, and a lane could not fix it: the lane is a fresh page, and so is the reopened pane. So when the user closes a task window whose agent runs and whose pane has a page, the window stays, hidden and inert. It drops its terminal and leaves the order, the focus, the tiling and the saved layout. Opening the task shows it again with the same page, the same handle, `sessionStorage` and all.

`should_park_task_detail_window_on_close` in `crates/renderer/window-manager/src/bridge/window_parking.rs` decides, and a reaper beside it drops a parked window the moment its pane closes, its page goes or its session ends. **A page has to be there.** "The pane is open" says only that the user pressed the button. A pane with no address, or one that moved to its own window, would otherwise leave a window hidden for nothing. A window that is parked or kept for another project counts as absent for everything the user does with windows. Before that, a window dragged to the side docked INTO the invisible one and came out tiled beside nothing.

The lane of decision 29 stays for a page that really goes. It asks whether the agent runs AND is not being ended, because a stop drops the parked window a moment before the agent is gone.

## 36. Hiding the pane with the Browser pill HOLDS it while the agent is live

The same loss, one level down: the button, its shortcut, or opening Changes over the pane took the pane down and ended the page. So hiding the pane now keeps it, out of sight, at the place it would show at, while the terminal takes the whole row. Changes and the description do not use that place, so opening them does not build the pane again. The page's window is out of sight and the page goes on.

A hold is not a close. The agent's `close_pane` and a start from saved state DISCARD the pane, so an agent that asks for its tab to go gets that. A held pane counts as open for parking and for a project switch, and the reaper releases the holds of a session that ended, so a pane hidden under one session does not come back under the next.

The cost is what an open pane costs, for as long as the session runs or until the 30 idle minutes of decision 57. On 0.74.0 that was one renderer process of about 121 MB for a small page, and 30 rounds of parking left the number of processes where it began. So the weight grows with the number of agents that opened a pane, not with time.

**Amended 2026-12-23.** The reaper's release is for a task's key only. A Command Terminal's pane is held under its owner key (decision 43), which names no task, so the release ended each such hold at once: an own-work `open_pane` from a Command Terminal timed out 3 times of 3. `sweep_hidden_panes` skips those keys. That hold ends when the pane is shown or closed, and the core closes it when the terminal ends. Asking whether the slot has a live terminal was rejected, because a restart leaves the slot empty for a moment.

## 37. Close browser is the user's discard, and Hide never is

Holding and parking made a kept page a cost with no way for the user to end it. The Command Terminal has the right two verbs (hiding keeps, Stop destroys), so the browser copies them: the Browser button hides and shows, and **Close browser** ends the page.

*The control.* A labelled, red-tinted button at the FRONT of the navigation bar, behind its own divider. Three choices, each made against another one on a live preview:

- PLACE, by what a slip costs. Beside Send it read as a slip away from Send, and the far end sits beside pop-out, which is used a lot. The front is used little once people go back with the mouse, so a slip lands on something cheap.
- LOOK, by being found. As an icon alone in a row of three grey ones it read as a fourth navigation button. The tint says that it matters before the word is read.
- LABEL, by its object. The pane has three things to "stop": the agent, the page load and the browser. "Stop" or "Close" alone leaves that to a guess. The icon does NOT change to a working mark while an agent drives, because that reads as "cancel this". The task menu has the same words whenever there is a page. There is no question before it, like Stop terminal.

*The sequence* (`crates/renderer/components/browser/src/close_browser.rs`): the core hears FIRST and retires the handle as `user-closed`, so no lane keeps the page behind the user's back. Then the pane goes and the page with it. The saved address stays, so the next show opens the same page fresh. Amended 2026-12-23: for a Command Terminal's pane the core tells every window to close it, because the main window and the panel's own window each keep that state.

*The indicators.* The card has a green globe at the far right of its title row while a page runs. At 12px a dot on it was a smudge, a pulsing globe moved on every card for a fact that is steady, and beside the activity mark it competed with the ring's green.

**Correction (2026-12-22, #1518).** The button's badge says whether an agent drives: a pulsing green Play while something works, and a still green clock when a page is on and nothing does. The Artifacts button follows the same rule with an amber clock. A stopped page has a red X (decision 48). "Driving" is the whole run (`use_agent_drive_veil.rs`) and not one call, because a call takes about 0.7 s with gaps of 1 to 4.4 s. A hidden page that an agent drives counts too. The card's globe is unchanged.

*The agent's view.* `list_panes` and `open_pane` say `visibility` (showing, hidden, parked or offscreen), which the page of the app tells the core. After a user's close the handle answers `surface-gone: the user closed the browser`, and `open_pane` may open a page again, in a parked window (decision 44).

## 38. An agent chooses its viewport, and the mechanism follows the surface

A pane is as wide as the split leaves it, 740px in the case that started this. That is below every desktop breakpoint, so an agent that checked a responsive layout measured the mobile one and reported it as the desktop one. `kangentic_browser_set_viewport` picks one of three mechanisms (`Viewports::mechanism` in `crates/main/browser/sessions/src/drive/viewport.rs`), because two of the three are silently wrong for a given page. A LANE and a pane in its OWN window get another real size. A DOCKED pane gets `Emulation.setDeviceMetricsOverride`, because its size is the user's.

*What was measured on 0.74.0's line of versions, and decides the design:*

- An override does change the page's layout and its media queries (1920x1080 in a 740px pane).
- A screenshot of a pane holds no more pixels than the pane. Asking for more gives the page TILED in a grid, at the size asked for. The first version of this note trusted the size and never looked at the pixels.
- **`scale` is never sent.** With it, a click on the middle of an element landed on `<html>` and still reported success. The fit is done with the zoom, which clicks survive.
- A page lays itself out at the override divided by its zoom, so the tool multiplies the override by the zoom.
- A window with a frame ignores a first resize or gives less than asked, so the tool measures and corrects, three times at most.
- A lane keeps the display's own scale, so a page's `devicePixelRatio` does not change when it moves between a pane and a lane.

*Screenshots* follow from the second point. `crates/main/browser/cdp/src/capture_bounds.rs` plans each one so that it never asks for more than the pane's size times the display's scale, and shrinks the picture where it has to. The recorded size of a pane can be behind the real one, which came back three times as a refused or tiled picture. So the bound is lowered to what the page itself reports. Under an override the page cannot know, and the pane's box is read when the picture is taken, for at most 250 ms. A capture also waits until the page has the zoom that was set, for at most 800 ms. A picture that is still too large is refused and never handed out tiled.

*Honesty.* Each path ends by measuring the page's own `innerWidth` and `innerHeight` and reports that, never the request. `exact: false` says that the page got something else. Echoing the request would give the agent a measurement at a width the page never had.

*Who cleans up.* An override survives a navigation on purpose. When the agent's session ends, `Viewports::release_for_session` takes off what that session set, because the pane is the user's and lives on. The owner is noted when the size is set. The user's own way out is a chip in the pane's toolbar with the measured size and a reset.

*The drive cue is on the page.* The first one dimmed the TERMINAL and put a label in the pane's toolbar, which shifted the address bar each time. Both were at the wrong half of the split, because the terminal is what still takes the user's typing. Now the terminal is untouched, and the pane has a tint, a breathing ring and a label over the page. An agent works in calls of 253 to 929 ms with 1 to 4.4 s of thinking between them, so one mark for each call would flash. The mark opens with the first call and closes 5 s after the last (`AGENT_DRIVE_VEIL_LINK_MS`). When the user stops the agent it goes at once, because the pane takes no click while it shows.

*Popping out moves the page and is not a viewport control.* `kangentic_browser_pop_out` and `_dock` use the same window as the user's button, with two differences: it takes no focus, and the size an agent gives it is not saved as the user's. The page moves as it is and keeps its handle (decision 7). When it had to load again, `note` says so and the answer has the new handle.

*A width alone fills the pane (task #1131).* An omitted height used to keep the last one, and the fit follows the tighter side: 1900x200 in a 740x749 pane showed a strip of 78px. On a docked pane an omitted height is now the pane's height divided by the zoom the width gets, whatever an earlier call asked for. The answer carries `paneHeightFill`, and a note when an explicit height fills less than half of the pane.

## 39. A task has exactly ONE browser surface, and an agent cannot ask for a second

Decision 27 gave a caller a lane of its own on request, four per task at most. That came out. The user closed the Browser pane, asked the agent again, and it did a whole round of checks with no browser anywhere on the screen. Nothing in the app could say so. A lane could not be seen or closed, and it held the project's sign-in cookies.

*The parallel work it bought was not real.* Calls on one page take turns anyway (decision 26). One visible page with a queue is slower in a case that hardly occurs, and a person can follow it in every case.

*What a surface IS now.* One per task, in one of two forms: the visible pane, or OFFSCREEN when no pane can open because the caller's project is not the one that is open. Without the second form every call would answer `no-pane-open`, whose hint says to call `open_pane`, which would refuse. `LaneManager::open` refuses a second page for a task (`surface-exists`), so the rule does not rest on its callers.

*Three things make the offscreen form honest.* The core pushes the set of tasks that have one (`browser:offscreenSurfaces`, the whole set each time), so the globe and the button show it like a pane. "Close browser" in the task menu ends it. And opening the pane takes it back: the pane's page registers, and the offscreen one closes. The pane then opens at the address the offscreen page is on at that moment, not at the saved one, which can be many pages behind.

*It is a new page and not a move,* for a page that an agent opened. One that was the user's pane before its window closed comes back as it is (decision 7). Else the page loads again and `sessionStorage` is lost. Cookies and `localStorage` stay, because the jar is the same, and the old handle names the replacement.

*Two gaps.* While an offscreen page is loading, an `open_pane` answers `surface-opening` and says to try again. And this form does not look at the project's `browser.enabled`, so a project that turned the pane off still gets an offscreen page while it is in the background. The pane itself does ask.

*One surface that is not the task's.* A Design agent has a hidden page of its own under its own key (decision 56). No caller can ask for it, so the rule still holds for every caller.

*The three mechanisms of decision 38 stay.* The RULE is one page for each task. An offscreen page can still get a real size and a docked pane cannot.

## 40. Seven tools added after measuring the family against the reference implementations

An agent was asked to scroll 600px and could not (#697). So the tools were compared with [chrome-devtools-mcp](https://github.com/ChromeDevTools/chrome-devtools-mcp) and [playwright-mcp](https://github.com/microsoft/playwright-mcp). Six things that both have were missing, and a seventh was built and had no tool. The family went from 19 to 26.

*JavaScript dialogs were a RISK and not a gap.* A dialog stops the page. An agent that clicked a Delete button on the user's dev app got a pane where every later call waited 30 s and failed, until the user closed the box. Now EVERY dialog of a page is answered at once, with "dismiss" unless told otherwise, and recorded, and `kangentic_browser_handle_dialog` changes that. The answer is ARMED before the click, because a call that came after the dialog could never run. The app answers inside the browser's own event (`crates/main/browser/sessions/src/pane/pane_page.rs`), so no dialog can come before somebody listens.

*Scrolling.* `eval` is off by default and `keypress` moved a line at a time. `kangentic_browser_scroll` sends a real `mouseWheel`. The keys are no substitute: PageDown and the like reach the page WITHOUT the browser's own action, and two of them left `scrollY` at 0.

*`<select>` could not be driven,* because its list is drawn outside the page. `kangentic_browser_select_option` sets the value on the element and fires `input` and `change`. The caller gives a value and no code, so it does not need the `eval` setting.

*`drop_files`* was in the driver already. `hover`, `network` and `history` close ordinary holes. The network list has requests that are still RUNNING, because a dev server that took the connection and went quiet is usually the answer.

*Not adopted.* Both references work mainly from an accessibility tree, and this family stays with CSS selectors. Heap snapshots, extensions, PDF export, video and Lighthouse are not needed to check a dev server.

## 41. The pane drops the `Electron/` token from its user agent

Some web application firewalls take any user agent with an Electron token for a bot. Such a firewall answers a stylesheet with an HTML page, Chromium throws it away (`net::ERR_BLOCKED_BY_ORB`), and the page shows without styles while Chrome shows it right. Measured on 2026-09-22 with curl, changing only the user agent: 0.74.0's default was refused, and the same one without the token got the CSS.

So a pane never sends that token. In the app there is none to drop: the bundled Chromium sends a user agent of its own, for a pane, its popups and a hidden page alike. `crates/main/browser/sessions/src/pane/user_agent.rs` keeps the rule for one that would come with it. Never set a user agent for one page alone: its shared and service workers would still send the other one, and a check for machines refuses a browser with two. `pane_check own` compares the page, its requests and its three kinds of worker.

*This reverses decision 15, which gave three reasons.* No product is misrepresented, because nothing is added. There is no list of tokens to look after. Google's reason against embedded browsers stands, and it is accepted knowingly: a pane that an agent drives looks less like a bot. The detector of a refusal and its message box stay for whatever Google still refuses.

*What else a firewall could look at was left alone.* The line this decision holds is to name no automation runtime, not to pretend to be Chrome. If a firewall blocks the pane again, compare its request headers with Chrome's before changing anything.

## 42. The Agent Browser is the only browser an agent drives, held by a hook and not by wording

An agent in a project whose own `.mcp.json` shipped Playwright MCP drove that server's Chrome for a whole task, with the `kangentic_browser_*` tools in its list. The instructions named only some other browsers, read as if the pane were for checking the running app only, and had no room for stronger wording. And Playwright could write a large page or picture to a file, which the pane's tools could not.

*Three layers, and only one is a guarantee.* The MCP instructions (every agent) and a system prompt (Claude) say the policy. A resumed conversation keeps the prompt it began with, and a subagent never gets it. So a hook before each tool call refuses the tools of other browser servers, for a subagent and a resumed session too, and the agent reads the reason as the tool's answer. The refusal held in every permission mode that was tried, `bypassPermissions` included. `scripts/probe-claude-browser-deny.js` has the measurements, and `crates/main/agent/common/src/agent/hooks/browser_policy_hook.rs` the servers and the text.

*Always refuse, with one switch.* The hook cannot see whether the user named another browser. The Agent Browser switch in the settings is the way out, and the hook reads it at every call, so turning it off frees a running session at once. A session's own browser servers are found by the package they start, whatever the user called them, and by name for the rest. Bash is left alone: a project's own `npx playwright test` drives no browser of the user's.

*Large output is the answer to the gap, not a second browser.* `saveToFile` on `kangentic_browser_screenshot`, `_screenshot_element`, `_query_dom` and `_eval` writes to an ignored `.kangentic/` folder inside the caller's folder, so the agent can read it with no question. It never takes a path from the agent, and a screenshot is still planned to the pane's own pixels.

*The prompt is inline text and no file,* because Claude exits on an option it does not know, and an older one would not know the one for files. See [Browser panes](../../integrations/mcp-server/browser-panes.md#the-only-browser-an-agent-drives).

## 43. A Command Terminal's pane lives outside the panel, and a project's terminals share one jar

A Command Terminal's agent that asked for a browser got `no-caller-task`, because its address named no session. In one case the agent then took the user's Chrome extension, which the instructions forbid. Each Command Terminal now has the pane a task has.

*Where the pane lives.* The panel is taken down on each hide, on a project switch and when it moves to its own window, and a page ends with its pane. A lane for each hide would load the page twice and lose `sessionStorage`. Keeping the whole panel would keep its terminals too. So `CommandTerminalBrowserHost` (`crates/renderer/components/command-bar/src/command_terminal_browser/command_terminal_browser_host.rs`) keeps the pane outside the panel, and the window draws only an empty place for it. The host lays the pane over that place, follows it when it moves, and leaves it out of sight where it last was while no window shows it. The page goes along when the panel moves to its own window (decision 7).

*Who owns it.* The key is `command-terminal::<projectId>::<slot>` (`crates/shared/domain/src/browser/owner.rs`) and not the session, because a restart in place gives the slot another session and the page belongs to the slot. The address of its tools names its session, and `resolve_mcp_caller` finds the slot from it. A call from a terminal reaches only its own page. Before, it took the single open pane of the project.

*Its jar.* One for the project, `persist:kng-<projectId>-terminals`. A task has its own because each worktree runs its own dev server on `localhost` (decision 33). A project's terminals all run in the project's folder and serve one dev server, so a login in one should hold in the others.

## 44. An agent's browser never shows a window, and a capture does not need one

Three tasks each opened an Agent Browser while their windows were closed, and each `kangentic_browser_open_pane` put that task's window on top of the one the user was working in. Two of them had been closed by the user a moment before. This decision keeps the agent's browser and takes away the app's choice to show a task.

*Mechanism.* A task's window can open parked (decision 35), so the pane gets its page with no window on the screen, and a later click of the user shows it with the same page and handle. An `own-work` call on a window the user has open keeps the pane behind the terminal (decision 46). The agent's way never comes near the code that raises a window for a click on a card. No window that an agent opened needs a mark for the terminal's focus any more, so that came out (decision 16). The Command Terminal's panel stays hidden for the same reason.

*Rejected: a lane for every page out of sight.* Taking it back loads the page again and loses `sessionStorage`.

*Captures.* In the app a page is drawn for a capture whether or not anybody sees it. On Windows a pane that was never shown gave its picture in 34 ms, and a covered one in 26 ms, as one that is seen. A picture while the whole window is minimized has not been measured. `crates/main/browser/cdp/src/capture_hold.rs` still marks the time of a capture, and the panes answer it at once because they need no help.

*What bounds a capture* (`crates/main/browser/cdp/src/capture.rs`, `page_read.rs` and `screenshot.rs`):

- Five seconds for the picture. A page that did not answer in time is refused with a reason and a next step.
- **A new document in the middle loses the picture.** When the page goes to another document while a capture waits, that capture never comes. So it is asked for again at each new document, four times at most (`MAX_CAPTURE_RESTARTS`), inside the same five seconds. On 0.74.0 the first form timed out 10 of 10 times, and with the second request 14 of 14 came in 126 to 181 ms.
- **Reading the page before the capture has five seconds of its own** (`PAGE_READ_TIMEOUT`). A page that blocks its own main thread used to hold a call for 13 s with no word on why. It now answers `page-not-answering`.
- The answer names the reason in this order: the page does not answer, the page is still loading, or it kept going to new documents. The first two send the agent to `kangentic_browser_wait`, which limits each look to the time it has left. A call that ran too long says that it had not finished, and does not blame another agent.
- **A page that was still loading is counted, not reported** (`page_loading` of `browser_capture_unavailable`), after the two counts that name the computer. Measured on Electron 45.8.2: a page held by its stylesheet gave no picture in 11 of 11 tries, and drew in 19 to 46 ms once it arrived. It is still reported when a hold was armed and our own window never answered, because no page can stop that.

*History.* On 0.74.0 a capture hung on a covered or minimized window, because Electron's compositor stopped drawing there. The app held the page and the window drawing with overlapping one-pixel captures, which brought it under 200 ms. Reports still came from Windows computers with Intel graphics, from Linux and from one Mac that did not run a background app. None could be reproduced, so 0.74.0 counted a capture that fails under a processor limit below half, or in a background app on macOS, and did not report it.

## 45. Annotations are layers drawn into the page, saved as they are made

Task #1042. A user who saw five problems on a page made five round trips to the agent, because the old tools held one pick or one drawing under one note.

*An annotation is a layer, not a mark.* One note owns any number of elements and drawings. One annotation is active, and every pick and stroke joins it until the next one starts. One row for each mark was tried and rejected: one remark often points at two buttons and an arrow.

*The marks live in the page.* A layer of the app over the page does not scroll with it and is not in a picture of it. The badges are one element at the document's origin with a CLOSED shadow root (`crates/renderer/components/browser/src/scripts/annotation-layer.js`). The page's CSS cannot change a badge, and no lookup in the page sees one, an agent's `kangentic_browser_query_*` included, which would otherwise match a badge's "2". A press in the page never reaches the app, so the app keeps one call open in the page that answers when a badge is pressed.

*A picture for each item, not a scroll lock.* An annotation that scrolls out of the screenshot, or was made on another page, still has to reach the agent with a picture. A lock would stop reviews of long pages and could not stop the page's own navigation. Each time an item joins, the pane takes a picture of the visible page with its badges. It does not go through the agent's driver, which would show the user's own action as a drive (decision 19). A new picture of the same view replaces the older one.

*Drafts are on disk.* Losing a long review to a failed Send or a restart was not acceptable to the owner. A task's annotations are saved in `.kangentic/browser-annotations/<taskId>/` and come back when the pane opens. A failed Send keeps everything. One that lands, Clear, and a task that is reset, demoted or deleted discard it.

*Where a number goes.* An element's badge is on its top-left corner, and a drawing's on the first point drawn, with no guess at the shape. The middle of a shape read well for a circle and left an arrow's number floating beside its ink. Four cases move a drawing's badge: the page's edge (9px in), another badge or the floating bar (forward along the stroke until it is clear), and a mark under 24px (just left of it).

*A drawing says where, never what.* The agent gets its stroke count, box and first point. Guessing the element under a drawing is wrong often enough to mislead, and a user who means an element can pick it into the same annotation.

## 46. An agent says why it opens the pane, and its own work stays behind the terminal

Task #1145. A Design agent opened the pane to measure its own boards (#1131). The pane slid in beside the terminal on a white page, and nothing said what it was. `open_pane` took only an address, so the app could not tell "look at this" from "I am using this myself".

*Two required inputs.* `purpose` is `for-user` or `own-work`, and `reason` is one line of at most 80 characters that follows "Agent is". A `for-user` call shows the pane in a window that is open. An `own-work` call opens a new pane HELD (decision 36), behind the terminal, so the badge on the Browser button is the only change, and it leaves a pane that is there as it is. `apply_agent_pane_open` in `crates/renderer/utils/board/src/browser/agent_pane_open.rs` decides for a task and for a Command Terminal. An agent never hides a pane the user looks at.

*A call that gives no purpose is refused (option 2C).* Showing it repeats #1131, and hiding it buries a page meant for the user. The tool's own input schema refuses it, so the agent reads what to send and nothing opens.

*The reason is in the drive label (options 1A, 3B, 4D).* "Agent is <reason>" comes and goes with the drive mark, so it never states a reason the agent has moved on from. It is centred at the page's bottom edge. The core keeps the reason for each owner (`crates/main/browser/sessions/src/pane/pane_reasons.rs`). The next call replaces it, a refused one leaves it, and a close or the session's end clears it.

*Rejected.* Text in the tips of the button and the globe, which the owner did not want to grow. A strip below the address bar, which would resize the page under the agent. A label that stays between runs, which keeps a reason after the work is done. Keeping the annotation bar out of the bottom-left corner (option 4C), which takes away a corner that users pick.

## 47. Passkeys go to a virtual authenticator while an agent controls a surface

Task #1184. A sign-in page can ask for a passkey, and Windows then draws "Choose a passkey" over the user's screen. On a page an agent drives nobody was there to answer it, and it sat there through unattended workflows. The request a page makes by itself as it loads is held back everywhere since decision 51. This decision answers an EXPLICIT request on an agent's page.

*The mechanism.* While an agent has a page, the driver adds one empty virtual authenticator (`crates/main/browser/cdp/src/passkey.rs`). The browser then asks that one and not the system. Measured with a real page on Electron 45, before 0.74.0: with it in place before the first load, the Windows dialog never appeared, also not after a navigation to another site. A request with no passkey to offer fails at once. A `create()` succeeds, and a `get()` that names the new key then succeeds. In the app the same commands go to the same browser engine, and nobody has tried a real passkey there yet.

*When it goes on is the design.* A request the browser has handed to the system never comes back, so the authenticator has to be there before the page's FIRST load, which is earlier than any tool call reaches it. `PasskeyGuard` (`crates/main/browser/sessions/src/drive/passkeys.rs`) puts it in place at three points: a hidden page before its first load, a call that takes the pane, and a new page whose owner is marked. The mark names an owner, a project and a task or Command Terminal. A pane says whose page it shows when it opens, before its page loads, so the mark follows the owner from a lane to a pane to a window of its own. Its key was the cookie jar before. The Command Terminals of a project share one (decision 43), so an agent in one terminal took the passkeys from every pane of the others.

*It comes off when the person takes the pane back.* Their first real press or key in the page outside a drive removes it and clears the mark, in the same step and ahead of the click that may ask for a passkey. The rest of the driver goes with it (decision 58). So their own sign-ins reach Windows Hello and the phone. The agent's next call puts it back. The mark also goes with the page: when the person or an agent closes it, when it closes itself or for being idle, when the session that owned a lane or the Command Terminal ends, when the task's work does, and when an agent's open brought no page. A pane that takes a lane's place keeps it, because the same agent goes on there. A timer was rejected, because a page can go to a sign-in between two calls of an agent. A pane only a person used never has one.

*An agent may create a passkey (owner's choice),* so it can test a dev app's passkeys. The key lives only in the authenticator and goes with it. The alternative makes every request fail and keeps dead passkeys off real accounts, and the owner preferred the working test.

*Known gaps.* A popup has no driver, so an explicit request there is not covered. The marks are in memory, so after a restart a pane has none until the agent's next call. A press in the 400 ms after the person stopped the agent still counts as the agent's, and the next one does not.

*Every system gets it, and only Windows was measured.* What it replaces on macOS and Linux is not known.

## 48. A page that stops says so, to the user and the agent

Task #1226. A page ran out of memory. The pane kept its last look and stopped answering, and an agent's next call waited out its time.

*The pane.* A cover over the page says "This page stopped", the reason in plain words, and Reload (`crates/renderer/components/browser/src/browser_crashed_state.rs`). It is a cover and not a strip across the top, which ran into the annotation bar while the page below still looked usable. Reload starts the page again under the same handle, in the same jar. The next page that loads lifts the cover, whoever reloaded.

*Two reasons, not eight.* "It ran out of memory." is the one a user can act on, and every other reason reads "It crashed." (`crates/shared/domain/src/browser.rs`).

*Out of sight.* An agent's own page usually runs with the pane hidden, where nobody sees the cover. So the Browser button's badge and the globes (the board's, the Agent Monitor's, a Command Terminal's Running row) turn red with a tip. The core is the one writer of that mark and pushes the whole map on each change (`browser:crashedSurfaces`), so a hidden page and a pane in its own window are marked too.

*The agent.* `PaneDriver::with_guest` looks right after it has found the page and answers `page-crashed` at once, with the reason. The refusal tells the agent to navigate, so `navigate` starts the page again first and then runs as usual.

*When the whole browser stops* and not one page: it is the browser that draws the app, so the window goes and comes back at the next start, while the core and the agents live on.

## 49. A page that closes itself closes the pane, like a tab

Task #1252. An agent drove a pane to a mail site's compose window, which calls `window.close()` after Send. The pane stayed up on the sent form, and the agent could not reach the pane the user looked at. The pane had kept the dead page's number and registered it again on each project switch, the core gave each of those a new handle, and one of them ended the agent's live lane. The lane had also opened the compose address again, whose text rebuilt the sent mail with a live Send button.

*Decided:* a page that closes itself closes the Browser like a tab, and its address is forgotten.

- The browser tells the app when a page closes itself, and that is another event than a pane that goes. The core retires the handle as `page-closed`, so no lane opens the page again (decision 29). The old handle reads `surface-gone: the page closed itself`.
- In the same step `retire_page_that_closed_itself` (`crates/main/browser/sessions/src/pane/pane_opener.rs`) forgets the saved address, tells the windows to close the pane, and then closes a pane's own window, in that order, because the window would otherwise dock back.
- The pane also closes by itself when its page is gone (`close_browser_for_dead_guest`), which covers a page that closes while it still loads and never registered. A pane in its own window in that state is not closed.
- No toast: the user watched the page close.

*Guards that hold whatever the cause.* The core refuses to register a page that is gone, quietly, because it is a race and no defect. Only a pane with a live page takes over from a lane. A page that dies without asking to close closes its pane and keeps the saved address.

*The pane's project is pinned.* During a project switch a task window hands its pane the open board's project for one drawing and then its own again. A pane serves one task or one Command Terminal, whose project cannot change, so it keeps the project it opened with and replaces only a missing one.

## 50. A tool that only reads leaves the pane to the user

Task #1290. An agent opened a `for-user` pane, asked the owner to sign in, and then polled `kangentic_browser_wait` for 60 s. Every call counted as a drive, reading included, and a drive holds three locks: the pane takes no click, the user's keys go to their terminal, and passkeys go to the virtual authenticator. A look every 250 ms never let the 400 ms of quiet pass, so the owner could neither click nor type for the whole wait.

*Decided* (owner): a call that only reads takes no lock. Only `observe` calls are free, and `PaneDriver::with_guest` ties all three locks to the same question. Every tool's description ends with `PANE_LOCK_NOTE` or `PANE_FREE_NOTE` (`crates/main/agent/mcp-http/src/tools/browser_tools/definitions.rs`), and the instructions tell an agent to make only free calls after it asked the user to act in the pane.

*Why a guard.* A reading call that sent a key by mistake would type into a page the user signs in to. So each step of the driver that sends input or scrolls asks `assert_may_act_on_page` (`crates/main/browser/cdp/src/drive_tier.rs`) first, which refuses inside a reading call.

*Rejected.* A state in which the agent says that it waits for the user. It needs a new tool and a new state of the pane, and `wait` already notices when the user is done.

*Accepted cost.* `open_pane` navigates, so its pane is marked for about 5 s while the user reads the agent's request. A passkey dialog can now open while an agent only reads, which is right: the user has the pane.

*The wait cap.* A 60 s `wait` came back as the client's own "The operation timed out." (Claude Code, 2026-12-02), and a 55 s one gave the tool's answer. So a `wait` ends after 45 s at most.

## 51. A passkey autofill request stays silent in every surface

Task #1304. A sign-in page asks for a passkey as it loads (`navigator.credentials.get({ mediation: 'conditional' })`), so that a saved one can show in the email field's autofill. Chrome keeps that silent. A browser inside an app has no such list, and on 0.74.0 Windows drew "Choose a passkey" at once, on every Google, GitHub and Microsoft sign-in page the owner opened.

*The mechanism.* `guest_page_script` (`crates/main/browser/sessions/src/guest_page_script.rs`) runs before the page's first script, in every frame of a pane, a popup and a hidden page:

- `isConditionalMediationAvailable()` answers false, and `getClientCapabilities()` says no to `conditionalGet` and `conditionalCreate`.
- A request with `mediation: 'conditional'` is held, not sent. It stays open until its `signal` aborts, and then rejects with the signal's reason, which is what Chrome does when nothing is picked. Any other request goes on unchanged, so a click on "Sign in with a passkey" reaches the system.

It gives the page nothing of the app's. It stays JavaScript because it runs in somebody else's page, and it is 0.74.0's own function.

*Measured on 0.74.0's line of versions* with `scripts/probe-passkey-dialog.js`: no dialog on load, on another site, in a popup or in a frame, and the dialog with the phone's option on an explicit request. A frame of the same site drew the dialog for 7.8 s until the script ran in frames too. An agent's authenticator that arrives during a person's request does not end that request.

*The phone QR report.* The owner scanned a code from the dialog of the page's own background request, which the page gives up as its form moves on, and that closed the dialog in the middle of the scan. With the request held, the dialog comes only from a request the page means to keep. One scan from an explicit request still hung on "Connecting with another device", and its cause was not found.

*Passkey managers.* Windows offers the passkeys of a third-party manager only to a signed program (decision 52).

*Rejected.* Adding the script through the driver, because a person's pane has no driver attached. Setting it for each kind of page by itself, which is three places to keep in step.

## 52. A dev build signs its electron.exe so Windows offers passkey managers

Task #1304. Windows 11 lets a passkey manager register with it, and offers that manager's passkeys only to a program with a valid Authenticode signature. An unsigned build for developers of 0.74.0 got an empty list, and the same `electron.exe` signed got the manager's passkey first. So the shortcut the team worked with signed its copy of Electron at each start. The app has no `electron.exe` any more and nothing that signs one.

What stays is the fact about Windows. A build without a signature may not see the passkeys of such a manager, a program's name changes nothing about it, and no request of a page can work around it. A signature with no timestamp stops counting when its certificate ends. Nobody has tried a real passkey in the app yet.

*Rejected at the time.* A sign-in kept on disk, which left a token that could sign anything as the project for about 90 days. A signed `electron.exe` for everybody (0.74.0), which would have let anyone run any code under the project's signature. A certificate of our own, which needs a change of the user's trusted roots.

## 53. An agent's middle-click on a link opens no window

`kangentic_browser_click` takes a `button`. Right shows a component's own context menu, because the pane has none of its own. A middle click on a link asks the browser for a tab in the background, the pane has no tabs, and decision 10 allows any http(s) request as a popup. So an agent's middle click would have put a window on the user's screen, which `.claude/rules/agent-driven-focus.md` forbids.

*The rule.* A window that a middle click asks for is refused while an agent drives, with one `[WINDOW_OPEN]` line in the log (`crates/main/startup/src/windows/open_policy.rs`). The page still gets its `auxclick`. The browsers of the app do not say which click asked, so `crates/main/browser/sessions/src/pane/pane_page.rs` refuses a window that comes within one second of the agent's middle click. A sign-in popup that the page opens during a drive, and the user's own middle click, work as before.

*Left open.* An agent's left click on a `target=_blank` link still opens a popup. Nothing tells it from a sign-in popup the page opens.

*Rejected.* Leaving middle out of the tool, because one shape of the argument for this tool and the developers' one is simpler. Refusing the click itself, because a page's `auxclick` is a fair thing to test.

## 54. One Mark mode, with a canvas over the page

Task #1370. The Browser pane had two tools, Select element and Draw, and the Artifacts view needed one that does both. So both have one mode: a press that moves 4px or more draws, and a shorter one picks the element under it (`CLICK_SLOP_PX` in `crates/shared/content/src/artifacts/marks.rs`). Mark keeps Select element's key, `Ctrl/Cmd+Shift+C`, and its id `browser.inspect`, because ids never change. `Ctrl/Cmd+Shift+D` goes back to the page.

*How a click picks.* The old picker put a script in the page that guarded every press and had to be armed again after each pick. Mark covers the page with the pane's own canvas (`crates/renderer/components/browser/src/use_drawing_overlay.rs`), so the page sees no press at all. A click asks the page what is under the point (`pick_at_point_script`), and a moving pointer outlines it (`hover_at_point_script`). Each is one question that leaves nothing behind.

*A picture of the page is below the canvas.* The page's window lies over the app's page, so nothing of the app can be drawn on it. While Mark is on, the pane shows a picture of the page and takes the next one 30 ms after the last (`PICTURE_PAUSE_MS` in `page_place.rs`). A page that moves goes in steps there.

*What the canvas costs.* It takes the page's wheel too, so the pane passes the wheel and a drag with the middle button on to the page, which scrolls whichever box is under the pointer. Ctrl+wheel zooms the pane.

*The capture holds the outline off.* The pointer is over the element when its picture is taken. So `guest_capture.rs` removes the outline first and waits for one drawn frame.

## 55. An agent can slow a page down, and hold one request

Task #1490, 2026-12-17. A scene of the web demo failed in an ordinary Chrome and passed in the pane, because a drag raced the layout and the pane won by 30 ms. No tool could slow a page, so the agent built a local proxy that held some files for 1.5 s.

*The decision.* One tool, `kangentic_browser_throttle` (`crates/main/browser/cdp/src/throttle.rs`), with DevTools' two controls, the network and the processor, and a third: `delays` hold each request whose URL contains a text for a fixed time. The third is the proxy, and the sharpest for a race, because it makes one side late where a slow network makes both late. It counts as `interact`, because it changes how the user's page behaves.

*Every held request is sent on.* The browser holds a matching request until it is answered, so one that nothing answers hangs the page. A request no rule matches goes on at once, a held one when its time is over, and lifting a rule sends on all it held.

*It reaches frames of other sites.* The first build slowed only the page itself, and the case that started this runs in such a frame. While anything is slowed the page's frames are attached as sessions of their own, each with all limits, and their requests and messages are in the page's lists. A new frame waits for the debugger and is always let go, in the same go as its limits. A later change waits at most 2 s for a frame's answer. The frames are let go when nothing is slowed.

*Where the state lives.* The limits belong to the connection to the page, so they end when the driver leaves it, which the user's own press does (decision 58). `crates/main/browser/sessions/src/drive/throttle.rs` remembers which session set them, and the end of that session lifts them.

*No mark in the pane.* The owner's call: this is for agents. The answer and `kangentic_browser_network` say what is in force.

*Rejected.* A local proxy, which needs a port and other addresses. Holding the answer and not the request, which reads the same to the page and keeps each body in memory.

## 56. A Design agent has a hidden page of its own, never the task's pane

Task #1517, 2026-12-22. A task's Design agent (the Designer) drove the task's one page. On one task it opened the pane, navigated it, locked it 16 times and left it on a dead page, while the task's own agent never used the browser. Its pictures were also limited by the pane's size.

*The decision.* The Designer's page has a key of its own, `design-agent::<taskId>` (`crates/shared/domain/src/browser/owner.rs`). It is always hidden, never a pane. So the user, the task's agent and the Designer can each use a browser at once, and the Browser button and the globe mean the task's own.

*This is the exception decision 39 said not to make, with its two objections answered.* *Shown:* the Artifacts badge already says that a Designer works on the task, so there is no second sign. The badge shows while the Artifacts view is closed. In an open view the canvas's edge in the accent color and the mark in the Designer's bar say it. *Closed:* the page closes itself. It is open only while a turn uses it, and no caller can ask for it, because the key comes from the session that calls.

*Who reaches what.* `caller_may_reach_surface` (`crates/main/browser/sessions/src/registry/surface_reach.rs`) is one rule: a Designer's page answers only its Designer, and a Designer reaches only its own page. A call across it is refused as `foreign-surface`. `list_panes` hides a Designer's page from every other caller. A Designer's `close_pane` with `all` closes only its own page, and everyone else's skips it.

*Opening.* A Designer's `open_pane` never touches the task's saved address or its pane, and answers `offscreen: true`. With no `url` it loads the page its last turn ended on, else the task's served build, else the project's default. `kangentic_artifact_kit` and `kangentic_artifact_original` open the page themselves and put the served build first, because a kit built from another site would be filed under that site. While the build is still starting they are refused (`served-build-starting`) and say to call again. `pop_out` answers `pop-out-unavailable`. Serving a build opens no browser.

*Lifetime.* `crates/main/browser/sessions/src/lanes/design_browser.rs` has the ends:

| End | Address |
|---|---|
| The turn ends, an interrupt included | Kept |
| The Designer ends, unless another Designer of the task is live | Kept |
| A parked Stop script runs | Kept |
| The task leaves its column, or is reset or deleted | Dropped |
| The served build stops, and the page is on that server | Dropped |
| The page closes itself (`window.close()`) | Dropped, for decision 49's reason |

A permission prompt is in the middle of a turn and closes nothing. An end that comes while the page still opens stops the opening (`lane-swept`) and keeps the address. A server that stops closes only a page on it: the same origin, or the same port under another loopback name. It closed every page at first, and a serve command that kept failing took a Designer's page away on each turn.

*A capture that opened its own page says so,* because an app that fetches its content can still show that it loads. Waiting for the page to go quiet was rejected: a page that polls never does.

*What a close loses.* What is in the page, `sessionStorage` and the size. Cookies and `localStorage` stay.

*Sign-in.* The page uses the task's cookie jar. Nobody can sign in on a hidden page, so the Designer stops at a sign-in page and asks the owner to sign in at that address in the task's pane. A Designer's calls mark nobody, and its page has the virtual authenticator from before its first load (decision 47).

*Rejected.* A jar of its own, which would start every Designer signed out. A sign or a Close control for the page, by the owner's call. Keeping the page between turns, which holds memory and a connection to the dev server that keeps a parked task's Stop script off. Sharing the pane and repairing it afterwards.

## 57. A page nobody can see closes after 30 idle minutes

Task #1518, 2026-12-22. Decisions 35 and 36 keep a page running out of sight, at roughly 120 MB each on 0.74.0's line of versions, and nothing ended one short of its agent's end or Close browser.

*The rule.* `crates/main/browser/sessions/src/lanes/idle_sweep.rs` runs once a minute. It closes a page that is hidden, parked or offscreen, went 30 minutes unused (`IDLE_BROWSER_LIMIT`) and has no agent call running or waiting. The time starts when the page registers and again at each call of an agent and each time the pane is shown or hidden. A page on screen never closes, and neither does one in its own window or one left showing in another project.

*The close keeps the address.* The sweep saves an offscreen page's address first, http and https only. The next show opens the page fresh, with `sessionStorage` gone and cookies kept. A Design agent's page keeps its address with its Designer and never in the task's (decision 56). No lane replaces the page. The agent's next call reads that the page was closed after 30 minutes unused, and `open_pane` with no `url` opens the saved address, for a project that is not the open one too.

*One switch, on by default* (Settings > Performance > Idle browsers, `closeIdleBrowsers`). Off means that no page closes for being idle. The 30 minutes is not a setting.

*Rejected.* Freezing the page in place: its process is the memory, and a page that is thrown away loses the same state. A shorter limit: an agent that paused comes back to an error. A notice when a page closes: the badge goes away, and the page comes back with the next click.

## 58. A page only a person uses has no driver on it

Task #1549, 2026-12-29. The driver stayed on a page for the rest of its life once it had been there, also on a page that no agent had ever used: a closed window gave any pane to a lane, and a lane marked the cookie jar, which the Command Terminals of a project share. A page with the driver on it has its console, its requests and its elements watched, and may have a size, a throttle or an authenticator the person never asked for.

*The decision.* The pane is just a browser, also one that an agent opened or used before.

- **Control belongs to the page's owner, never to its jar** (decision 47), and only a page an agent controls goes on as a lane (decision 29).
- **The person's press or key in the page takes the driver off,** inside the same step. So does the end of the last call on a page the person has: a call that only watches connects, reads and lets go.
- **A call connects and arms in its own turn,** after it has announced itself. The call before it may let go at its end, and a press before that moment is the person's.

*Nothing is reset by itself.* On 0.74.0 the driver's connection was its own, and Chromium put everything back when it closed. In the app a pane has one connection, which the driver shares with the pane's own parts, so each thing is switched off by name (`PageDriver::let_go` in `crates/main/browser/cdp/src/let_go.rs`). Only what is on is switched off. Whatever a new command leaves on a page gets its line here and there:

| What is on | When the driver lets go |
|---|---|
| Held requests (`Fetch.enable`) | Each is sent on, then `Fetch.disable` |
| Network limits | `Network.emulateNetworkConditions` with no limit |
| Processor limit | `Emulation.setCPUThrottlingRate` of 1 |
| Frames attached for a throttle (`Target.setAutoAttach`) | Switched off. A frame that still waits is let run, and each is detached |
| Virtual authenticator | `WebAuthn.disable` |
| Focus emulation | Switched off |
| A size (`Emulation.setDeviceMetricsOverride`) | Cleared. A page under an agent's size is not let go before that, see below |
| `CSS`, `DOM`, `Console`, `Network`, `Runtime` | Disabled, and the lists the driver kept go with them |
| `Page.enable` | Stays. The pane hears of documents and dialogs through it |
| `Runtime.addBinding` and `Page.addScriptToEvaluateOnNewDocument` (`side_buttons.rs`) | Stay. They are how the person's own press is heard. Measured: `Runtime.disable` takes neither from a page |
| Background color, ignored input and user agent of a pane | Stay. The window sets them for the pane, and no agent does |

*A call that only watches moves no focus on a person's page.* Focus emulation goes on with each connection, and gave the page a `focus` and a `blur` each time: on Electron 45.8.2, 20 looks sent it 21 and 20 of them. So such a call sends none. Connecting and letting go cost about 1 ms there, so no connection is held between two looks. The first answer of a page comes when its own code is done (1.6 ms on an idle page, 2.9 s on one that worked for 3 s), so that wait ends with the call's time, as `page-not-answering`.

*What an agent loses, and how it hears of it.* The console and network history, a throttle, a request delay and an armed dialog answer. Its next call says so, as `pageControlNote` beside the result or beside the tool's own error. It is told once for each time the driver let go. A call that only watches a person's page lets go at its end, so each such call after the first says it. Without that, an agent reads an empty list of requests as "there were none".

*Accepted.* Once the person has taken a page back, closing its pane ends it, and the agent opens it again when it needs it.

*Known limits.* A pane under an agent's size keeps the driver until Reset. The size would go with the driver, between the person's press and their release, and the page would move under the click. Only the authenticator goes at the press. A window of its own is sized for real and does not wait. A press during a running call waits for that call's end, and `kangentic_browser_wait` runs up to 45 s. A press inside a frame of another site is not heard in the app. The page still goes back to its person when the pane gets the keyboard, so such a press gives nothing back only in a pane that had it already. The price is that the page also goes back without a press, when the person comes back to the window while the pane has the keyboard, or tabs into it. The agent then loses what it had set and reads so. Without it, a sign-in in such a frame would go to the agent's authenticator. The desktop app hears the press and needs neither.

*Measured with a real page* (`session_check`): a page with a size, a slow processor, 2 s of latency, an authenticator and two requests held for 30 s, one of them a frame of another site, had its own size and focus back at once. Both requests were answered within 31 ms. No message of `Runtime`, `Network`, `DOM`, `Fetch` or `Target` came after that, and the next press was heard.

*Rejected.* Letting go after a time, for decision 47's reason: a page that goes to a sign-in between two calls would load with nothing in the system's way.

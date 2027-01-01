---
type: Reference
title: Dictation
description: How push-to-talk dictation resolves its target and refuses password fields, how the Best, Balanced and Light presets map to live and refinement models per language, when the dictation worker is recycled for memory, and how Cloud refinement sends only the final clip.
tags: [dictation, speech, models, worker]
sources:
  - resource: crates/main/transcription/src/worker.rs
  - resource: crates/main/transcription/src/client.rs
  - resource: crates/main/transcription/src/client/late.rs
  - resource: crates/main/transcription/src/service.rs
  - resource: crates/main/transcription/src/service/models.rs
  - resource: crates/main/core/src/dictation.rs
  - resource: crates/renderer/hooks/src/dictation/use_dictation.rs
  - resource: crates/renderer/hooks/src/dictation/dictation_hold.rs
  - resource: crates/renderer/utils/text/src/input/push_to_talk_buttons.rs
  - resource: crates/renderer/hooks/src/input/use_browser_mouse_navigation.rs
  - resource: crates/renderer/utils/board/src/input/keybindings.rs
    title: matches_mouse_release, matches_mouse_chord_press
  - resource: crates/main/browser/sessions/src/pane/side_buttons.rs
    title: the side buttons over the page of a Browser pane
  - resource: crates/main/ipc/session-handlers/src/transcription.rs
  - resource: crates/renderer/components/dialogs/task-detail/changes-list/src/dictation.rs
    title: WindowDictation, DictationHost, LiveDictationChip
  - resource: crates/main/transcription/src/selection.rs
  - resource: crates/main/transcription/src/engines/hybrid.rs
    title: the refinement load wait and the live fallback
  - resource: crates/main/agent/common/src/utility_process/event_loop_watchdog.rs
    title: the worker's watchdog, prefixed [dictation-worker]
  - resource: crates/main/agent/common/src/utility_process/commit_ceiling.rs
  - resource: crates/main/transcription/src/models/registry.rs
  - resource: crates/main/transcription/src/models/download.rs
    title: start_or_join, one download per model file
  - resource: crates/shared/domain/src/dictation.rs
    title: DictationPreset, resolve_dictation_slots
  - resource: crates/shared/domain/src/pop_out.rs
    title: DICTATION_CHANNELS
  - resource: crates/main/transcription/src/owners.rs
---
# Dictation

Free, fully local push-to-talk voice-to-text into whatever the user is focused in: hold a key
(default a mouse side button), speak, watch a live transcript stream into the target, and on release
the finalized text is inserted (and optionally submitted).

**The target.** A focused text field outranks every terminal: any input, textarea or rich-text host
anywhere in the app, and the fields inside the page of a Browser pane. A terminal is the fallback, not the
rule. A password field refuses outright rather than falling through to a terminal, and says so on the
chip. See `docs/architecture/embedded-browser/decision-log.md` decisions 21 and 24 for the target rules in
full. Dictation is global (App Settings only, no per-project override).

**A tap or a hold.** The default binding is a mouse button that also means "back", so the length of the
press separates the two. A hold dictates. A tap under `NAVIGATION_TAP_MS` (200 ms) cancels the session it
started and takes one step back or forward. Back goes to a Browser pane that can go back, else to
the page's own back, such as an open workflow's. A tap always cancels, whether or not anything
moved, and a tap on a bound Middle button goes nowhere. The chip stays hidden for the tap window:
`concealed` holds it, and when the window ends the chip shows and the partial held back meanwhile is
written, so a tap never shows the chip or types into the target. A start that lands after the window passed
shows the chip at once. An error or a busy notice inside the window clears `concealed`. That split applies
only to a button push-to-talk holds (`push_to_talk_mouse_buttons`): dictation on and a mouse binding, in any
window, since every window runs its own push-to-talk (below). Every other back or forward press is plain
navigation in `use_browser_mouse_navigation`, so the buttons still navigate with dictation off and in a
popped-out pane.

## The worker

Engines run on this computer through sherpa-onnx 2.0.4, a C library the app ships and refuses in any other
version. They live in the dictation worker, a process of its own (the app's program with the word
`dictation-worker`), so a fault in the library ends the worker and not the app. It starts its watchdog
first, with the `[dictation-worker]` prefix. A warm or a session start that loads a model waits up to 120 s.

A Cloud refinement option sends only the final clip to an OpenAI-compatible endpoint. The connection
trusts the certificates the system trusts, so a company's own authority works. 0.74.0 trusted only a
built-in list.

**Memory.** While dictation is enabled the worker keeps only the live (streaming) model in memory. The
refinement model loads on the first press and overlaps the utterance. A worker that has loaded it is
recycled 30 minutes after its last session (a process exit is what gives the model's memory back) and comes
back live-only. On Windows, a worker whose memory has grown past 1.5 GB of commit is recycled at the next
two-minute gap instead, since the models grow with use and a heavy user never leaves a half-hour gap. The
figure is read when a request finishes and once more at the two-minute mark, so a worker that kept growing
after its last request is caught too. It is read on Windows only, so macOS and Linux always use the
half-hour window. A worker that has only pre-warmed stays while under that ceiling. Each language or preset
switch pre-warms another engine, and a disposed engine's memory stays reserved, so a worker that has warmed
a second engine is recycled after the same windows. Either recycle warms only the engine in use again. Each
recycle logs its reason (`ceiling`, `served-session` or `engine-switch`) and the commit it gave back.

**When it ends.** Turning dictation off releases the worker at once. A page that loads again does not: the
page sends no warm or release until its first config load lands, so its warm finds the worker still there.
Only the current worker's exit counts as a crash. A killed worker's exit, which lands after the kill, is
never one. The third crash within five minutes stops the client from starting the worker again until that
window passes.

**What the user sees.** The status chip shows at idle only while a model downloads. A failed download shows
on that model's line in the Dictation tab. A background warm that fails to load the engine is only logged,
and the next warm or press tries again. A press that fails says so on the chip.

**A late answer.** A release the worker does not answer within 30 s commits the last live partial in place
of the refined text, the words the user watched. It says it failed only when there was none. The client keeps
listening for the late answer for 90 s more, and logs the timeout with its outcome: a late answer, a late
error, the worker's exit, or the end of the 90 s (`docs/telemetry/error-reporting.md`). A refinement model
still loading 15 s after the release (`FINAL_LOAD_WAIT`) is not waited for either: the live model decodes the
whole clip instead.

## Models

Models are downloaded to `kangentic-rust/models` in the system's settings folder, one copy for every data
folder of the app. 0.74.0 kept them in its own data folder.

**A model whose files the library refuses replaces itself.** A corrupt file is refused at load, and
installed means only that the files exist, so the same file would fail every press. The worker names the
model in a message of its own, separate from any reply, because a refinement model fails behind the live
fallback where no request sees it. The core waits for any preparation already running, since the delete would
take its `.part` file with it. It then deletes the model, downloads it again with the usual progress, and
warms again. The press that hit it shows its error once, or commits its live text if only the refinement
model was bad. Models carry no checksum, so a load failure cannot be told from corruption, and an
out-of-memory failure reads the same. Each model is replaced at most once per run, which caps that at one
download per launch. A delete Windows refuses downloads nothing, so it spends no replacement and the next
failed load tries again. A file that parses but is the wrong kind of model still ends the worker, and this
does not reach it.

**A model file has one download at a time.** A settings change that keeps a model still downloading starts
a second preparation, under a different engine key. It joins the running download and shows its progress
(`start_or_join` in `crates/main/transcription/src/models/download.rs`). A download that fails fails every
preparation that joined it, and the next one starts again. Only the preparation the newest press or warm
asked for reports progress (`shown_engine_key`). The one left behind finishes its own files without drawing
on the bar.

**The Mode choice is a preset for each language.** The core resolves it to models each session
(`resolve_dictation_slots` in `crates/shared/domain/src/dictation.rs`), so a preset follows the lineup
when it changes, and a model it no longer runs is replaced by a download, as on a first install.
Each step up costs a bigger download for better text, and every preset transcribes in a fraction
of real time on a CPU:

| Mode (stored value) | English | Another language |
|---|---|---|
| Best (`accurate`) | Nemotron streaming live, Parakeet v3 refines | Nemotron 3.5 live; Parakeet v3 refines where it covers the language, else Whisper small (multilingual) |
| Balanced (`balanced`) | Parakeet v3 live (chunked), no refinement | Parakeet v3 live where it covers the language, else Nemotron 3.5; no refinement |
| Light (`fast`) | Streaming Zipformer live, no refinement | Whisper base (multilingual) live, no refinement |

Parakeet v3 covers English, Portuguese, Spanish, Italian, French, German, Dutch, Russian, Polish
and Ukrainian. A capable machine (the `accurate-base` tier) defaults to Best, a weak one
(`streaming-tiny`) to Light. Custom offers every model, among them Parakeet unified, Parakeet v2
and Cohere Transcribe (2,754 MB, refinement only). The lineup (`crates/main/transcription/src/models/registry.rs`)
was chosen by measurement in 0.74.0 (`node scripts/measure-dictation-models.mjs`), before sherpa-onnx 2.0
changed the offline NeMo features. With 2.0, Parakeet v3 on 20 synthesized prompts and 2 read clips (290
words) went from 3.45% to 3.79% word error at normal level, one word, and from 78.62% to 4.14% at
-50 dB, so a quiet microphone now works.

Under the Mode choice, the tab lists the two models that run, one line each (Live model, Refinement model)
with its size, its download share or None, and a License line links each running model's license. Parakeet
unified and Nemotron streaming are licensed by NVIDIA Corporation under the NVIDIA Open Model License.

## Every window dictates

Each window has a page of its own: the main window, and every pop-out (such as a Browser pane, the
Command Terminal or the Agent Monitor). So each mounts its own `use_dictation` and chip
through `WindowDictation`. A warm pop-out that no open has adopted yet mounts neither. The hook sits in
`DictationHost`, which draws nothing, so a change in the hook never draws the window again. A press is read,
and its target resolved, in the window that has focus. Only the main window warms the engine, since
every window reads the same config. A pop-out never falls back to the bottom
panel's terminal, which only the main window has. With nothing focused there, the chip says so.

The core sends a session's partial and final text to the window whose `start` made it, and to no other
(`SessionOwners` in `crates/main/transcription/src/owners.rs`). Model download
progress goes to every window, through each pop-out's list of messages (`DICTATION_CHANNELS`).
A pop-out that loses the system's focus ends its holds, as the main window does.

One engine serves every window, so a press in one window while another window's session is still
recording or finalizing is refused, and the chip says "Finishing in another window". A window is
never refused by its own session: its hook overlaps starts when a release beats the start. A window
that is destroyed, crashes or loads a new page mid-hold cannot cancel its own session, so the core
cancels it, or the engine would stay pinned and every other window's press refused. The worker ends
a session after ten minutes and that expiry never reaches the core, so a session older than eleven
minutes (`OTHER_WINDOW_HOLD_LIMIT`) stops refusing other windows. It still sends its text to its
own window.

Mouse back and forward navigation lives beside it in `use_browser_mouse_navigation`, mounted in every
window through `WindowDictation`, whether dictation is on or off. A button push-to-talk holds is
`use_dictation`'s, which tells a tap from a hold. Any other is the navigation hook's. Both read
`push_to_talk_mouse_buttons`, which answers the same in every window, so one of them acts on each press.
Both take a step through one function, `navigate_from_mouse`
(`crates/renderer/utils/text/src/input/page_back_registry.rs`): forward is a Browser pane's alone, and back goes to
a pane that can go back, then to the page registered last. In a popped-out pane a hold on the default
Mouse:Back dictates and a tap navigates, as in the main window.

## A hold and its release

A hold has to end exactly once, whatever else the mouse does, because the user clicks and draws
during one. Measured in 0.74.0 on Chromium, with Back and Left overlapping in all four orders: a
button that changes while another is down arrives as a `pointermove` naming it, and `pointerup` fires
only for the last button up. Back lifted under a held Left is a move, and the `pointerup` after it
names Left. That is the release a check on `pointerup`'s `button` missed, so a hold stayed on
recording until the next press, and that press was swallowed. A real mouse showed a second way to
lose one: the window lost the system's focus for about 90 ms mid-hold, no `pointerup` for Back ever arrived,
and `buttons` read 0 when focus came back. What took the focus was not identified.

So a release is read from `buttons`: any mouse pointer event that lacks the bound button ends the
hold (`hold_end_from_pointer` in `crates/renderer/hooks/src/dictation/dictation_hold.rs`). A left press adds a bit
and leaves the bound one set, so it never ends a hold, and a touch or a pen is ignored. A hold also ends
on `pointercancel`, on a press of the bound button (the release was missed), and when the core reports
that the window lost the system's focus. That report comes from the window itself, not from the page's `blur`,
which also fires when a click moves focus into a Browser pane. A press during finalize is refused:
starting would drop the count of what was written, so the erase would remove nothing. Only
a lift of the bound button itself can be a navigation tap, so a press that recovers a hold never
navigates. The microphone prompt macOS shows on first use, which the web view asks, should take the focus
too. That would end the first hold, and the next press records. It is unmeasured: the blur was seen on
Windows only.

The press is not canceled. A canceled `pointerdown` suppresses every mouse event until the
last button lifts, so a click on a terminal during a hold never reached the terminal. The
bound button's own `mousedown` and `mouseup` are stopped by name instead. Stopping that `mouseup`
also matters on its own: on an unconsumed Back release Chromium went back through history when it was
measured.

A hold's target is decided once, at the press, from keyboard focus. Drawing holds that focus on the
Browser pane's note input, so a hold while annotating goes to the note and is sent with the strokes.
A hold already running when the drawing starts, by turning Mark on or by a stroke, moves to the note:
what it had typed at its first target is erased, and the current partial is written in the note. A
refused hold (a password field) does not move.

A press with another button down is a `pointermove` too, so `use_keybinding` has an option
`chorded_press`, which only dictation sets. A one-shot action such as the middle-click close stays on
`pointerdown`. The drawing overlay starts and ends a stroke on the same kind of move
(`chorded_stroke_change`).

If a Back press lifts while Left is down, Chromium fires `auxclick` for Back and no `click` for
Left, with or without dictation. The left `mousedown` and `mouseup` still land.

The page of a Browser pane keeps the mouse to itself. A script in a world of its own, which the page cannot
see, tells the core when a side button goes down or up (`crates/main/browser/sessions/src/pane/side_buttons.rs`). Only a real
press counts, so no page can start dictation. A frame of another site is not heard. Such a hold ends when the
button comes up, when the pointer leaves the page, when another page loads, when the window loses focus, and on
a second press. 0.74.0 waited for the button after another page loaded. The new page never saw it go down, so
the microphone would stay open.

Every press, refused press and hold end writes a `[dictation-hold]` line to
`.kangentic/logs/<date>.log` with how the hold ended and no spoken text. It is a warning, and it is what names
the cause of the next report. Only a hold end carries a target, because a press comes before its target is
known. Read it with `kangentic_tail_logs`, beside the `transcribe:*` timing in the IPC log.

## The live preview in a terminal

A terminal target types each partial into the agent's prompt and erases the last one with a run of
DELs, which eat what sits before the cursor. If the cursor moved, the head of the live text goes, the
tail survives, and the paste lands in front of it. So the core puts the adapter's prompt end keys
(`PROMPT_END_KEYS`) at the head of every live write and of the submit's erase, in one write with the DELs.

For Claude that is Ctrl+E. Replayed on 2.1.319 on Windows with an Up arrow, a click and left arrows between
partials, every send came out clean, and a paste right behind the erase landed clean too. End stops
at the end of the visual row, Ctrl+End does nothing, and Ctrl+U would destroy a draft.

The keys lead the first partial too, so dictation always appends after a draft and a cursor placed
mid-draft is ignored. Nothing in Kangentic knows the TUI's cursor column, so no other rule keeps a
draft safe. In a multi-line draft Ctrl+E stops at the end of the cursor's own line, so the words land
there and later partials find them. A cursor moved to another line of that draft mid-hold is still
exposed, as is an agent with no measured keys, which gets only the DELs. Typing during a hold lands
inside the erase range.

The `dictation.*` keys, with their types and defaults, are listed in
[App config keys](../settings/app-config.md#dictation).

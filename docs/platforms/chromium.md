---
type: Reference
title: The browser of the window
description: "The ready-made Chromium that draws the app and its Browser panes on Windows, Linux and in a package for macOS: which program holds it, how a page gets its files and speaks with the app without a port, the profile of the app's own pages, its sandbox, how it ends and starts again, where a checkout has it, and what it cannot play."
tags: [chromium, cef, window, sandbox, profiles]
sources:
  - resource: crates/app/src/window/own_browser.rs
  - resource: crates/main/program/src/shipped.rs
  - resource: crates/app/src/tooling/live/browser.rs
  - resource: crates/app/src/window/crashes.rs
  - resource: crates/main/browser/app-window/src/
  - resource: crates/main/browser/chromium/src/lib.rs
  - resource: crates/main/browser/chromium/src/app_side/ahead.rs
  - resource: crates/main/browser/chromium/src/app_side/window/win32/picture.rs
  - resource: crates/main/browser/chromium/src/compile_ahead.rs
  - resource: crates/main/browser/chromium/src/helper.rs
  - resource: crates/main/browser/chromium/src/helper/ground.rs
  - resource: crates/main/browser/chromium/src/helper/own.rs
  - resource: crates/main/browser/chromium/src/helper/page.rs
  - resource: crates/main/browser/chromium/src/helper/driven.rs
  - resource: crates/main/browser/chromium/src/helper/renderer.rs
  - resource: crates/main/browser/chromium/src/helper/system.rs
  - resource: crates/port-tools/symbols/src/first.rs
  - resource: scripts/port-chromium.mjs
  - resource: scripts/port-chromium/ready.mjs
  - resource: scripts/port-first-functions.mjs
---
# The browser of the window

The app brings its browser along: a release of the Chromium Embedded Framework (CEF) as that project publishes it. One browser draws the app's
pages and the [Browser panes](../architecture/embedded-browser/browser-pane.md), so a page looks and works alike on every system.

| System | The program that holds Chromium |
|---|---|
| Windows | CEF's `bootstrap.exe` under another name, `HELPER` in `crates/main/browser/chromium/src/lib.rs`. It loads the library of the same name, which is built here. |
| Linux | `kangentic-chromium` |
| macOS | None. In a package Chromium runs inside the app. A checkout on a Mac has WebKit for the app's pages, and no pane. |

The browser starts before the app has a window. On macOS it needs the window's thread for that, so what it asks of that thread
too early waits until the thread is there (`Post` in `crates/main/browser/app-window/src/runtime.rs`).

What only one system does is in [Windows](windows.md), [Linux](linux.md) and [macOS](macos.md).

## How Tauri draws with it

Tauri has no released way to draw with this browser. So `crates/main/browser/app-window` stands in for Tauri's library `wry`: it makes the
window, puts a page of Chromium into it, and answers what Tauri asks. The rest of the app uses Tauri as it is.

- **No port.** The page's files and its messages go through the pipe between the window's program and the browser. A port on this computer would let any
  program type into a terminal.
- **The debugging protocol listens nowhere.** The feature `driven` of `crates/main/browser/chromium` can open a port for tests. The browser of a
  checkout has it, and `package` refuses such a browser.
- **It asks for nothing by itself.** `SWITCHES` and `FEATURES_OFF` of `crates/main/browser/chromium/src/helper.rs` turn off what Chromium
  sends without a page, and `ask_nothing_about_passwords` of `helper/page.rs` the look-up of a password, in each profile. After a new version of Chromium play
  `chromium_pane_check quiet`, because Chromium ignores a name it no longer knows.
- **The app's page has the first profile,** `Default` in the folder `panes` of the data folder. Chromium makes that one at each start whether it is used or not, and a
  second one would make the start longer. No Browser pane has it, and it keeps no cookies. In a preview the page has the profile `kng-app`, which keeps them, because the server of the preview learns
  from one which build the page runs. Cleaning up the jars of a project leaves both alone.
- **The page's color before its first picture.** Windows shows the app's window before the page has a picture, and Chromium fills the page's window with white until then. So
  `helper/ground.rs` paints the window in the page's color, and Chromium hears nothing of it until the page's program calls the app for the first time (Windows). From then on Chromium paints
  the window, and the color goes over its white right after it.
- **The sandbox is on.** On Windows CEF gives it only to a program that its own `bootstrap.exe` started, which is why that file ships.

## What is compiled before the page asks for it

The app's page is one program of wasm with some 55,000 functions. Chromium compiles each at its first call, on the thread that draws. A start calls about 6,300 of them,
and what somebody opens first after it some 3,700 more: the task form, a task from Quick Find, a new task, the Command Terminal panel and the pages Agents, Graph and Usage. So the page
names these in a note, the section `metadata.code.compilation_priority`, and Chromium compiles them on all its threads while the page loads.

- **The list** is `crates/app/first-functions.txt`: a short hash of each function's name with its types. `screens --small` puts the note into the page and says how many of the names it still has.
  Other builds of the page have no note.
- **An old list does no harm.** A function that is not on it is compiled at its first call. Below half of the names the build stops. `node scripts/port-first-functions.mjs` records the list again from
  two starts and those first openings, and with `--check` it only counts what they still compile late.
- **It costs memory.** The functions of the first openings add some 18 MB at rest. A function belongs on the list when somebody waits for it often.
- **Who reads the note.** V8 calls it an experiment and needs the switch `--wasm-compilation-hints`. Only the first renderer gets it, and only when that one is for the app's own page
  (`compile_ahead.rs`). A Browser pane, a canvas and a page that was loaded again after a crash run without it.
- **Nothing compiled is kept for the next start.** Chromium keeps code only for a page whose answers carry the time they were made, and those from our own files have none. So the note helps each start.
- **No spare process.** Chromium likes to keep a renderer ready for the next site. That feature is off, as in Electron, because the spare one starts before the page's own and would take the switch.
  The app then holds some 65 MB less at rest. In return a change to another site inside a Browser pane takes some 25 ms longer, and so does a further page in the same cookie jar. A pane of another task takes as long as with the spare, and so does a change within one site.

## The library is read ahead

Chromium's library has 280 MB on Windows. After the computer was turned on none of it is in memory, and Windows reads it in small pieces, each when it is needed. So the app has Windows read it
as a whole while the browser's program starts (`ahead.rs` of `chromium`). When Windows has loaded the library before, that costs nothing.
The first start of a freshly copied version pays for it: on a fast computer, which still has the files in memory from the copying, the board shows some 170 ms later.

## A window that nobody sees

On Windows and Linux a page of the app rests while its window is minimized, as in 0.74.0. The browser hides the page's own window on Windows, and on Linux says of it that it
is minimized (`rest` in `helper/system.rs`). The page then
hears that it is hidden and draws nothing, and its scripts go on. Browser panes keep drawing, because an agent may work in them. So do the pages of a window that opens in the
background, such as a preview (`keep_drawing` in `crates/main/browser/app-window/src/page.rs`).

A window that others cover whole rests the same way, a second after it was covered. One that has just opened first draws for ten seconds (`cover.rs` of `app-window`). Chromium cannot
say by itself that the page is covered: it looks at top windows alone, and the page's window lies inside the app's. So the app finds out. On Windows (`system/windows/covered.rs`):

- **When it looks.** Windows says when a window comes, goes, moves, or comes before or behind another one, and nothing asks in between. That a window moved is only heard of
  the programs whose windows cover ours, or lie in front of it while it is seen, and of ours while it is covered. While a program does such things all the time, the app looks every 150 ms at most and
  hears nothing between two looks. What a person does, such as minimizing a window, is looked at at once.
- **How far it looks.** From the first window down until it is known whether anything of ours is left. Under one large window that is the first step.
- **What covers.** The same as in Chromium: a window that is solid, no menu, and not see-through. The one with the keyboard is never covered. In doubt a window is seen.
- **Another desktop, the lock screen and a screen that is off** count as covered.
- **Its picture stays.** Chromium empties the window of a page that it hides. So a picture of the page is laid over it before (`win32/picture.rs` of `chromium`), for the taskbar's preview and for
  whoever shares the window. It takes the size of the window when that changes, and a press goes past it. It goes when the page has drawn again, or after half a second.

On Linux X11 says when nothing of a window is left to see (`system/linux.rs`). It says that only on a desktop without a compositor. Most desktops have one, and there the page draws on under
other windows. 0.74.0 hears the same and no more. A minimized window rests on each of them.

A script of ours that works in a covered window sets `KANGENTIC_DRAWS_COVERED=1` on Windows and Linux, and the page draws on. A minimized one rests all the same.

On macOS nothing of this runs yet.

## The side buttons of the mouse

Chromium goes back or forward by itself when a page leaves the release of a side button unhandled. The app takes that step too (the back and forward of a Browser
pane), and two steps would leave the wrong page. So each frame marks the release as handled (`STAYS_ON_SIDE_BUTTONS` in `helper/renderer.rs`), and only the app
goes back.

## How the browser ends

- **With the window.** The pages close first and the window after them. Chromium does not notice when the window around a page is gone, and would then
  keep its folder for five seconds more.
- **When the window's program is gone without a word,** the browser ends within a second.
- **A start in that time waits.** Two of Chromium cannot share a folder. The new one waits up to ten seconds for the last one.
- **A page that crashed** is loaded again. Chromium gives such a page the keyboard, and on Windows it brings the app to the front for that. So the browser locks the
  front until the page is there (`hold_front` in `helper/system.rs`).
- **When the browser itself ends,** the window's program waits at most 2 seconds until the core has heard of it, and
  ends with code 1. The core and the agents go on, and the next start opens a window on them.

## Where a checkout has it

`crates/main/browser/chromium/chromium.json` pins the version, and `Cargo.lock` the crate that belongs to it. `node scripts/port-chromium.mjs get` fetches Chromium's
files once for the computer, into the port's folder for tools.

On Windows `node scripts/port-chromium.mjs ready` builds the browser and lays it beside those files. A preview and the live updates call it by themselves. No
worktree has a copy of the 383 MB: each folder in `cef/browsers` holds links to the one copy, and `chromium-folder.txt` beside the app's program names the folder
to use. On Linux the browser is built with Cargo ([Developer guide](../contributing/developer-guide.md#quick-start)).

## What it cannot do

- **H.264, H.265 and AAC do not play,** because the published releases come without them. A page gets the browser's own error and the app shows no message.
- **A fix of Chromium comes with a new version of the app,** and not by itself.

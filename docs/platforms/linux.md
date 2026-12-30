---
type: Reference
title: Linux
description: "Linux-only behavior of the window: the Chromium of our own that draws it and the Browser panes, how the page gets its files and speaks with the app without a port, why the window is one of X11 on Wayland too, which page has the keyboard, and how that browser ends and starts again."
tags: [linux, chromium, x11, wayland, window]
sources:
  - resource: crates/app/src/own_browser.rs
  - resource: crates/app/src/window_crashes.rs
  - resource: crates/app/src/window_calls/gtk_message_box.rs
  - resource: crates/main/browser/app-window/src/
  - resource: crates/main/browser/chromium/src/app_side/window/frame.rs
  - resource: crates/main/browser/chromium/src/app_side/window/x11/frames.rs
  - resource: crates/main/browser/chromium/src/helper/own.rs
  - resource: crates/main/browser/chromium/src/helper/driven.rs
  - resource: crates/main/browser/chromium/src/helper/system.rs
  - resource: crates/main/browser/chromium/src/helper/system/linux_system/drops.rs
  - resource: crates/main/browser/chromium/src/bin/kangentic-chromium.rs
---
# Linux

## The browser of the window

The app brings its browser along. `kangentic-chromium` holds the Chromium Embedded Framework and draws the app's page and the
[Browser panes](../architecture/embedded-browser/browser-pane.md). Nothing of WebKitGTK is loaded, and the packages do not ask for it.

Tauri has no released way to do without WebKitGTK on Linux. So `crates/main/browser/app-window` stands in for its library `wry`: it makes the
window with GTK, puts a page of our Chromium into it, and answers what Tauri asks. The rest of the app uses Tauri as on the other systems.

- **No port.** The page's files and its messages go through the pipe between the window's program and `kangentic-chromium`. A port on this computer would let any
  program type into a terminal.
- **The debugging protocol listens nowhere.** Only the test container can open a port for it (`helper/driven.rs`).
- **The page has a profile of its own,** `kng-app`, in the folder of the panes. Cleaning up the jars of a project leaves it alone.
- **The board waits for no password.** Chromium keeps the cookies of the panes under a key from the desktop's keyring, and a closed keyring asks for its password. The
  app's own profile reads no cookies, so the board shows meanwhile. A pane waits.

## The window is one of X11

Chromium lays its pages into a window of X11. On a desktop with Wayland the app goes through XWayland, and it does not start on one without it. The choice is made in
the program (`before_windows` in `crates/app/src/own_browser.rs`) and not with `GDK_BACKEND`, which every shell and agent would inherit.

The page fills the window, so GTK never sees the mouse. The title bar and the edges are a window without a picture that lies over the page
where the page says so, and the window manager moves and resizes from there.

## Which page has the keyboard

A window manager gives the keyboard to the app's window and knows no page in it. The page that was pressed or that the app gave the keyboard last takes it from
there, the app's own page or a pane (`latest_of` in `helper/system.rs`). A page never takes it while another program has it.

A window manager does that at each press, also in a window that has the keyboard already. The page would lose it for a moment, which ends a drag and makes a field
save that was only clicked into. So the window asks for the keyboard only while it is not the active one (`made` in `system/linux.rs` of `app-window`).

## What another program drags over the app

A file manager talks to the app's window, the outer one, and knows nothing of Chromium's windows in it. So that window names another one with `XdndProxy`, which
belongs to the browser. It hands each word to the page under the mouse, and the page's answers back (`helper/system/linux_system/drops.rs`). Panes take drops the
same way.

## Message boxes

A question of the app is a box of GTK over the window, as in Electron (`window_calls/gtk_message_box.rs`), and needs no other program. The window, its page and its panes take no input
until it is answered. The choice of a file or folder goes through the desktop's portal, or through `zenity` on a desktop that has none.

## What its processes are called

Chromium makes the process of a page out of one that waits (`--type=zygote`), and then writes the new name over the words that the program was started with.
So `kangentic-chromium` hands on the words where the system put them and not a copy. The app's list of its processes and the checks tell a page by them.

## How the browser ends

- **With the window.** The pages close first and the window after them. Chromium does not notice when the window around a page is gone, and would then
  keep its folder for five seconds more.
- **When the window's program is gone without a word,** the browser ends within a second.
- **A start in that time waits.** Two of Chromium cannot share a folder. The new one waits up to ten seconds for the last one of the same name.
- **A page that crashed** is loaded again. **When the browser itself ends,** the window's program waits at most 2 seconds until the core has heard of it, and
  ends with code 1, as on Windows. The core and the agents go on, and the next start opens a window on them.

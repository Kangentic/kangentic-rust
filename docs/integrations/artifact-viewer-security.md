---
type: Reference
title: Artifact viewer security
description: "How the Artifacts view keeps a page an agent wrote, or a web page snapshot, contained: the loopback server's path tokens and Host check, the content security policy on every file, sandboxed board frames, and the browser pane the viewer runs in."
tags: [artifacts, security, csp, sandbox, loopback]
sources:
  - resource: crates/main/artifacts/src/server.rs
  - resource: crates/main/artifacts/src/server/site.rs
  - resource: crates/main/artifacts/src/server/request.rs
  - resource: crates/shared/content/src/artifacts/viewer_protocol.rs
  - resource: crates/main/artifacts/src/board_script.rs
  - resource: crates/main/artifacts/src/scripts/board-height-reporter.js
  - resource: crates/main/artifacts/src/scripts/board-gestures.js
  - resource: crates/renderer/artifact-page/src/viewer.rs
  - resource: crates/renderer/artifact-page/src/viewer/live_press.rs
  - resource: crates/renderer/components/artifacts/src/artifacts/view/artifact_viewer_frame.rs
  - resource: crates/main/startup/src/windows/guest.rs
---
# Artifact viewer security

A local artifact is HTML that the app did not write. An agent wrote it, or it is a snapshot of a
web page someone pasted a link to. The Artifacts view shows it without letting it reach the
network, another artifact, the app, or the user's sign-ins. Four layers do that, and each holds on
its own. What an agent can save is in [Artifact tools](mcp-server/artifact-tools.md).

## The loopback server

`ArtifactServer` (`crates/main/artifacts/src/server.rs`) is an HTTP server of the core's own,
separate from the MCP server. It shares no token and no origin with it. What it answers is in
`server/site.rs`.

- It binds `127.0.0.1` on a free port the first time a view asks for a URL, so a launch that opens
  no artifact never starts it. The quit path closes it without waiting, which drops every
  connection.
- Every artifact is reached through a 48-character hex token of 24 random bytes, registered in
  memory for this launch and keyed by project, task and artifact. A path is
  `/a/<token>/<v3|original>/<file>`. Nothing answers without a token but the viewer page itself
  (`/viewer/...`). A delete drops the token and its cached files.
- `/d/<token>/<v3>` answers a version's digest: `{ "files": { "<path>": "<SHA-256>" } }`, with
  `null` for a file that could not be read. The viewer page reads it to tell which boards a version
  change left alone ([Artifact tools](mcp-server/artifact-tools.md)). It names files and hashes and
  no content, needs the same token, never answers for the Original, and is sent `no-store` with no
  CORS header. A board cannot read it: its origin is opaque and its policy allows no `fetch`.
- `parse_artifact_request_path` decodes the path once and answers an unsafe file with a 404:
  `is_safe_relative_file` (`crates/shared/content/src/artifacts/canvas_manifest.rs`) refuses a `.` or `..` segment, a leading
  slash, a backslash or colon, and a Windows device name. A malformed path or a bad percent escape
  is a 404 too.
- `is_allowed_host` accepts only `127.0.0.1:<port>` and `localhost:<port>` in the `Host` header and
  answers anything else with 403, so a page on another site that rebinds its DNS name to
  `127.0.0.1` cannot read through it.
- Every response carries `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. An
  artifact's file also carries `Access-Control-Allow-Origin: null`, the origin of a sandboxed
  page, because a web font or a module script beside it loads only with that. The viewer's files and
  the digest carry no CORS header, and carry `Cross-Origin-Resource-Policy: same-origin`.

## The policy on every file

An artifact's HTML is served with `artifact_file_csp`:

```
default-src <origin> 'unsafe-inline' data: blob:
script-src <origin> 'unsafe-inline' 'unsafe-eval' data: blob:
connect-src 'none'
form-action 'none'
frame-ancestors <origin>
sandbox allow-scripts
```

- `connect-src 'none'` blocks `fetch`, XHR, WebSocket and EventSource to anywhere, this server
  included. Images, styles and scripts load only from this server's origin, so a page can use the
  files an agent kept beside it and nothing from the web.
- `sandbox allow-scripts` gives the document an opaque origin. Its scripts run, but it cannot read
  another artifact, the viewer, or anything else the port serves, and it cannot open a window.
- `frame-ancestors` lets only the viewer frame it.
- The server is named by its origin, never `'self'`: a sandboxed document's origin is opaque, and
  engines differ on what `'self'` matches there.

A PDF gets `artifact_pdf_csp` instead, with no `sandbox` directive, because a browser's own PDF
viewer does not run in a sandbox. It is still sent as `application/pdf` under `nosniff`, so it never
runs as HTML, and only the viewer may frame it.

The viewer page itself is the app's (`crates/renderer/artifact-page`) and gets `VIEWER_CSP`: everything from
its own origin, `wasm-unsafe-eval` for scripts because the viewer is WebAssembly, and
`frame-ancestors 'none'`.

A board's own policy does not stop its frame from navigating to a link it holds. The viewer page's
policy has `frame-src 'self'`, which a browser applies to a frame's navigation too. No test of the
app drives that.

## Board frames

The viewer lays each board out as an `<iframe sandbox="allow-scripts">` with no `allow-same-origin`,
inside one transformed layer. Because the board's origin is opaque, the viewer cannot read its
height. The server adds a short script to every HTML file it serves (`board_height_reporter`) that
posts the document's height (flagged when it changed while the frame's height stayed), the color that
fills it, that its load has drawn (`kngBoardPainted`), and the canvas gestures a live board takes over
(middle-drag pan, Ctrl+wheel zoom, Escape, the mouse back button), to the server's origin only. The
viewer matches each message to the frame that sent it and takes a gesture only from the board that is
live. A board that forges a pan, a zoom or a back moves only the view. One that forges Escape can do
what Escape does there: drop a drag, close the Timeline or an open menu or dialog, clear a note typed
at a waiting mark, turn the lit tool off, and leave the board. An Escape the viewer passes on from a
board is marked `fromBoard`. The view ignores that one while a field in the app has the keyboard, and
it never closes a window. A color must be one `CSS.supports` accepts, at most 80 characters, and is
set as the background color of that board's own box and nothing else. Opened on its own, with no
parent, the script does nothing.

The viewer sends a live board one kind of message. While Draw or Select is on, a click on the live
board goes to its script as a point, a click count, a deadline and an id (`kngPress`), with `focused`
set when it asks again after the viewer focused the frame for a field. The script takes it only from
the page around it and only before the deadline. It answers whether a control is there and whether it
is a field (`kngPressed`), then presses that control. A field in a board without the focus is answered
but not pressed until the second ask. The viewer takes an answer only from the board it asked, and
only for a click still waiting. A board that lies about one can keep a click on itself from being
picked, or get the keyboard focus that click would have given a field. A published page has none of
this.

Marking a board runs in the core, because the viewer page cannot reach into a sandboxed board
either. `pick_board_element` (`crates/main/artifacts/src/canvas/board_pick.rs`) finds the board's frame
below the viewer page and runs the script in it.

## The viewer's pane

The Artifacts view shows the viewer in a browser pane of its own, in the profile
`ARTIFACT_VIEWER_PARTITION` (`kng-artifacts`). It is never a task's browser profile, so a board
shares no cookie or sign-in with the task's Browser pane. The core tells it apart by that name, so
it gets no pane shortcut and zooms its own canvas. 0.74.0 kept this profile in memory. The app
keeps it on disk, like every browser profile. A board has no storage of its own, but the profile's
HTTP cache is on disk too, so a version's files can stay there after the app quits or the artifact is
deleted. Their addresses hold that launch's token.

The page runs in the process sandbox of [Chromium](../platforms/chromium.md). On Linux an install script gives that sandbox its mode. Nobody has checked it yet on
an Ubuntu whose AppArmor limits such sandboxes.

A pane is not the app's window, and the page in it gets no way to talk to the app:

- The only message the pane takes from a page's process is that its document is ready.
- It asks for permissions as any Browser pane does. It may write to the clipboard and may not read
  it, and camera, microphone, location and notifications are refused.
- It may open no window, and may go only to `http` and `https` addresses.

The page of the app talks to the viewer by running scripts in the viewer's main frame
(`window.__kngViewer`), and gets events back through a long poll (`__kngViewer.next()`). A board's
`postMessage` reaches only the viewer page, so no board can send the app a message of its own.

A link shown live is the one exception to all of the above, on purpose: it is the real site, in the
task's own browser profile, so a sign-in works. It is a separate page (`LiveLinkPage`), shown only
while live: when someone presses Play on a link Original, or opens a link that can't be copied as
they are signed in.

# The Browser pane, and what draws the app

- `chromium` is the Chromium that comes with the app, and `app-window` puts the app's own windows into it.
- `pane` is a Browser pane in the window, and `pane-link` the same pane as the core sees it.
- `window-panes` has the panes in the windows of the app, and the windows that their pages open.
- `sessions` knows whose pane it is, what an agent may do in it, and keeps its cookies, downloads and crashes.
- `cdp` drives a page: it clicks, types, reads and takes pictures for the agent's browser tools.

A tool that touches a page goes through `with_guest` in `sessions/src/drive/pane_driver.rs`, which checks the rights and shows the user that an agent is at work.

More: [Embedded browser](../../../docs/architecture/embedded-browser/index.md) and [Chromium](../../../docs/platforms/chromium.md).

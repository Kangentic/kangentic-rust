# The parts of the app

A crate for each: `board`, `backlog`, `sidebar`, `browser`, `terminal`, `conversation`, `workflows`, `stats` and so on. [`dialogs`](dialogs/README.md) has what opens over them, the window of a task included, and
[`settings`](settings/README.md) has the frame of the settings and their tabs.

Buttons, menus, tooltips, pickers and dialogs are in `common`. Take them from there, because a control of your own lacks what these have learned, such as a menu
that is not cut off by a scrolling list.

`command-bar` is the Command Terminal.

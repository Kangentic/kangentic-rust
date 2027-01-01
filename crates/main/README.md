# Behind the window

The app without its screens. Most of it runs in the core, the process that goes on when the window closes. The terminals, the search and the dictation have processes of
their own, which the core starts.

| You want to change | Look in |
|---|---|
| How an agent is found, started and read | [`agent`](agent/README.md) |
| How the app knows that an agent works or waits | [`activity-engine`](activity-engine/README.md) |
| What happens when a card moves | [`transition-engine`](transition-engine/README.md), `automations`, `workflows` |
| Terminals | [`pty`](pty/README.md) |
| Worktrees, branches, diffs | [`git`](git/README.md), and `pr` for pull requests |
| What is stored | [`db`](db/README.md), and `config` for settings and `kangentic.json` |
| The Browser pane | [`browser`](browser/README.md) |
| Search and the Knowledge Graph | [`retrieval`](retrieval/README.md) |
| Importing from Jira, GitHub and others | [`boards`](boards/README.md) |
| Projects on an SSH host | [`remote`](remote/README.md) |
| The phone app | [`mobile-bridge`](mobile-bridge/README.md) |
| What a screen can ask | [`ipc`](ipc/README.md) |

`core` connects all of it and answers the page. `program` is what each process knows of itself, such as its data folder. `app-access` is what any part
asks of the app itself. `window` has the windows as the core works with them, and `window-link` what the core and the window's program say to each other. The other folders are one crate each, and the `description` in its `Cargo.toml` says what it does.

Only some crates in `agent` may decide anything by the name of an agent. [`agent`](agent/README.md) names them.

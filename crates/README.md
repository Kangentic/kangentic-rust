# The app

Everything the app is made of, one Rust crate for each subject.

| Folder | What is in it |
|---|---|
| [`app`](app) | The program: its window, the page with every screen, and the commands `live`, `preview` and `package` |
| [`main`](main/README.md) | What runs behind the window: git, terminals, agents, databases, the MCP server |
| [`renderer`](renderer/README.md) | The screens |
| [`shared`](shared/README.md) | What the screens and the code behind them both use |
| [`libraries`](libraries/README.md) | Parts that know nothing of the app, such as the terminal's view or the charts |
| [`protocol`](protocol) | What a paired phone and the desktop say to each other |
| [`artifact-viewer`](artifact-viewer) | The page that shows a saved artifact, and the table of all messages between a screen and the core |
| [`devtools`](devtools/README.md) | The server that lets an agent look into a running app, in development builds only |
| [`port-tools`](port-tools/README.md) | What tests, measures and checks. Nobody installs any of it |

A folder with a `Cargo.toml` is a crate, and its `description` says what it does. Most tests lie in the crate they test. Those of the whole program are in `port-tools`.

To follow the app from its start, read [System overview](../docs/architecture/system-overview.md), then `app/src/main.rs` and `main/core/src/lib.rs`.
The [developer guide](../docs/contributing/developer-guide.md) has every folder, and [Working on the Rust app](../docs/contributing/rust-app.md) how to build and test.

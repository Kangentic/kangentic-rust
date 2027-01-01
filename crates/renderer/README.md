# The screens

The page of the app, written with Dioxus and compiled to WebAssembly.

- `kit` has the look, the icons and the way to the core. Every screen begins with it.
- [`components`](components/README.md) has the screens, a crate for each part of the app.
- [`stores`](stores/README.md) has the state behind them.
- `hooks` and [`utils`](utils/README.md) are behavior that several screens share.
- `window-manager` opens, tiles and closes the windows inside the app, and `pop-out` has the ones that open on their own.
- `artifact-page` is the page that shows a saved artifact, in a frame of its own.
- `app` is the root of the page: how it handles an error, and what holds the terminals. `crates/app/src/screen` puts everything together.

A screen shows what it can at once and asks the core beside that. It never opens a file or starts a program.

`cargo run -p kangentic-app -- live --pages kangentic-<crate>` shows the screens of one crate with made-up data. More: [Renderer](../../docs/architecture/renderer/index.md).

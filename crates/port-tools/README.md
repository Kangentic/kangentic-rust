# Tests, checks and measurements

Nobody installs any of this.

- `screen-tests` plays the app's page in a browser, and with a mock agent the whole program.
- `running-agent` tests real terminals and processes with mock agents. It runs in the test container only.
- `repo-tools` is `cargo tools`: it checks the docs, the licenses, and that a commit shows nothing private.
- `port-fixtures` and `quiet-sessions` are helpers that the tests of other crates use.
- `library-features` keeps one set of features for the libraries that most crates need, so that Cargo compiles each only once.
- `demo-page` is the page of the web demo, `spec-page` the one that the screen tests play, and `box-window` stands in for the window in the container.
- `speed-kit`, `speed-pages` and `page-counters` measure, `page-patch` makes live updates small, `preview` is what a preview knows and serves, and `symbols` turns the addresses of a crash into names.

More: [Working on the Rust app](../../docs/contributing/rust-app.md#tests).

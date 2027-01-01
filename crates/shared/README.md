# Used on both sides

- `types` has the names of all messages, the settings with their defaults, and the rows of the databases.
- `domain` has rules that several parts ask, such as when an agent counts as busy. No input, no output.
- `content` has lists: shortcuts, automations, artifact platforms.
- `window-api` has the table of all messages between a screen and the core.
- `error-reporting` says what a report of an error may hold, and which errors are not worth one.
- `run-guard` keeps the app away from the data of an installed Kangentic.
- `i18n` has the texts in 15 languages, and how each writes numbers and dates. The build stops at an English text that is not there.
- `core-link` carries messages between a window and the processes that outlive it, and `app-link` has what the page, the window and the core say to each other beside the other messages.

What the page uses has to compile for WebAssembly, so there are no files, threads or programs in it.

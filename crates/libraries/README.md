# Parts without the app

What a web page would take from npm: a terminal's view, a diff editor, dragging, charts, Markdown, a canvas for workflows, long lists. Beside them lie the MCP server,
the matching of globs, and a driver for the tests in a browser.

None of them knows a store, a setting or a message of the app. Whoever uses one hands these in, so each could be used elsewhere. The `README.md` of a part says what it
stands in for and where it differs.

All lines of a part are run by its own tests. `node scripts/port-own-parts.mjs <part>` names one that is not, and `node scripts/port-page-tests.mjs <part>` plays its page in a browser.

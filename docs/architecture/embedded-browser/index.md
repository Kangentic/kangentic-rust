# Embedded browser

## Behavior

* [Embedded browser pane](browser-pane.md) - Which browser draws the Browser pane on each system and how a page is held apart from the app, how cookie jars are keyed per task, how numbered annotations (selected elements and drawings, each with a note) are drawn into the page, saved as a draft and sent as one XML-tagged prompt through the paste engine, how agents drive the pane with kangentic_browser_* tools, and its settings, limits and zero-quota preview.

## Decisions

* [Embedded browser decision log](decision-log.md) - Decisions 1 to 58 behind the Browser pane, cited as decision N from source comments: task-keyed and identity cookie jars, popups, downloads and permissions, agent focus and drive rules, dictation into the pane, offscreen lanes, viewport mechanisms, the user agent, the deny hook that makes it the only browser an agent drives, the Command Terminal's pane, annotations drawn into the page, why an agent opens the pane, passkeys on an agent's page, a page that stops or closes itself, a tool that only reads leaving the pane to the user, a passkey autofill request kept silent, a Design agent's hidden page of its own, closing a page nobody sees after 30 idle minutes, and no driver on a page only a person uses.

# The settings

- `panel` is the frame: the list of tabs (`settings_tabs.rs`), the list of settings that the search goes through (`settings_registry.rs`), the cards and rows a tab is built
  from, the accounts and the hotkeys.
- `tabs` has the tabs, one file for each.

A new setting gets its entry in `settings_registry.rs` and its row in the file of its tab. More: [Settings panel](../../../../docs/settings/settings-panel.md).

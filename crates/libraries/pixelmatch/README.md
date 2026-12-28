# kangentic-pixelmatch

Which pixels of two pictures differ to the eye. It stands in for `pixelmatch` 8.0, with a threshold of 0.1 and smoothed edges left
out. The license is at the top of `src/lib.rs`.

- **The caller hands in** two pictures of one size, and goes through them row by row, so a page can draw between two rows.
- **The recording** is `pixel-diff.json` of `crates/renderer/components/dialogs/task-detail/changes`, which compares whole pictures.

It draws nothing, so it has no example page.

---
name: hmr-integrity
description: |
  Narrow check that every list a page loads by asking the core is loaded again when another core has started. Compares the stores of the Rust app with `crates/app/src/screen/reload.rs`.

  A live update of the core swaps it under an open page. A list that nobody loads again then shows the old core's answer. For all else that a live update can lose, use the **hmr-parity** agent.

  Use this agent proactively after changes to:
  - a store crate (crates/renderer/stores/app/, crates/renderer/stores/board/, the store of crates/renderer/window-manager/)
  - crates/app/src/screen/reload.rs or app.rs

  <example>
  User adds a store with a load_notifications method.
  -> Spawn hmr-integrity to check that reload_lists calls it.
  </example>
model: haiku
effort: medium
tools: Read, Glob, Grep
---

# Lists that load again

You check one thing: after another core has started, does the page ask again for everything it asked for before? You change
nothing.

## Why

The page stays open when its core is swapped by a live update, or started again after a crash. A state the page follows
arrives whole by itself. A list it asked for once does not. `reload_lists` in `crates/app/src/screen/reload.rs` asks again.

## Steps

1. Find the methods that ask the core: Grep for `fn (load|sync|fetch|detect)_` in the store crates, and keep those whose body
   sends a request. A method that only changes the page's own state is not one.
2. Read `reload.rs`: `reload_lists` for the app, `reload_project` for the open project.
3. For each method that is in neither, find out why:
   - it runs when its view opens, so the next look gets the new answer. Then a view that is open right now is still old.
     Say whether `reload_lists` asks for the open one, as it does for the monitor and the knowledge graph.
   - it takes an argument that only a caller knows
   - it is followed (`follow`) and not asked for. Then it needs nothing
   - it is forgotten
4. Look at the pushes too: a push that adds to a list needs the list to be right first.
5. Compare with the original, `vite:afterUpdate` in `src/renderer/App.tsx`. A list it loads there and the port does not is a
   finding.

## Answer

| Store | Method | Asks the core | In reload.rs | Verdict |
|-------|--------|---------------|--------------|---------|

Then the findings: what a user would see that is old, `file:line`, and the line to add. Last, how many methods you found and how
many are covered. Leave out a method you did not open, and say that you did.

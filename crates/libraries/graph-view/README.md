# kangentic-graph-view

Points in space with lines between them, on WebGL. It stands in for three.js 0.188 and camera-controls 3.1, with only the part of
them that the knowledge graph needs.

- `camera` and `controls` turn and move the view, `pick` finds the point under the pointer, `draw` and `web` paint.
- **The caller hands in** points, lines and colors.
- **The recordings** in `fixtures/` hold what both libraries answer. Play them with
  `node scripts/port-record.mjs crates/libraries/graph-view/fixtures/record.ts`.
- **Example page:** it draws nothing by itself, so look at it in the knowledge graph:
  `cargo run -p kangentic-app -- live --pages kangentic-ui-knowledge-graph`.

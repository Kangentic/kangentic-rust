# kangentic-graph-view

Points in space with lines between them, on WebGL. It stands in for three.js 0.188 and camera-controls 3.1, with only the part of
them that the knowledge graph needs.

- `camera` and `controls` turn and move the view, `pick` finds the point under the pointer, `draw` and `web` paint.
- **The caller hands in** points, lines and colors.
- **In the app:** `cargo run -p kangentic-app -- live --pages kangentic-ui-knowledge-graph` shows the graph.

## Tests

- `examples/original` is a page of three.js and camera-controls, and `examples/pages` the same one of this part. Both draw
  `examples/scene.json` with `examples/shaders`. `tests/page` plays with both in a browser, with a mouse, fingers, a pen
  and the wheel. Chromium draws with its own program there and not with the graphics card, so the pictures are compared
  pixel for pixel.
- `tests/recorded.rs` compares the plain functions with `fixtures/record.ts`. With `PORT_SAMPLES=3000` it makes a long
  random run. Record again without it afterwards.
- `tests/any.rs` hands in values no view should get. `PROPTEST_CASES=30000` makes it a long run.

## Not as in the libraries

- `from_css` reads `#rrggbb`, `rgb()` and `rgba()`, which is all a canvas ever writes. three.js also reads `#rgb`, percents,
  `hsl()` and names.
- `GlSurface::write` leaves numbers out when they are for no layer, for no attribute or not as many as before.
- A canvas with no size at all gives another place for a drag, because the libraries divide by zero there. Nobody can
  press on such a canvas.

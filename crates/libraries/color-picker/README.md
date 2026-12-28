# kangentic-color-picker

A square and a bar to pick a color with. It stands in for the `HexColorPicker` of `react-colorful` 5.9.0 and is ported from it
(LICENSE-react-colorful), with the same markup, styles and answers.

- **The screen hands in** the color as a text like `#3b82f6`, what happens when it changes, and a class for its size.
- **The recording** of its markup is in `crates/renderer/components/backlog`, together with the menu that shows it.
- **Example page:** the labels menu of `cargo run -p kangentic-app -- live --pages kangentic-ui-backlog`.

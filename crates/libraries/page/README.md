# kangentic-page

What a component asks of the page, and what React gives it for that: an element to measure (`useRef`), listeners, timers,
frames, and effects with a list of dependencies (`useEffect`).

It stands in for the hooks of React and the parts of `react-dom` that dioxus has no match for. It knows nothing of the
app. `ui-kit`, `ui-common` and `ui-stores-board` hand its parts on under the names the screens use.

- An effect has one list of endings for each component, shared through its context. So `use_effect_on` is here once, and never
  copied: with two copies the ends of one component's effects would run in another order.
- Its tests are in `crates/renderer/stores/board/tests/screen.rs`, together with the stores that the effects follow.

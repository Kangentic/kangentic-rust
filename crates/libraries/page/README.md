# kangentic-page

What a component asks of the page, and what React gives it for that: an element to measure (`useRef`), listeners, timers,
frames, and effects with a list of dependencies (`useEffect`).

It stands in for the hooks of React and the parts of `react-dom` that dioxus has no match for. It knows nothing of the
app. `ui-kit`, `ui-common` and `ui-stores-board` hand its parts on under the names the screens use.

- An effect has one list of endings for each component, shared through its context. So `use_effect_on` is here once, and never
  copied: with two copies the ends of one component's effects would run in another order.
- `tests/page/` compares it with React in a browser, and `src/without_a_page.rs` holds what a browser does not show. The
  stores that the effects follow are tested in `crates/renderer/stores/board/tests/screen.rs`.

## Where it differs from React

The order of effects across a drawing is not React's, and screens are written for the order here.

- The effects of a component that goes away end from the last to the first. React ends them from the first.
- When the effects of several components run again, each component ends its own and starts them. React ends all of the
  drawing first.
- An effect that changes what is drawn can have the component drawn again, and its effects run, before the others of the
  first drawing had their turn.

# kangentic-browser-page

A page in Chromium for tests. It stands in for Playwright: it finds, clicks, fills, types and waits with the same answers. No Node and no
other program stands between it and the browser. Below it is the engine in `vendor/rustwright-core`.

```rust
let browser = Browser::launch(&Launch { program: Some(chromium), ..Launch::default() })?;
let page = browser.new_context(ContextOptions::default())?.new_page()?;
page.goto("http://127.0.0.1:4000", limit)?;
page.click("internal:role=button[name=\"Save\"i]", Click::default(), limit)?;
page.expect("css=.toast", &Check::Visible, false, limit)??;
```

- **The caller hands in** the program of Chromium, each selector as Playwright writes it, and how long a step may take. A step without a
  limit, such as a key or a new size, is one command to the browser, which gets 30 seconds. It has no test runner and no idea what the page shows.
- **The names are those of Playwright for Python,** where it has the function.
- **An assertion has two kinds of failure.** `Err(Error)` says that it could not look. `Ok(Err(Unmet))` says that it looked, and what it saw.
- **What has no function here goes through the DevTools protocol:** `page.send(..)` for a command, and `page.hear(..)` for its events, such as the
  pictures of what is drawn.
- **It sends nothing.** The engine can tell its makers that it was started. That part is a feature that is off here, and a test holds it.
- **A function gets the window of its element.** In a frame `window` and `document` are the frame's own. A place is always one on the whole page.
- **Two frames for one name are an error,** also for a count, where Playwright takes the first of them.
- **`page.clock()` stops and moves the time of a page:** its date, its timers and its frames. It is Playwright's own clock, `src/clock.js`. It has to
  be installed first. A frame that was there before keeps its time, and one that is loaded later hears of no step after its own start. Playwright
  moves all frames.
- **`page.route(..)` answers in place of a server,** and `page.on_request(..)` hears what is asked for. A frame of another site has a process of
  its own, and its requests are not heard. An answer says the type and the length of its content and nothing else, so a page of another address may not read
  it. Playwright adds the headers that allow it.
- **It has no** dialogs and no uploads yet.

## Playwright is the judge

`fixtures/answers.json` has what Playwright 1.66.1 answered to 6,214 questions about the pages in `fixtures/`: what a selector finds, how an element is
called and described, which assertion holds, where a click lands and which events the page hears, and the same inside of frames, of the page's own site
and of another one. It also has what time it is after a clock was moved, and what a request gets.
`tests/answers.rs` asks this crate the same. Many of the questions have to fail, so a crate that says yes to everything does not pass. They were
recorded on Windows. Another system has other fonts, so there the place of a click inside an element does not count,
and the menu of a right click comes before the button goes up.

`npx playwright test --config crates/libraries/browser-page/fixtures/playwright.config.ts` records them again. Do that with each new version of
Playwright, and never edit the recording by hand.

`cargo test` needs a Chromium that `npx playwright install` left here, or the one that `BROWSER_PAGE_CHROMIUM` names. Without one it asks nothing,
says so in a line, and passes. The program of the screen tests asks the same questions, and does not start without a browser.

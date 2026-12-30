//! The terminal, the diff viewer, the charts, the graph, the canvas and the dragging of this app are its own parts. Each says when something
//! in it went wrong that should not happen, and goes on.
//!
//! These cases have the browser refuse what a part asks of it. They look for one report with the name of the part, the word for the fault
//! and nothing else. What the refusals say, and what the user wrote, is not in it.
use serde_json::{Value, json};

use crate::app::{WINDOW, mark_first_output, open_app};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::fire_session_data;
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[
    (
        "a terminal says that its letters did not reach the graphics card, and once only",
        refused_letters,
    ),
    (
        "a terminal without a graphics card says that a frame was not drawn and that a new color was not taken in",
        frame_and_color,
    ),
    (
        "a terminal that lost the graphics card says that there is no other canvas to go on with",
        no_other_canvas,
    ),
    (
        "the graph says that a shader does not build",
        refused_shader,
    ),
    (
        "the graph says that it could not be put on a graphics card that came back",
        graph_not_rebuilt,
    ),
    (
        "the diff viewer says that a character was not measured and that the bar between the texts did not come",
        diff_viewer,
    ),
    (
        "dragging says that it cannot read where an element was moved to, and the card still moves",
        dragging,
    ),
    (
        "a chart says that it could not measure its labels",
        chart_labels,
    ),
    (
        "the canvas of a workflow says that one of its cards has no name",
        nameless_card,
    ),
]);

const SEED: &str = include_str!("seeds/parts_tell_faults_rust_only.js");
const SESSION: &str = "sess-parts";
/// The card whose agent runs.
const CARD: &str = "Fix Acme billing";
/// A card that can be dragged. The other one belongs to a workflow that runs.
const FREE_CARD: &str = "Tidy Acme invoices";
/// The page also tries the graphics card on canvases that nobody sees. This is the one of the graph.
const GRAPH: &str = r#"[data-testid="knowledge-graph-body"] canvas"#;

/// Opens the board and writes down every report of the page.
#[track_caller]
fn launch(switches: &'static [&'static str]) -> Page {
    let how = Open {
        switches,
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[SEED]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(15_000);
    page.wait_for_function(
        "() => Boolean(window.__kangenticTestModules?.rendererFailure)",
        Value::Null,
        30_000,
    );
    page.evaluate(
        "() => {
          window.__reports = [];
          window.__kangenticTestModules.rendererFailure.setRendererFailureSink((error, tags, _contexts, fingerprint) => {
            window.__reports.push({ message: error.message, tags, fingerprint });
          });
        }",
    );
    page
}

#[track_caller]
fn reports_of(page: &Page, part: &str) -> Vec<Value> {
    page.read(
        "(area) => window.__reports.filter((report) => report.tags.area === area)",
        part,
    )
}

/// The part told these faults, each once and in fixed words. They stand here in the order of the alphabet.
#[track_caller]
fn expect_faults(page: &Page, part: &str, faults: &[&str]) {
    let told = || {
        let mut told: Vec<String> = reports_of(page, part)
            .iter()
            .map(|report| report["tags"]["op"].as_str().unwrap_or_default().to_owned())
            .collect();
        told.sort();
        told
    };
    poll(told).timeout(15_000).to_be(faults);
    for report in reports_of(page, part) {
        let fault = &report["tags"]["op"];
        let word = fault.as_str().unwrap_or_default();
        assert_eq!(
            report,
            json!({
                "message": format!("Handled {part}_{word} failure: Error"),
                "tags": { "source": "renderer", "area": part, "op": fault, "error_name": "Error" },
                "fingerprint": ["renderer", part, fault, "Error"],
            })
        );
    }
}

#[track_caller]
fn open_task(page: &Page) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .get_by_text(CARD)
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
}

/// Opens the terminal of the task and writes into it until it has the text. What comes while it takes its first text in is dropped.
#[track_caller]
fn open_terminal(page: &Page) {
    open_task(page);
    mark_first_output(page, SESSION);
    page.get_by_test_id("task-detail-dialog")
        .locator(".xterm-screen")
        .wait_visible(10_000);
    poll(|| {
        fire_session_data(page, SESSION, "acme line\r\n");
        page.evaluate_with(
            "(session) => window.__kangenticTerminalGridRows?.(session)[0]?.viewportRows
              .some((row) => row.includes('acme line')) ?? false",
            SESSION,
        )
    })
    .timeout(10_000)
    .to_be(true);
}

fn refused_letters() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.evaluate(
        "() => { WebGL2RenderingContext.prototype.texSubImage2D = () => { throw new Error('acme'); }; }",
    );
    open_terminal(&page);
    expect_faults(&page, "terminal_view", &["glyphs_refused"]);
    // Each of these draws again, and fails again.
    for letter in ["q", "w", "z"] {
        fire_session_data(&page, SESSION, &format!("{letter}\r\n"));
    }
    poll(|| {
        page.evaluate(
            "() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))",
        )
    })
    .to_be(true);
    expect_faults(&page, "terminal_view", &["glyphs_refused"]);
}

fn frame_and_color() {
    set_timeout(45_000);
    let page = launch(TERMINAL_TEXT);
    open_terminal(&page);
    page.evaluate(
        "() => {
          CanvasRenderingContext2D.prototype.putImageData = () => { throw new Error('acme'); };
          CanvasRenderingContext2D.prototype.drawImage = () => { throw new Error('acme'); };
        }",
    );
    fire_session_data(&page, SESSION, "QWZ\r\n");
    expect_faults(&page, "terminal_view", &["frame_not_drawn"]);

    page.evaluate("() => { HTMLCanvasElement.prototype.getContext = () => null; }");
    // An agent gives the terminal another background, so every letter has to be drawn again.
    fire_session_data(&page, SESSION, "\u{1b}]11;#123456\u{7}");
    expect_faults(&page, "terminal_view", &["frame_not_drawn", "not_restyled"]);
}

fn no_other_canvas() {
    set_timeout(45_000);
    let page = launch(&[]);
    open_terminal(&page);
    page.evaluate(
        "() => {
          HTMLCanvasElement.prototype.getContext = () => null;
          for (const context of window.__contexts) context.getExtension('WEBGL_lose_context')?.loseContext();
        }",
    );
    expect_faults(&page, "terminal_view", &["no_canvas_left"]);
}

fn refused_shader() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.evaluate("() => { WebGL2RenderingContext.prototype.getProgramParameter = () => false; }");
    page.get_by_test_id("knowledge-graph-button").click();
    expect_faults(&page, "graph_view", &["shader_refused"]);
}

fn graph_not_rebuilt() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.get_by_test_id("knowledge-graph-button").click();
    page.get_by_test_id("knowledge-graph-body")
        .locator("canvas")
        .first()
        .wait_visible(10_000);
    poll(|| {
        page.evaluate_with(
            "(graph) => window.__contexts.some((context) => context.canvas.matches(graph))",
            GRAPH,
        )
    })
    .to_be(true);
    // The browser gives the card back only after everybody has heard that it is gone.
    page.evaluate_with(
        "async (graph) => {
          WebGL2RenderingContext.prototype.createProgram = () => null;
          const context = window.__contexts.find((made) => made.canvas.matches(graph));
          if (!context) throw new Error('The graph has no context');
          const card = context.getExtension('WEBGL_lose_context');
          const lost = new Promise((resolve) => context.canvas.addEventListener('webglcontextlost', () => resolve(), { once: true }));
          card?.loseContext();
          await lost;
          setTimeout(() => card?.restoreContext(), 0);
        }",
        GRAPH,
    );
    expect_faults(&page, "graph_view", &["not_rebuilt"]);
}

fn diff_viewer() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.evaluate(
        "() => {
          Range.prototype.setStart = () => { throw new Error('acme'); };
          const { appendChild } = Node.prototype;
          Node.prototype.appendChild = function (child) {
            if (child instanceof Element && child.classList.contains('monaco-sash')) throw new Error('acme');
            return Reflect.apply(appendChild, this, [child]);
          };
        }",
    );
    open_task(&page);
    page.get_by_test_id("changes-toggle").click();
    // Only a wide viewer has two texts and a bar between them.
    page.get_by_test_id("task-detail-maximize").click();
    page.get_by_test_id("changes-expand").click();
    page.locator(".monaco-diff-editor.side-by-side")
        .wait_visible(10_000);
    expect_faults(
        &page,
        "diff_editor",
        &["place_not_measured", "sash_not_shown"],
    );
}

fn dragging() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.evaluate(
        "() => {
          const { getPropertyValue } = CSSStyleDeclaration.prototype;
          CSSStyleDeclaration.prototype.getPropertyValue = function (name) {
            return name === 'transform' ? 'acme(1px)' : Reflect.apply(getPropertyValue, this, [name]);
          };
        }",
    );
    let target = page.locator(r#"[data-swimlane-name="Planning"]"#);
    let from = page
        .locator(r#"[data-swimlane-name="Executing"]"#)
        .get_by_text(FREE_CARD)
        .first()
        .bounding_box();
    let to = target.bounding_box();
    let (x, y) = (from.x + from.width / 2.0, from.y + from.height / 2.0);
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 10.0, y, 3);
    page.locator(".drag-overlay").wait_visible(5_000);
    page.mouse_move_in(to.x + to.width / 2.0, to.y + 80.0, 20);
    page.mouse_up();
    expect(&target.get_by_text(FREE_CARD).first()).to_be_visible();
    expect_faults(&page, "drag", &["transform_unreadable"]);
}

fn chart_labels() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.evaluate(
        "() => {
          const { setAttribute } = Element.prototype;
          Element.prototype.setAttribute = function (name, value) {
            if (this.id === 'recharts_measurement_span') throw new Error('acme');
            Reflect.apply(setAttribute, this, [name, value]);
          };
        }",
    );
    page.get_by_test_id("usage-stats-button").click();
    page.get_by_test_id("stats-page").wait_visible(10_000);
    expect_faults(&page, "charts", &["text_not_measured"]);
}

fn nameless_card() {
    set_timeout(45_000);
    let page = launch(&[]);
    page.evaluate(
        "() => {
          const { getAttribute } = Element.prototype;
          Element.prototype.getAttribute = function (name) {
            return name === 'data-id' ? null : Reflect.apply(getAttribute, this, [name]);
          };
        }",
    );
    open_workflow_on_page(&page, Some("Usage budgets"));
    expect_faults(&page, "flow_canvas", &["card_without_name"]);
}

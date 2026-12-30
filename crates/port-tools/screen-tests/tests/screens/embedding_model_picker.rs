//! The Knowledge Graph tab of the settings. One card has the switch, the local model that finds by meaning with its state, and the agent.
//! The other is the index, with a line for each source, and Rebuild. What each line can say has tests of its own. These look at how
//! the parts belong together.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded};
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Click, Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::must;

pub const FILE: File = File::free(&[
    (
        "Embedding model picker > lists the tiers and shows the Ready card when the model is cached",
        model_is_ready,
    ),
    (
        "Embedding model picker > shows download progress while the model is downloading",
        model_is_downloading,
    ),
    (
        "Embedding model picker > a model not on disk yet reads as Downloading at 0%, never as waiting",
        model_is_absent,
    ),
    (
        "Embedding model picker > a failed download tints the label, puts the warning before it, and keeps the model name neutral",
        download_failed,
    ),
    (
        "Embedding model picker > selecting a different model persists knowledgeGraph.localModel",
        picks_a_model,
    ),
    (
        "Embedding model picker > a stored retired model (bge-base) reads as the default: Granite selected, with its license",
        retired_base,
    ),
    (
        "Embedding model picker > a stored retired model (bge-large) reads as the default: Granite selected, with its license",
        retired_large,
    ),
    (
        "Embedding model picker > lists the acceleration options, defaults to Auto, and names the active backend",
        accelerations,
    ),
    (
        "Embedding model picker > selecting a different acceleration persists knowledgeGraph.acceleration",
        picks_an_acceleration,
    ),
    (
        "Knowledge Graph card > one switch holds the local model and the agent, and stays visible with its prerequisite",
        one_switch,
    ),
    (
        "Index card > lists every source on one line: the counts with a check, and the switchable two on by default",
        line_for_each_source,
    ),
    (
        "Index card > the switchable two wait on the Knowledge Graph, then an agent, and can be switched off while they wait",
        sources_that_wait,
    ),
    (
        "Index card > a running source keeps its line, with the share, the time left and a track",
        sources_that_run,
    ),
    (
        "Index card > a failed call tints its state word and puts the warning before its name; the rest stays neutral",
        call_failed,
    ),
    (
        "Index card > Rebuild runs at once when it would spend nothing",
        rebuilds_at_once,
    ),
    (
        "Index card > a second click while the plan is still being read starts no second rebuild",
        second_click_on_rebuild,
    ),
    (
        "Index card > Rebuild asks first when summaries were written with another model, naming none",
        rebuild_asks_first,
    ),
    (
        "Index card > Cancel on the Rebuild confirm closes it and rebuilds nothing",
        rebuild_cancelled,
    ),
    (
        "Knowledge Graph card on an Intel Mac > says the local model does not run there, with no switch and none of its rows, and leaves the Index alone",
        intel_mac,
    ),
    (
        "Knowledge Graph card on an Intel Mac > keeps the switch on Apple silicon, the same config otherwise",
        apple_silicon,
    ),
    (
        "Local model error state > shows the worker error detail when the local model is unavailable",
        unavailable_with_reason,
    ),
    (
        "Local model error state > falls back to the generic message when no worker error detail is available",
        unavailable,
    ),
    (
        "Local model error state > says the native runtime could not load, with the worker error detail",
        not_loaded_with_reason,
    ),
    (
        "Local model error state > says the native runtime could not load when no worker error detail is available",
        not_loaded,
    ),
]);

/// What the core says while the local model is `ready`, `downloading`, `absent` or in `error`.
fn status(state: &str) -> Value {
    let is_ready = state == "ready";
    let status = json!({
        "indexingEnabled": true,
        "semantic": if is_ready { "hybrid" } else { "downloading" },
        "model": {
            "id": "bge-small", "displayName": "bge small", "tier": "light", "approxSizeMb": 33, "dimensions": 384, "state": state,
        },
    });
    if is_ready {
        with(status, json!({ "activeBackend": "DirectML (GPU)" }))
    } else {
        status
    }
}

/// The same object with other fields.
fn with(mut object: Value, fields: Value) -> Value {
    if let (Value::Object(object), Value::Object(fields)) = (&mut object, fields) {
        object.extend(fields);
    }
    object
}

fn sources() -> Value {
    json!({
        "conversations": { "count": 1002, "percent": null, "minutesLeft": null },
        "tasks": { "count": 684, "percent": null, "minutesLeft": null },
        "commits": { "count": 2419, "percent": null, "minutesLeft": null },
    })
}

fn summaries() -> Value {
    json!({
        "written": 0, "finishedTasks": 674, "skipped": 0, "state": "idle", "retryInMs": null, "minutesLeft": null,
        "writtenWith": [], "choice": null, "awaitingRewrite": 0,
    })
}

fn code() -> Value {
    json!({ "state": "estimate", "files": 1488, "passages": 12186, "embedded": 0, "minutesLeft": 28 })
}

/// A model that is ready, and an index of this.
fn indexed(sources: &Value, summaries: &Value, code: &Value) -> Value {
    let index = json!({ "sources": sources, "summaries": summaries, "code": code });
    with(status("ready"), index)
}

/// All summaries were written with another model than the one that is chosen now.
fn written_with_another() -> Value {
    let summaries = with(
        summaries(),
        json!({
            "written": 674,
            "choice": { "agent": "claude", "model": "claude-opus-5-5", "effort": "low" },
            "writtenWith": [{ "agent": "claude", "model": "claude-sonnet-5-5", "effort": "low", "count": 674 }],
        }),
    );
    indexed(&sources(), &summaries, &code())
}

/// The app with the Knowledge Graph switched on.
struct App {
    page: Page,
}

impl App {
    #[track_caller]
    fn launch(status: &Value) -> Self {
        Self::launch_on("", status)
    }

    /// `computer` is a script that says which one it is.
    #[track_caller]
    fn launch_on(computer: &str, status: &Value) -> Self {
        let seed = fill(
            include_str!("seeds/embedding_model_picker.js"),
            &[("STATUS", &status.to_string())],
        );
        let page = launch_seeded(&format!("{computer}\n{seed}"));
        // The name of the app is there before all is. The settings list the tabs of a project only when there is one, and the first
        // start still writes a setting.
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
        poll(|| {
            page.evaluate(
                "() => Array.isArray(window.__zustandStores?.config.getState().globalConfig.onboardedProjectIds)",
            )
        })
        .to_be(true);
        let app = Self { page };
        app.set(&json!({ "indexingEnabled": true, "enabled": true, "localModel": "bge-small" }));
        app
    }

    /// The app with this tab open.
    #[track_caller]
    fn open(status: &Value) -> Self {
        let app = Self::launch(status);
        app.open_tab();
        app
    }

    /// Changes settings of the Knowledge Graph as the tab does, and waits until the page has them.
    #[track_caller]
    fn set(&self, settings: &Value) {
        self.page.evaluate_with(
            "async (knowledgeGraph) => {
              await window.electronAPI.config.set({ knowledgeGraph });
              await window.__zustandStores.config.getState().loadConfig();
            }",
            settings,
        );
        poll(|| {
            self.page.evaluate_with(
                "(settings) => {
                  const held = window.__zustandStores.config.getState().globalConfig.knowledgeGraph;
                  return Object.entries(settings).every(([key, value]) => held?.[key] === value);
                }",
                settings,
            )
        })
        .to_be(true);
    }

    /// The list of tabs grows while the project comes, and then a click can miss the tab. So all of it is tried again. The button
    /// closes the settings too, so it is pressed only while they are closed.
    #[track_caller]
    fn open_tab(&self) {
        until_it_passes(12_000, || {
            let panel = self.find("settings-panel");
            if !panel.is_visible() {
                self.find("settings-button").click();
            }
            expect(&panel).timeout(2_000).to_be_visible();
            expect(&self.find("settings-tab-general"))
                .timeout(2_000)
                .to_be_visible();
            let tab = self.find("settings-tab-knowledgeGraph");
            must("the tab", tab.try_click(2_000));
            expect(&self.find("knowledge-graph-card"))
                .timeout(2_000)
                .to_be_visible();
        });
    }

    fn find(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    /// The switch of a setting, such as `taskSummaries`.
    fn switch(&self, setting: &str) -> Locator {
        self.find(&format!("setting-row-knowledgeGraph.{setting}"))
    }

    /// The line of a source in the index, and what stands at its end.
    fn source(&self, name: &str) -> Locator {
        self.find(&format!("index-source-{name}"))
    }

    fn value_of(&self, source: &str) -> Locator {
        self.find(&format!("index-source-{source}-value"))
    }

    /// A setting of the Knowledge Graph as the page has it.
    #[track_caller]
    fn shown(&self, setting: &str) -> Value {
        self.page.evaluate_with(
            "(setting) => window.__zustandStores.config.getState().config.knowledgeGraph?.[setting]",
            setting,
        )
    }

    /// The same as the core has it.
    #[track_caller]
    fn stored(&self, setting: &str) -> Value {
        self.page.evaluate_with(
            "async (setting) => (await window.electronAPI.config.get()).knowledgeGraph?.[setting]",
            setting,
        )
    }

    /// How often the core was asked to rebuild the index.
    #[track_caller]
    fn rebuilds(&self) -> Value {
        self.page
            .evaluate("() => window.__mockRebuildIndexCalls?.length ?? 0")
    }
}

/// Where the warning of a row is, in pixels.
#[derive(Debug, Deserialize)]
struct Warning {
    /// Its left edge, from that of the icon of the card.
    from_edge: f64,
    /// Its right edge, from the start of the words.
    from_words: f64,
    /// Its middle, from that of the words.
    from_line: f64,
}

/// The one warning of a row stands before its words, on their line, and starts where the content of the card does. The panel slides in,
/// so this waits until it stands.
#[track_caller]
fn expect_warning_before_words(row: &Locator) {
    let place = || -> Option<Warning> {
        let place = row.evaluate(
            "(row) => {
              const icons = row.querySelectorAll('svg.text-warning, svg.text-danger');
              const words = icons[0]?.parentElement?.querySelector(':scope > span');
              const card = row.closest('section[aria-label]')?.children[0]?.querySelector('span[aria-hidden=\"true\"]');
              if (icons.length !== 1 || !words || !card) return null;
              const [icon, text, edge] = [icons[0], words, card].map((one) => one.getBoundingClientRect());
              return {
                from_edge: icon.left - edge.left,
                from_words: icon.right - text.left,
                from_line: (icon.top + icon.bottom) / 2 - (text.top + text.bottom) / 2,
              };
            }",
        );
        serde_json::from_value(place).expect("the place of a warning")
    };
    poll(place).until(|place| {
        place.as_ref().is_some_and(|place| {
            place.from_edge.abs() <= 1.5 && place.from_words <= 1.5 && place.from_line.abs() <= 3.0
        })
    });
}

fn model_is_ready() {
    let app = App::open(&status("ready"));
    let choice = app.find("embedding-model-choice");
    expect(&choice).to_be_visible();
    // The best one is first, and the names of the models are not in the choice.
    expect(&choice.get_by_role(&Role::of("radio"))).to_have_texts(&["Best", "Light"]);
    expect(&app.find("embedding-model-bge-small")).to_have_attribute("aria-checked", "true");
    expect(&app.find("embedding-model-license-link")).to_have_text("MIT");

    // The agent has a row named Model below, so this one is the local model.
    expect(&app.find("embedding-model-card-label")).to_have_text("Local model");
    expect(&app.find("embedding-model-ready")).to_have_text("bge small, 33 MB, DirectML (GPU)");
    let progress = app
        .find("embedding-model-card")
        .get_by_role(&Role::of("progressbar"));
    expect(&progress).to_have_count(0);
}

fn model_is_downloading() {
    let mut status = status("downloading");
    status["model"]["progress"] = json!(0.42);
    let app = App::open(&status);
    expect(&app.find("embedding-model-card-label")).to_have_text("Downloading");
    expect(&app.find("embedding-model-card-text")).to_have_text("42%, bge small");
    let progress = app
        .find("embedding-model-card")
        .get_by_role(&Role::of("progressbar"));
    expect(&progress).to_have_attribute("aria-valuenow", "42");
    expect(&app.find("embedding-model-ready")).to_have_count(0);
}

fn model_is_absent() {
    let app = App::open(&status("absent"));
    expect(&app.find("embedding-model-card-label")).to_have_text("Downloading");
    expect(&app.find("embedding-model-card-text")).to_have_text("0%, bge small");
}

fn download_failed() {
    let app = App::open(&status("error"));
    let label = app.find("embedding-model-card-label");
    let text = app.find("embedding-model-card-text");
    expect(&label).to_have_text("Download failed");
    expect(&label).to_have_class(pattern("text-danger", ""));
    expect(&text).to_have_text("bge small");
    expect(&text)
        .not()
        .to_have_class(pattern("text-danger", ""));
    expect_warning_before_words(&app.find("embedding-model-card"));
}

fn picks_a_model() {
    let app = App::open(&status("ready"));
    app.find("embedding-model-granite-r2").click();
    poll(|| app.shown("localModel")).to_be("granite-r2");
}

/// The app no longer has this model, and a config can still name it. The core then takes the usual one, so the tab has to show that
/// one with its license. The choice alone proves little, because it shows the first one for any name it does not know.
#[track_caller]
fn expect_granite_for(retired: &str) {
    let app = App::launch(&status("ready"));
    app.set(&json!({ "localModel": retired }));
    assert_eq!(app.stored("localModel"), retired);
    app.open_tab();
    expect(&app.find("embedding-model-choice")).to_be_visible();
    expect(&app.find("embedding-model-granite-r2")).to_have_attribute("aria-checked", "true");
    expect(&app.find("embedding-model-bge-small")).to_have_attribute("aria-checked", "false");
    expect(&app.find("embedding-model-license-link")).to_have_text("Apache-2.0");
}

fn retired_base() {
    expect_granite_for("bge-base");
}

fn retired_large() {
    expect_granite_for("bge-large");
}

fn accelerations() {
    let app = App::open(&status("ready"));
    let choice = app.find("knowledge-graph-acceleration-choice");
    expect(&choice).to_be_visible();
    expect(&choice.get_by_role(&Role::of("radio"))).to_have_texts(&["Auto", "GPU", "CPU"]);
    expect(&app.find("knowledge-graph-acceleration-auto"))
        .to_have_attribute("aria-checked", "true");
    // What it really runs on.
    expect(&app.find("embedding-model-ready")).to_contain_text("DirectML (GPU)");
}

fn picks_an_acceleration() {
    let app = App::open(&status("ready"));
    app.find("knowledge-graph-acceleration-cpu").click();
    poll(|| app.shown("acceleration")).to_be("cpu");
}

fn one_switch() {
    let app = App::open(&status("ready"));
    let card = app.find("knowledge-graph-card");
    let agent = app.find("knowledge-graph-answer-agent");
    let quality = app.find("embedding-model-choice");
    let switch = app
        .page
        .get_by_role(&Role::named("switch", "Knowledge Graph"));
    let description = "Finds your work by meaning and answers questions.";
    let top_of = |element: &Locator| element.bounding_box().y;

    // The local model comes first, then the one agent that answers and writes the summaries. The index is below the card.
    expect(&card).to_contain_text("Knowledge Graph");
    expect(&card).to_contain_text(description);
    expect(&card).not().to_contain_text("Needs ");
    expect(&quality).to_be_visible();
    expect(&agent).to_be_visible();
    assert!(top_of(&quality) < top_of(&agent));
    expect(&agent).to_have_count(1);
    assert!(top_of(&card) < top_of(&app.find("index-card")));

    // Switched off, the card stays with its description, and the rows of both go.
    app.set(&json!({ "enabled": false }));
    expect(&card).to_be_visible();
    expect(&card).to_contain_text(description);
    expect(&switch).to_have_attribute("aria-checked", "false");
    expect(&agent).to_have_count(0);
    expect(&quality).to_have_count(0);
    app.set(&json!({ "indexingEnabled": false }));
    expect(&card).to_contain_text("Needs indexing");

    // Without the index it reads as off whatever is stored. To switch it on switches the index on as well.
    app.set(&json!({ "enabled": true }));
    expect(&switch).to_have_attribute("aria-checked", "false");
    expect(&switch).to_be_enabled();
    switch.click();
    poll(|| [app.stored("enabled"), app.stored("indexingEnabled")])
        .to_be([json!(true), json!(true)]);
    expect(&card).not().to_contain_text("Needs indexing");
    expect(&switch).to_have_attribute("aria-checked", "true");
    expect(&quality).to_be_visible();
}

fn line_for_each_source() {
    let app = App::launch(&indexed(&sources(), &summaries(), &code()));
    app.set(&json!({ "agent": "claude", "model": "sonnet" }));
    app.open_tab();
    let card = app.find("index-card");
    expect(&card).to_contain_text("Index");
    expect(&card).to_contain_text("What Quick Find and the Knowledge Graph search.");
    // What a session changed is read for the summaries alone, so it is no source.
    expect(&app.find("index-sources"))
        .not()
        .to_contain_text("Session changes");

    // These three are always on.
    for (source, count) in [
        ("conversations", "1,002"),
        ("tasks", "684"),
        ("commits", "2,419"),
    ] {
        expect(&app.value_of(source)).to_have_text(count);
        expect(&app.value_of(source).locator("svg")).to_have_count(1);
        let locked = app.find(&format!("index-source-{source}-locked"));
        expect(&locked).to_have_attribute("aria-checked", "true");
        expect(&locked).to_be_disabled();
    }

    // These two are on by themselves, because without an agent they cost nothing.
    expect(&app.switch("taskSummaries")).to_have_attribute("aria-checked", "true");
    expect(&app.switch("sourceCode")).to_have_attribute("aria-checked", "true");
    // Switched off, they only say what they would read.
    app.set(&json!({ "taskSummaries": false, "sourceCode": false }));
    expect(&app.switch("taskSummaries")).to_have_attribute("aria-checked", "false");
    expect(&app.value_of("summaries")).to_have_text("674 tasks");
    expect(&app.value_of("code")).to_have_text("1,488 files");
    expect(&app.value_of("code")).to_have_class(pattern("text-fg-muted", ""));

    app.switch("sourceCode").click();
    poll(|| app.stored("sourceCode")).to_be(true);
}

fn sources_that_wait() {
    let app = App::open(&indexed(&sources(), &summaries(), &code()));
    // The agent writes the summaries, and only its answers read the code. So both wait for one, and the other sources do not.
    for source in ["summaries", "code"] {
        expect(&app.source(source)).to_contain_text("Needs an agent");
    }
    expect(&app.value_of("conversations")).to_have_text("1,002");
    // Whoever switches one off now never has it start with the agent that is chosen next.
    let summaries = app.switch("taskSummaries");
    expect(&summaries).to_be_enabled();
    expect(&summaries).to_have_attribute("aria-checked", "true");
    summaries.click();
    poll(|| app.stored("taskSummaries")).to_be(false);
    expect(&app.switch("sourceCode")).to_be_enabled();
    app.set(&json!({ "taskSummaries": true }));

    // This agent takes a model, so the summaries wait for that too.
    app.set(&json!({ "agent": "claude" }));
    expect(&app.source("summaries")).to_contain_text("Needs a model");
    expect(&app.switch("sourceCode")).to_be_enabled();

    // Both are found by meaning.
    app.set(&json!({ "agent": "claude", "model": "sonnet", "enabled": false }));
    for source in ["summaries", "code"] {
        expect(&app.source(source)).to_contain_text("Needs the Knowledge Graph");
    }
}

fn sources_that_run() {
    let sources = with(
        sources(),
        json!({ "conversations": { "count": 1002, "percent": 40, "minutesLeft": 5 } }),
    );
    let summaries = with(
        summaries(),
        json!({ "written": 148, "state": "writing", "minutesLeft": 3 }),
    );
    let code = with(
        code(),
        json!({ "state": "indexing", "embedded": 4210, "minutesLeft": 150 }),
    );
    let app = App::launch(&indexed(&sources, &summaries, &code));
    app.set(
        &json!({ "agent": "claude", "model": "sonnet", "taskSummaries": true, "sourceCode": true }),
    );
    app.open_tab();
    let track = |name: &str| app.page.get_by_role(&Role::named("progressbar", name));
    expect(&app.value_of("conversations")).to_have_text("40%, 5 min left");
    expect(&track("Conversations embedded")).to_have_attribute("aria-valuenow", "40");
    // 148 of 674 are 21.9 percent, and 4,210 of 12,186 are 34.5. Both are rounded down.
    expect(&app.value_of("summaries")).to_have_text("21%, 3 min left");
    expect(&app.value_of("code")).to_have_text("34%, 2.5 hr left");
    expect(&track("Source code embedded")).to_have_attribute("aria-valuenow", "34");
    expect(&app.find("index-sources"))
        .not()
        .to_contain_text(pattern("Writing|Indexing", ""));
}

fn call_failed() {
    let summaries = with(
        summaries(),
        json!({ "written": 200, "state": "retrying", "retryInMs": 300_000 }),
    );
    let app = App::launch(&indexed(&sources(), &summaries, &code()));
    app.set(&json!({ "agent": "claude", "model": "sonnet", "taskSummaries": true }));
    app.open_tab();
    let value = app.value_of("summaries");
    expect(&value).to_have_text("A call failed, retrying in 5 min");
    expect(&value.locator(".text-warning")).to_have_text("A call failed");
    let line = app.source("summaries");
    expect(&line.locator("svg.text-warning")).to_have_count(1);
    expect_warning_before_words(&line);
}

fn rebuilds_at_once() {
    let app = App::open(&indexed(&sources(), &summaries(), &code()));
    expect(&app.find("knowledge-graph-rebuild-row"))
        .to_contain_text("Reads every source again, in every project.");
    app.find("knowledge-graph-rebuild-index").click();
    poll(|| app.rebuilds()).to_be(1);
    expect(&app.find("rebuild-confirm")).to_have_count(0);
}

fn second_click_on_rebuild() {
    let app = App::open(&indexed(&sources(), &summaries(), &code()));
    // The first answer waits until the test lets it go. The rebuild of the mock asks once more, and gets its answer at once.
    app.page.evaluate(
        "() => {
          const { knowledgeGraph } = window.electronAPI;
          const plan = knowledgeGraph.rebuildPlan;
          window.__rebuildPlanCalls = 0;
          knowledgeGraph.rebuildPlan = () => {
            window.__rebuildPlanCalls += 1;
            if (window.__rebuildPlanCalls > 1) return plan.call(knowledgeGraph);
            return new Promise((resolve) => {
              window.__releaseRebuildPlan = () => resolve({ summariesToRewrite: 0 });
            });
          };
        }",
    );
    let button = app.find("knowledge-graph-rebuild-index");
    button.click();
    // It is off from the click on, and not only when the rebuild starts.
    expect(&button).to_be_disabled();
    // A person does not wait until a button is on again.
    button.click_with(Click {
        force: true,
        ..Click::default()
    });
    // A click does all it does at once, so both numbers are the last ones.
    assert_eq!(app.page.evaluate("() => window.__rebuildPlanCalls"), 1);
    assert_eq!(app.rebuilds(), 0);

    app.page
        .evaluate("() => { window.__releaseRebuildPlan(); }");
    poll(|| app.rebuilds()).to_be(1);
}

impl App {
    /// The tab after a change of the model that writes the summaries.
    #[track_caller]
    fn open_with_another_model() -> Self {
        let app = Self::launch(&written_with_another());
        app.set(&json!({ "agent": "claude", "model": "claude-opus-5-5", "taskSummaries": true }));
        app.open_tab();
        app
    }
}

fn rebuild_asks_first() {
    let app = App::open_with_another_model();
    // Without the check, because they are to be written again.
    expect(&app.value_of("summaries")).to_have_text("674");
    expect(&app.value_of("summaries").locator("svg")).to_have_count(0);

    app.find("knowledge-graph-rebuild-index").click();
    let confirm = app.find("rebuild-confirm");
    expect(&confirm).to_contain_text("Rebuild everything?");
    expect(&confirm).to_contain_text(
        "Conversations, tasks, commits, summaries and source code are all rebuilt, in every project.",
    );
    expect(&confirm).to_contain_text(
        "The 674 summaries written with an earlier model are rewritten, about 68 calls in the background.",
    );
    expect(&confirm)
        .not()
        .to_contain_text(pattern("Sonnet|Opus", ""));
    // One that did not ask would have gone out with the click.
    assert_eq!(app.rebuilds(), 0);

    confirm
        .get_by_role(&Role::named("button", "Rebuild"))
        .click();
    expect(&confirm).to_have_count(0);
    poll(|| app.rebuilds()).to_be(1);
}

fn rebuild_cancelled() {
    let app = App::open_with_another_model();
    let button = app.find("knowledge-graph-rebuild-index");
    let confirm = app.find("rebuild-confirm");
    button.click();
    expect(&confirm).to_contain_text("Rebuild everything?");
    confirm
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    expect(&confirm).to_have_count(0);
    // A rebuild goes out with the click, so the number is the last one.
    assert_eq!(app.rebuilds(), 0);
    expect(&button).to_have_text("Rebuild");
    expect(&button).to_be_enabled();

    // The next click asks again.
    button.click();
    expect(&confirm).to_be_visible();
    confirm
        .get_by_role(&Role::named("button", "Rebuild"))
        .click();
    expect(&confirm).to_have_count(0);
    assert_eq!(app.rebuilds(), 1);
}

/// The local model cannot run on such a Mac. The setting says on all the same, as one that came from another computer can.
fn intel_mac() {
    let app = App::launch_on(
        "window.__mockPlatform = 'darwin'; window.__mockArch = 'x64';",
        &status("ready"),
    );
    app.open_tab();
    let card = app.find("knowledge-graph-card");
    expect(&card).to_contain_text("Unavailable");
    expect(&app.find("knowledge-graph-unsupported"))
        .to_have_text("The local model does not run on Intel Macs.");
    expect(&app.switch("enabled")).to_have_count(0);
    expect(&card.get_by_role(&Role::of("switch"))).to_have_count(0);
    expect(&app.find("embedding-model-choice")).to_have_count(0);
    expect(&app.find("knowledge-graph-acceleration-choice")).to_have_count(0);
    // The index needs no model.
    let indexing = app
        .find("index-card")
        .get_by_test_id("setting-row-knowledgeGraph.indexingEnabled");
    expect(&indexing).to_be_visible();
    // To wait for something that nobody can switch on here would be wrong.
    for source in ["summaries", "code"] {
        let line = app.source(source);
        expect(&line).to_contain_text("Unavailable");
        expect(&line)
            .not()
            .to_contain_text("Needs the Knowledge Graph");
    }
}

/// Only the processor is another one than in the case before.
fn apple_silicon() {
    let app = App::launch_on(
        "window.__mockPlatform = 'darwin'; window.__mockArch = 'arm64';",
        &status("ready"),
    );
    app.open_tab();
    expect(&app.switch("enabled")).to_be_visible();
    expect(&app.find("knowledge-graph-unsupported")).to_have_count(0);
    expect(&app.find("embedding-model-choice")).to_be_visible();
}

/// The line about a local model that crashed too often, or that never began. `failure` is what the core knows of it.
#[track_caller]
fn failed_with(failure: Value) -> (App, Locator) {
    let status = with(
        status("error"),
        with(json!({ "semantic": "error" }), failure),
    );
    let app = App::open(&status);
    let line = app.find("semantic-status");
    expect(&line).to_be_visible();
    (app, line)
}

fn unavailable_with_reason() {
    let (_app, line) = failed_with(json!({ "workerError": "exit 1: Cannot find module sharp" }));
    expect(&line).to_have_text(
        "The local model is unavailable - showing keyword matches. (exit 1: Cannot find module sharp)",
    );
}

/// A download that failed says the same.
fn unavailable() {
    let (_app, line) = failed_with(json!({}));
    expect(&line).to_have_text("The local model is unavailable - showing keyword matches.");
}

fn not_loaded_with_reason() {
    let reason = "exited with code 1: Error: The specified module could not be found.";
    let (_app, line) = failed_with(json!({ "workerError": reason, "workerLoadFailed": true }));
    expect(&line).to_have_text(format!(
        "The local model could not load on this computer - showing keyword matches until Kangentic restarts. ({reason})"
    ));
    expect(&line).not().to_contain_text("is unavailable");
}

fn not_loaded() {
    let (_app, line) = failed_with(json!({ "workerLoadFailed": true }));
    expect(&line).to_have_text(
        "The local model could not load on this computer - showing keyword matches until Kangentic restarts.",
    );
    expect(&line).not().to_contain_text("is unavailable");
}

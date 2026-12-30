//! The Transcription card of the Dictation tab: the modes, the line for each model that runs, their licenses, and the lists of Custom.
//!
//! The core decides which models a mode runs, and here it always answers the same. So these look at what the tab makes of the answer:
//! which mode is on, what a line says, and what a click saves.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::app::{WINDOW_FLOOR, create_project, launch_page, open_settings, run_id};
use crate::dictation::{emit_model_progress, wait_for_progress_listener};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::values::matches;

pub const FILE: File = File::free(&[
    (
        "Mode offers Best, Balanced, Light and Custom, with Best selected by default and no Punctuation row",
        offers_the_modes,
    ),
    (
        "each line names its model: ready with its size, queued muted, downloading with its share",
        lines_name_their_models,
    ),
    (
        "a model that finished downloading reads ready while the next one downloads",
        one_after_the_other,
    ),
    (
        "a download error names one model: only that line reads Download failed, the other stays queued",
        refinement_model_fails,
    ),
    (
        "an error naming the live model leaves the refinement line queued",
        live_model_fails,
    ),
    (
        "a preset with no refinement model reads None on that line, and the License line names only the live model's",
        without_refinement,
    ),
    (
        "the License line names each running license once and opens it outside the app",
        licenses,
    ),
    (
        "a cloud refinement reads Cloud endpoint and the License line names only the live model's",
        cloud_refinement,
    ),
    (
        "Balanced then Custom opens Custom on the models Balanced was running",
        custom_after_balanced,
    ),
    (
        "Balanced mode: picking a language saves the language and no model ids",
        language_in_balanced,
    ),
    (
        "Custom mode: picking a language both models cover saves only the language and keeps the models",
        language_that_both_know,
    ),
    (
        "Custom mode: a cloud refinement survives a language change the live model covers",
        language_with_the_cloud,
    ),
    (
        "Custom mode: a live model that does not cover the language falls back to the Light models",
        language_the_live_model_lacks,
    ),
    (
        "Custom mode: a refinement model that does not cover the language falls back to the Light models",
        language_the_refinement_lacks,
    ),
    (
        "picking a preset while Custom runs a cloud refinement puts the engine back on the machine",
        preset_after_the_cloud,
    ),
    (
        "the saved Mode rides the prewarm request, and changing it warms the engine again",
        warms_for_the_mode,
    ),
    (
        "every model option fits inside its closed dropdown at the 964x600 window floor",
        options_fit,
    ),
    (
        "Custom lists each dropdown's models most accurate first, each as \"name - accuracy (N MB)\"",
        most_accurate_first,
    ),
]);

const NEMOTRON: &str = "nemotron-streaming-0.6b-en";
/// It knows German, and Nemotron does not.
const PARAKEET: &str = "parakeet-tdt-0.6b-v3";
const PARAKEET_ENGLISH: &str = "parakeet-tdt-0.6b-en";
const ZIPFORMER: &str = "streaming-zipformer-en";

/// What the core answered once when it was asked about dictation. It names all models that it knows.
const RECORDED: &str =
    include_str!("../../../../main/transcription/fixtures/build-dictation-info.json");

/// A model as the core tells the tab of it.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    id: String,
    display_name: String,
    size_mb: u32,
    accuracy_rank: u32,
    accuracy_label: String,
    /// Its engine, languages and license.
    #[serde(flatten)]
    others: Map<String, Value>,
}

/// The models that can write while somebody speaks, and those that can go over a whole recording again.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalogue {
    live_models: Vec<Model>,
    final_models: Vec<Model>,
}

impl Catalogue {
    fn read() -> Self {
        let recorded: Value = serde_json::from_str(RECORDED).expect("the recording");
        let answer = recorded["cases"][0]["output"].clone();
        serde_json::from_value(answer).expect("the lists of models")
    }
}

impl Model {
    fn ready_text(&self) -> String {
        format!("{}, {} MB", self.display_name, self.size_mb)
    }

    fn downloading_text(&self, percent: u32) -> String {
        format!("{}, {percent}%", self.display_name)
    }

    fn failed_text(&self) -> String {
        format!("Download failed, {}", self.display_name)
    }
}

fn model(id: &str) -> Model {
    let all = Catalogue::read();
    let mut models = all.live_models.into_iter().chain(all.final_models);
    models
        .find(|model| model.id == id)
        .expect("a model that the core knows")
}

/// What the core answers for Best on a good computer: Nemotron while somebody speaks, and Parakeet after that.
fn best() -> Value {
    json!({
        "liveModels": [model(NEMOTRON), model(PARAKEET)],
        "finalModels": [model(PARAKEET)],
        "selectedLiveModelId": NEMOTRON,
        "selectedFinalModelId": PARAKEET,
    })
}

/// The same, with only these models on the disk.
fn best_with(installed: &[&str]) -> Value {
    let mut info = best();
    info["installedModels"] = json!(installed);
    info
}

/// Two models for each of the two jobs, of which one knows German and the other does not.
fn for_languages() -> Value {
    let mut info = best();
    info["finalModels"] = json!([model(PARAKEET), model(PARAKEET_ENGLISH)]);
    info
}

/// The app with an answer of the core about dictation.
struct App {
    page: Page,
}

impl App {
    #[track_caller]
    fn launch(info: &Value) -> Self {
        let page = launch_page();
        create_project(&page, &format!("Dictation Models Test {}", run_id()));
        let app = Self { page };
        app.answer(info);
        app
    }

    /// The app at the tab, with dictation on.
    #[track_caller]
    fn at_the_tab(info: &Value) -> Self {
        let app = Self::launch(info);
        app.open_tab();
        app
    }

    /// The app at the tab, with dictation on and these settings of it saved before.
    #[track_caller]
    fn with_settings(info: &Value, mut settings: Value) -> Self {
        let app = Self::launch(info);
        settings["enabled"] = json!(true);
        app.save(&settings);
        app.open_tab();
        app
    }

    /// From now on the core says this about dictation.
    #[track_caller]
    fn answer(&self, info: &Value) {
        self.page.evaluate_with(
            "(info) => { window.__mockDictationInfoOverrides = info; }",
            info,
        );
    }

    /// The card is there only while dictation is on, so this turns it on.
    #[track_caller]
    fn open_tab(&self) {
        open_settings(&self.page);
        self.page
            .get_by_role(&Role::exactly("button", "Dictation"))
            .click();
        let switch = self
            .page
            .get_by_role(&Role::named("switch", "Voice dictation"));
        if switch.get_attribute("aria-checked").as_deref() != Some("true") {
            switch.click();
        }
        expect(&switch).to_have_attribute("aria-checked", "true");
        expect(&self.get("dictation-model-lines")).to_be_visible();
    }

    fn get(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    /// What the line of the live model says, and that of the refinement model.
    fn live(&self) -> Locator {
        self.get("dictation-live-model-line-value")
    }

    fn refinement(&self) -> Locator {
        self.get("dictation-refinement-model-line-value")
    }

    fn live_list(&self) -> Locator {
        self.get("dictation-live-model-select")
    }

    fn final_list(&self) -> Locator {
        self.get("dictation-final-model-select")
    }

    /// Saves settings of dictation the way the tab does.
    #[track_caller]
    fn save(&self, settings: &Value) {
        self.page.evaluate_with(
            "async (dictation) => { await window.__zustandStores.config.getState().updateConfig({ dictation }); }",
            settings,
        );
    }

    /// The settings of dictation that the app has now.
    #[track_caller]
    fn settings(&self) -> Value {
        self.page
            .evaluate("() => window.__zustandStores.config.getState().config.dictation")
    }

    /// Those that the core has saved, by these names. What was never set is `null`.
    #[track_caller]
    fn saved<const COUNT: usize>(&self, names: [&str; COUNT]) -> [Value; COUNT] {
        let saved = self
            .page
            .evaluate("async () => (await window.electronAPI.config.getGlobal()).dictation ?? {}");
        names.map(|name| saved[name].clone())
    }

    /// Chooses German and waits until it is saved, with these beside it: the mode, the engine, the live model and the refinement model.
    #[track_caller]
    fn choose_german(&self, mode: &str, others: [Option<&str>; 3]) {
        self.get("dictation-language-select").select_option("de");
        let [engine, live, refinement] = others.map(|other| json!(other));
        let names = ["language", "mode", "engineMode", "liveModelId", "modelId"];
        poll(|| self.saved(names)).to_be([json!("de"), json!(mode), engine, live, refinement]);
    }

    /// Part of a model has come.
    #[track_caller]
    fn download(&self, model: &Model, percent: u32) {
        let progress = json!({
            "modelId": model.id, "status": "downloading", "downloadedBytes": 0, "totalBytes": 0,
            "modelDownloadedBytes": percent, "modelTotalBytes": 100,
        });
        emit_model_progress(&self.page, progress);
    }

    #[track_caller]
    fn fail_download(&self, model: &Model, error: &str) {
        let progress = json!({
            "modelId": model.id, "status": "error", "downloadedBytes": 0, "totalBytes": 0, "error": error,
        });
        emit_model_progress(&self.page, progress);
    }

    /// The line of this model says that it failed, and its tip says why.
    #[track_caller]
    fn expect_failed(&self, slot: &str, title: &str, model: &Model, error: &str) {
        let line = self.get(&format!("dictation-{slot}-model-line"));
        let value = self.get(&format!("dictation-{slot}-model-line-value"));
        expect(&value).to_have_text(model.failed_text());
        expect(&value.locator(".text-warning")).to_have_text("Download failed");
        let tip = format!("About {title}");
        expect(&line.get_by_role(&Role::exactly("button", tip)))
            .to_have_accessible_description(error);
    }

    /// The line of this model says that it waits for its turn, and warns of nothing.
    #[track_caller]
    fn expect_queued(&self, slot: &str, model: &Model) {
        let line = self.get(&format!("dictation-{slot}-model-line"));
        let value = self.get(&format!("dictation-{slot}-model-line-value"));
        expect(&value).to_have_text(model.ready_text());
        expect(&value).to_have_class(pattern("text-fg-muted", ""));
        expect(&line).not().to_contain_text("Download failed");
        expect(&line.locator("svg.text-warning")).to_have_count(0);
    }
}

fn offers_the_modes() {
    let app = App::at_the_tab(&best());
    let modes = app
        .get("dictation-preset-choice")
        .get_by_role(&Role::of("radio"));
    expect(&modes).to_have_texts(&["Best", "Balanced", "Light", "Custom"]);
    expect(&app.get("dictation-preset-accurate")).to_have_attribute("aria-checked", "true");
    // A mode chooses the models, so there is no list to choose from.
    expect(&app.live_list()).to_have_count(0);
    expect(&app.get("settings-content"))
        .not()
        .to_contain_text("Punctuation");
}

fn lines_name_their_models() {
    let parakeet = model(PARAKEET);
    let app = App::at_the_tab(&best_with(&[NEMOTRON]));
    expect(&app.live()).to_have_text(model(NEMOTRON).ready_text());
    // It is not on the disk, and its download has not begun.
    expect(&app.refinement()).to_have_text(parakeet.ready_text());
    expect(&app.refinement()).to_have_class(pattern("text-fg-muted", ""));

    wait_for_progress_listener(&app.page);
    app.download(&parakeet, 42);
    expect(&app.refinement()).to_have_text(parakeet.downloading_text(42));
    let bar = Role::of("progressbar");
    let line = app.get("dictation-refinement-model-line");
    expect(&line.get_by_role(&bar)).to_have_attribute("aria-valuenow", "42");
    let line = app.get("dictation-live-model-line");
    expect(&line.get_by_role(&bar)).to_have_count(0);
}

fn one_after_the_other() {
    let (nemotron, parakeet) = (model(NEMOTRON), model(PARAKEET));
    let app = App::at_the_tab(&best_with(&[]));
    wait_for_progress_listener(&app.page);
    app.download(&nemotron, 50);
    expect(&app.live()).to_have_text(nemotron.downloading_text(50));

    // The first one is on the disk, and the second one begins.
    app.answer(&best_with(&[NEMOTRON]));
    app.download(&parakeet, 10);
    expect(&app.refinement()).to_have_text(parakeet.downloading_text(10));
    expect(&app.live()).to_have_text(nemotron.ready_text());
    expect(&app.live().locator("svg")).to_have_count(1);
}

fn refinement_model_fails() {
    let app = App::at_the_tab(&best_with(&[]));
    wait_for_progress_listener(&app.page);
    let (parakeet, error) = (model(PARAKEET), "No space left on device");
    app.fail_download(&parakeet, error);
    app.expect_failed("refinement", "Refinement model", &parakeet, error);
    app.expect_queued("live", &model(NEMOTRON));
}

fn live_model_fails() {
    let app = App::at_the_tab(&best_with(&[]));
    wait_for_progress_listener(&app.page);
    let (nemotron, error) = (model(NEMOTRON), "Network unreachable");
    app.fail_download(&nemotron, error);
    app.expect_failed("live", "Live model", &nemotron, error);
    app.expect_queued("refinement", &model(PARAKEET));
}

fn without_refinement() {
    let mut info = best();
    info["selectedFinalModelId"] = Value::Null;
    let app = App::at_the_tab(&info);
    expect(&app.refinement()).to_have_text("None");
    expect(&app.get("dictation-license-link")).to_have_texts(&["NVIDIA Open Model License"]);
}

fn licenses() {
    let app = App::at_the_tab(&best());
    let links = app.get("dictation-license-link");
    expect(&links).to_have_texts(&["NVIDIA Open Model License", "CC-BY-4.0"]);
    // The room between the words is no text.
    let line = pattern(r"NVIDIA Open Model License\s*and\s*CC-BY-4\.0", "");
    expect(&app.get("dictation-license")).to_have_text(line);
    links.nth(1).click();
    poll(|| app.page.evaluate("() => window.__openedExternalUrls ?? []"))
        .to_be(json!(["https://creativecommons.org/licenses/by/4.0/"]));
}

/// Custom with the cloud for the refinement. The core still names Parakeet for it here, which the real one would not. So it is the tab
/// that has to leave it out.
#[track_caller]
fn with_the_cloud() -> App {
    let settings = json!({ "mode": "custom", "engineMode": "remote", "liveModelId": NEMOTRON });
    let app = App::with_settings(&best(), settings);
    expect(&app.final_list()).to_have_value("cloud");
    app
}

fn cloud_refinement() {
    let app = with_the_cloud();
    expect(&app.get("dictation-cloud-fields")).to_be_visible();
    expect(&app.refinement()).to_have_text("Cloud endpoint");
    expect(&app.get("dictation-license-link")).to_have_texts(&["NVIDIA Open Model License"]);
    expect(&app.get("dictation-license"))
        .not()
        .to_contain_text("CC-BY-4.0");
}

fn custom_after_balanced() {
    let app = App::at_the_tab(&best());
    app.get("dictation-preset-balanced").click();
    poll(|| app.settings()["mode"].clone()).to_be("balanced");
    // The core knows the models of a mode, so none is saved.
    assert_eq!(app.settings()["liveModelId"], Value::Null);

    app.get("dictation-preset-custom").click();
    poll(|| {
        let settings = app.settings();
        ["mode", "liveModelId", "modelId"].map(|name| settings[name].clone())
    })
    .to_be(["custom", PARAKEET, "none"]);
    expect(&app.live_list()).to_have_value(PARAKEET);
    expect(&app.final_list()).to_have_value("none");
}

fn language_in_balanced() {
    let app = App::with_settings(&for_languages(), json!({ "mode": "balanced" }));
    let balanced = app.get("dictation-preset-balanced");
    expect(&balanced).to_have_attribute("aria-checked", "true");
    // The core finds the models for the new language. Saved ones would stay when the mode gets others.
    app.choose_german("balanced", [Some("auto"), None, None]);
    expect(&balanced).to_have_attribute("aria-checked", "true");
}

fn language_that_both_know() {
    // Without a refinement model there is none that could lack the language.
    let settings = json!({ "mode": "custom", "liveModelId": PARAKEET, "modelId": "none" });
    let app = App::with_settings(&for_languages(), settings);
    expect(&app.live_list()).to_have_value(PARAKEET);
    expect(&app.final_list()).to_have_value("none");
    // The engine was never set, and still is not.
    app.choose_german("custom", [None, Some(PARAKEET), Some("none")]);
}

fn language_with_the_cloud() {
    let settings = json!({ "mode": "custom", "engineMode": "remote", "liveModelId": PARAKEET });
    let app = App::with_settings(&for_languages(), settings);
    expect(&app.live_list()).to_have_value(PARAKEET);
    expect(&app.final_list()).to_have_value("cloud");
    // The cloud knows every language.
    app.choose_german("custom", [Some("remote"), Some(PARAKEET), None]);
}

/// A model that does not know German sends Custom to the engine on this computer and the models that Light has for German.
const LIGHT_FOR_GERMAN: [Option<&str>; 3] =
    [Some("auto"), Some("whisper-base-multi"), Some("none")];

fn language_the_live_model_lacks() {
    // The refinement is in the cloud, so the engine has to come back too.
    let settings = json!({
        "mode": "custom", "engineMode": "remote", "liveModelId": NEMOTRON, "modelId": PARAKEET,
    });
    let app = App::with_settings(&for_languages(), settings);
    expect(&app.live_list()).to_have_value(NEMOTRON);
    app.choose_german("custom", LIGHT_FOR_GERMAN);
}

fn language_the_refinement_lacks() {
    let settings = json!({
        "mode": "custom", "liveModelId": PARAKEET, "modelId": PARAKEET_ENGLISH,
    });
    let app = App::with_settings(&for_languages(), settings);
    expect(&app.live_list()).to_have_value(PARAKEET);
    expect(&app.final_list()).to_have_value(PARAKEET_ENGLISH);
    app.choose_german("custom", LIGHT_FOR_GERMAN);
}

fn preset_after_the_cloud() {
    let app = with_the_cloud();
    expect(&app.refinement()).to_have_text("Cloud endpoint");
    app.get("dictation-preset-accurate").click();
    // Else the tab would say Best, and the recordings would still go to the cloud.
    poll(|| app.saved(["mode", "engineMode"])).to_be(["accurate", "auto"]);
    expect(&app.refinement()).to_have_text(model(PARAKEET).ready_text());
}

fn warms_for_the_mode() {
    let app = App::launch(&best());
    // The last settings for which the core was to load the models. `null` lets them go, which is no such thing.
    let warmed = || {
        app.page.evaluate(
            "() => window.electronAPI.dictation.__prewarmCalls.filter((call) => call !== null).at(-1) ?? null",
        )
    };
    app.save(&json!({ "enabled": true, "mode": "balanced" }));
    let wanted = json!({ "mode": "balanced", "engineMode": "auto", "language": "en" });
    poll(warmed).until(|seen| matches(seen, &wanted));

    app.save(&json!({ "mode": "fast" }));
    poll(warmed).until(|seen| matches(seen, &json!({ "mode": "fast" })));
}

#[derive(Debug, Deserialize)]
struct Choice {
    value: String,
    text: String,
    /// How wide the text is in the letters of the field.
    width: f64,
}

#[derive(Deserialize)]
struct Choices {
    /// How wide a text in the closed field can be.
    room: f64,
    options: Vec<Choice>,
}

/// What a list offers.
#[track_caller]
fn choices(list: &Locator) -> Choices {
    expect(list).to_be_visible();
    let choices = list.evaluate(
        "(field) => {
          const style = getComputedStyle(field);
          const context = document.createElement('canvas').getContext('2d');
          context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
          return {
            room: field.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight),
            options: [...field.options].map(({ value, text }) => ({ value, text, width: context.measureText(text).width })),
          };
        }",
    );
    serde_json::from_value(choices).expect("the choices of a list")
}

fn options_fit() {
    // A long choice makes the open list wider than its field. English has all models, so nothing is wider than this.
    let all = Catalogue::read();
    let app = App::launch(&json!({
        "liveModels": all.live_models,
        "finalModels": all.final_models,
        "selectedLiveModelId": ZIPFORMER,
        "selectedFinalModelId": PARAKEET,
    }));
    app.page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    app.open_tab();
    app.get("dictation-preset-custom").click();
    for list in [app.live_list(), app.final_list()] {
        let Choices { room, options } = choices(&list);
        // A list of nothing would fit as well.
        assert!(options.len() > 3, "{options:?}");
        let too_wide: Vec<&Choice> = options.iter().filter(|one| one.width > room).collect();
        assert!(too_wide.is_empty(), "wider than {room}: {too_wide:?}");
    }
}

fn most_accurate_first() {
    // The core names the least accurate first here. So a tab that did not sort would show them that way.
    let turned = |mut models: Vec<Model>| {
        models.sort_by_key(|model| model.accuracy_rank);
        models
    };
    let all = Catalogue::read();
    let (live, refining) = (turned(all.live_models), turned(all.final_models));
    let app = App::with_settings(
        &json!({
            "liveModels": live,
            "finalModels": refining,
            "selectedLiveModelId": NEMOTRON,
            "selectedFinalModelId": PARAKEET,
        }),
        json!({ "mode": "custom" }),
    );
    for (list, models, example) in [
        (app.live_list(), live, model(NEMOTRON)),
        (app.final_list(), refining, model(PARAKEET)),
    ] {
        // A list also has None, and one of them the cloud. Those are no models.
        let shown: Vec<(Choice, u32)> = choices(&list)
            .options
            .into_iter()
            .filter_map(|choice| {
                let model = models.iter().find(|model| model.id == choice.value)?;
                Some((choice, model.accuracy_rank))
            })
            .collect();

        let mut ids: Vec<&str> = shown
            .iter()
            .map(|(choice, _)| choice.value.as_str())
            .collect();
        let mut wanted: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
        ids.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(ids, wanted);
        // With one rank for all, any order would do.
        let ranks: BTreeSet<u32> = models.iter().map(|model| model.accuracy_rank).collect();
        assert!(ranks.len() > 1);

        // Two models of one rank can stand either way.
        for pair in shown.windows(2) {
            let [(before, higher), (after, lower)] = pair else {
                unreachable!("each window has two");
            };
            assert!(lower <= higher, "{} after {}", after.text, before.text);
        }

        let text = shown
            .iter()
            .find(|(choice, _)| choice.value == example.id)
            .map(|(choice, _)| choice.text.as_str());
        let Model {
            display_name: name,
            accuracy_label: accuracy,
            size_mb: size,
            ..
        } = &example;
        let wanted = format!("{name} - {accuracy} ({size} MB)");
        assert_eq!(text, Some(wanted.as_str()));
    }
}

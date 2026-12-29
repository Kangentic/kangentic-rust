//! The Dictation tab: the cases of `dictation-settings-models.spec.ts`, `dictation-settings-search.spec.ts` and
//! `dictation-worker-unavailable.spec.ts` that are about it. The warm-up of the engine is of the app, and whether a model
//! fits in its closed list is seen in the walks. The models are those main lists: `fixtures/dictation-info.json`.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::shown_tabs::ShownTabs;
use super::{saved, with};

const NEMOTRON: &str = "nemotron-streaming-0.6b-en";
const PARAKEET: &str = "parakeet-tdt-0.6b-v3";
const PARAKEET_ENGLISH: &str = "parakeet-tdt-0.6b-en";
const LIVE_VALUE: &str = "dictation-live-model-line-value";
const REFINEMENT_VALUE: &str = "dictation-refinement-model-line-value";
const LIVE_SELECT: &str = "dictation-live-model-select";
const FINAL_SELECT: &str = "dictation-final-model-select";
const LANGUAGE_SELECT: &str = "dictation-language-select";

/// What main answers when this preset or choice runs, with no model on the disk.
fn recorded(mode: &str) -> Value {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/dictation-info.json");
    let text = std::fs::read_to_string(file).expect("the recording");
    let recording: Value = serde_json::from_str(&text).expect("a recording");
    let cases = recording["cases"].as_array().expect("cases").iter();
    let mut cases = cases.filter(|case| case["input"][0]["mode"] == mode);
    cases.next().expect("a case of this mode")["output"].clone()
}

/// The Best preset on a capable machine, with these models on its disk.
fn best(installed: &[&str]) -> Value {
    let running = json!({
        "installedModels": installed, "selectedLiveModelId": NEMOTRON, "selectedFinalModelId": PARAKEET,
        "workerUnavailable": false,
    });
    with(recorded("accurate"), running)
}

fn model(id: &str) -> Value {
    let info = recorded("custom");
    let lists =
        ["liveModels", "finalModels"].map(|list| info[list].as_array().cloned().expect("models"));
    let mut models = lists.into_iter().flatten();
    models
        .find(|model| model["id"] == id)
        .expect("a model main lists")
}

fn name(id: &str) -> String {
    model(id)["displayName"]
        .as_str()
        .expect("a name")
        .to_owned()
}

fn ready_text(id: &str) -> String {
    format!("{}, {} MB", name(id), model(id)["sizeMb"])
}

fn dictating(settings: Value, info: Value) -> TabPage {
    TabPage::open(
        "dictation",
        json!({ "global": { "dictation": with(json!({ "enabled": true }), settings) } }),
        json!({ "dictation.getInfo": { "ok": info } }),
    )
}

fn text(page: &TabPage, name: &str) -> String {
    page.get(name).text
}

/// The value a list shows.
fn chosen(page: &TabPage, name: &str) -> String {
    let elements = page.elements().into_iter();
    let mut after = elements.skip_while(|element| element.attribute("data-testid") != Some(name));
    let option = after.find(|element| element.attribute("selected") == Some("true"));
    let option = option.expect("a chosen entry");
    option.attribute("value").expect("its value").to_owned()
}

fn licenses(page: &TabPage) -> Vec<String> {
    let elements = page.elements().into_iter();
    let links = elements
        .filter(|element| element.attribute("data-testid") == Some("dictation-license-link"));
    links.map(|link| link.text).collect()
}

/// The changes of the settings since the last look, and nothing else that was asked.
fn written(page: &TabPage) -> Vec<Value> {
    let asked = page.asked().into_iter();
    asked.filter(|ask| ask[0] == "config.set").collect()
}

fn asks_for_info(page: &TabPage) -> Vec<Value> {
    let asked = page.asked().into_iter();
    asked
        .filter(|ask| ask[0] == "dictation.getInfo")
        .map(|ask| ask[1][0].clone())
        .collect()
}

fn download(page: &mut TabPage, progress: Value) {
    let base = json!({ "downloadedBytes": 0, "totalBytes": 0 });
    let state = json!({ "modelProgress": with(base, progress) });
    page.inside(|tabs: &ShownTabs| tabs.fill(&state));
}

fn downloading(page: &mut TabPage, id: &str, share: u32) {
    let progress = json!({
        "modelId": id, "status": "downloading", "modelDownloadedBytes": share, "modelTotalBytes": 100,
    });
    download(page, progress);
}

fn has_class(page: &TabPage, name: &str, class: &str) -> bool {
    let classes = page
        .get(name)
        .attribute("class")
        .unwrap_or_default()
        .to_owned();
    classes.split(' ').any(|known| known == class)
}

#[test]
fn mode_offers_the_presets_and_custom_with_best_first() {
    let page = dictating(json!({}), best(&[]));
    let names = ["accurate", "balanced", "fast", "custom"];
    let shown = names.map(|name| text(&page, &format!("dictation-preset-{name}")));
    assert_eq!(shown, ["Best", "Balanced", "Light", "Custom"]);
    assert!(page.is_checked("dictation-preset-accurate"));
    assert!(page.find(LIVE_SELECT).is_none());
    let whole: String = page.elements()[0].text.clone();
    assert!(!whole.contains("Punctuation"));
}

#[test]
fn a_weak_machine_starts_on_light() {
    let weak = with(best(&[]), json!({ "tier": "streaming-tiny" }));
    assert!(dictating(json!({}), weak).is_checked("dictation-preset-fast"));
}

#[test]
fn each_line_names_its_model_and_how_far_it_is() {
    let mut page = dictating(json!({}), best(&[NEMOTRON]));
    assert_eq!(text(&page, LIVE_VALUE), ready_text(NEMOTRON));
    assert_eq!(text(&page, REFINEMENT_VALUE), ready_text(PARAKEET));
    assert!(has_class(&page, REFINEMENT_VALUE, "text-fg-muted"));
    downloading(&mut page, PARAKEET, 42);
    assert_eq!(
        text(&page, REFINEMENT_VALUE),
        format!("{}, 42%", name(PARAKEET))
    );
    let bar = page.get("role=progressbar");
    assert_eq!(bar.attribute("aria-valuenow"), Some("42"));
    assert_eq!(
        bar.attribute("aria-label"),
        Some("Refinement model downloaded")
    );
    assert!(page.find("role=progressbar@1").is_none());
}

#[test]
fn a_model_that_has_come_reads_ready_while_the_next_one_comes() {
    let mut page = dictating(json!({}), best(&[]));
    downloading(&mut page, NEMOTRON, 50);
    assert_eq!(text(&page, LIVE_VALUE), format!("{}, 50%", name(NEMOTRON)));
    page.asked();
    downloading(&mut page, NEMOTRON, 60);
    assert!(asks_for_info(&page).is_empty());

    let answers = json!({ "dictation.getInfo": { "ok": best(&[NEMOTRON]) } });
    let answers = serde_json::from_value(answers).expect("answers");
    page.tabs().main.answers.replace(answers);
    downloading(&mut page, PARAKEET, 10);
    assert_eq!(asks_for_info(&page).len(), 1);
    assert_eq!(
        text(&page, REFINEMENT_VALUE),
        format!("{}, 10%", name(PARAKEET))
    );
    assert_eq!(text(&page, LIVE_VALUE), ready_text(NEMOTRON));
}

#[test]
fn an_error_names_one_model_and_the_other_stays_queued() {
    for (failed, failed_value, waiting, waiting_value) in [
        (PARAKEET, REFINEMENT_VALUE, NEMOTRON, LIVE_VALUE),
        (NEMOTRON, LIVE_VALUE, PARAKEET, REFINEMENT_VALUE),
    ] {
        let mut page = dictating(json!({}), best(&[]));
        download(
            &mut page,
            json!({ "modelId": failed, "status": "error", "error": "No space left on device" }),
        );
        assert_eq!(
            text(&page, failed_value),
            format!("Download failed, {}", name(failed))
        );
        assert_eq!(text(&page, waiting_value), ready_text(waiting));
        assert!(has_class(&page, waiting_value, "text-fg-muted"));
    }
}

#[test]
fn a_slot_with_no_model_reads_none_and_has_no_license() {
    let info = with(best(&[]), json!({ "selectedFinalModelId": null }));
    let page = dictating(json!({}), info);
    assert_eq!(text(&page, REFINEMENT_VALUE), "None");
    assert_eq!(licenses(&page), ["NVIDIA Open Model License"]);
}

#[test]
fn with_no_model_at_all_there_is_no_line_for_licenses() {
    const LICENSES: &str = "dictation-license";
    let nothing = json!({ "selectedLiveModelId": null, "selectedFinalModelId": null });
    let page = dictating(json!({}), with(best(&[]), nothing));
    assert_eq!(text(&page, LIVE_VALUE), "None");
    assert_eq!(text(&page, REFINEMENT_VALUE), "None");
    assert!(page.find(LICENSES).is_none());
    assert!(dictating(json!({}), best(&[])).find(LICENSES).is_some());
}

#[test]
fn each_license_shows_once_and_opens_outside() {
    let mut page = dictating(json!({}), best(&[]));
    assert_eq!(licenses(&page), ["NVIDIA Open Model License", "CC-BY-4.0"]);
    page.asked();
    page.click("dictation-license-link@1");
    let url = "https://creativecommons.org/licenses/by/4.0/";
    assert_eq!(page.asked(), [json!(["shell.openExternal", [url]])]);
}

#[test]
fn a_cloud_refinement_reads_so_and_has_no_license() {
    let settings = json!({ "mode": "custom", "engineMode": "remote", "liveModelId": NEMOTRON });
    let page = dictating(settings, best(&[]));
    assert_eq!(chosen(&page, FINAL_SELECT), "cloud");
    assert!(page.find("dictation-cloud-fields").is_some());
    assert_eq!(text(&page, REFINEMENT_VALUE), "Cloud endpoint");
    assert_eq!(licenses(&page), ["NVIDIA Open Model License"]);
}

#[test]
fn custom_starts_on_the_models_that_ran() {
    let mut page = dictating(json!({}), best(&[]));
    page.asked();
    page.click("dictation-preset-balanced");
    assert_eq!(
        written(&page),
        [saved(
            json!({ "dictation": { "mode": "balanced", "engineMode": "auto" } })
        )]
    );
    page.click("dictation-preset-custom");
    let models = json!({ "mode": "custom", "liveModelId": PARAKEET, "modelId": "none" });
    assert_eq!(written(&page), [saved(json!({ "dictation": models }))]);
    assert_eq!(chosen(&page, LIVE_SELECT), PARAKEET);
    assert_eq!(chosen(&page, FINAL_SELECT), "none");
}

#[test]
fn a_language_in_a_preset_saves_no_models() {
    let mut page = dictating(json!({ "mode": "balanced" }), best(&[]));
    page.asked();
    page.choose(LANGUAGE_SELECT, "de");
    let change = json!({ "dictation": { "language": "de", "engineMode": "auto" } });
    assert_eq!(written(&page), [saved(change)]);
    assert!(page.is_checked("dictation-preset-balanced"));
}

#[test]
fn a_language_in_custom_keeps_the_models_that_know_it() {
    let kept = json!({ "dictation": { "language": "de" } });
    let light = json!({ "dictation": {
        "language": "de", "engineMode": "auto", "liveModelId": "whisper-base-multi", "modelId": "none",
    } });
    for (settings, expected) in [
        (json!({ "liveModelId": PARAKEET, "modelId": "none" }), &kept),
        (
            json!({ "liveModelId": PARAKEET, "engineMode": "remote" }),
            &kept,
        ),
        (
            json!({ "liveModelId": NEMOTRON, "engineMode": "remote", "modelId": PARAKEET }),
            &light,
        ),
        (
            json!({ "liveModelId": PARAKEET, "modelId": PARAKEET_ENGLISH }),
            &light,
        ),
    ] {
        let mut page = dictating(
            with(json!({ "mode": "custom" }), settings),
            recorded("custom"),
        );
        page.asked();
        page.choose(LANGUAGE_SELECT, "de");
        assert_eq!(written(&page), [saved(expected.clone())]);
    }
}

#[test]
fn a_preset_puts_the_engine_back_on_the_machine() {
    let settings = json!({ "mode": "custom", "engineMode": "remote", "liveModelId": NEMOTRON });
    let mut page = dictating(settings, best(&[]));
    page.asked();
    page.click("dictation-preset-accurate");
    let change = json!({ "dictation": { "mode": "accurate", "engineMode": "auto" } });
    assert_eq!(written(&page), [saved(change)]);
    assert_eq!(text(&page, REFINEMENT_VALUE), ready_text(PARAKEET));
}

#[test]
fn custom_lists_the_most_accurate_model_first() {
    // Main lists them the other way round here, so that the order is the tab's.
    let mut info = recorded("custom");
    for list in ["liveModels", "finalModels"] {
        let models = info[list].as_array_mut().expect("models");
        models.sort_by_key(|model| model["accuracyRank"].as_u64());
    }
    let page = dictating(json!({ "mode": "custom" }), info.clone());
    let options: Vec<_> = page
        .elements()
        .into_iter()
        .filter_map(|element| {
            let id = element.attribute("value")?.to_owned();
            element.text.ends_with(" MB)").then_some((id, element.text))
        })
        .collect();
    let live = info["liveModels"].as_array().expect("models").len();
    let refining = info["finalModels"].as_array().expect("models").len();
    assert_eq!(options.len(), live + refining);
    for slot in [&options[..live], &options[live..]] {
        let ranks: Vec<_> = slot
            .iter()
            .map(|(id, _)| model(id)["accuracyRank"].as_u64())
            .collect();
        assert!(
            ranks.is_sorted_by(|first, second| first >= second),
            "{ranks:?}"
        );
        assert!(ranks.first() != ranks.last());
    }
    let shown = options
        .iter()
        .find(|(id, _)| id == NEMOTRON)
        .expect("the model");
    let nemotron = model(NEMOTRON);
    let accuracy = nemotron["accuracyLabel"].as_str().expect("a word");
    let expected = format!(
        "{} - {accuracy} ({} MB)",
        name(NEMOTRON),
        nemotron["sizeMb"]
    );
    assert_eq!(shown.1, expected);
}

#[test]
fn the_models_of_custom_and_the_cloud_are_saved() {
    let settings = json!({ "mode": "custom", "liveModelId": PARAKEET, "modelId": PARAKEET });
    let mut page = dictating(settings, recorded("custom"));
    page.asked();
    page.choose(LIVE_SELECT, NEMOTRON);
    assert_eq!(
        written(&page),
        [saved(json!({ "dictation": { "liveModelId": NEMOTRON } }))]
    );
    page.choose(FINAL_SELECT, "none");
    let change = json!({ "dictation": { "engineMode": "auto", "modelId": "none" } });
    assert_eq!(written(&page), [saved(change)]);
    page.choose(FINAL_SELECT, "cloud");
    let change = json!({ "dictation": { "engineMode": "remote", "mode": "custom" } });
    assert_eq!(written(&page), [saved(change)]);
    for (label, key) in [
        ("aria-label=Cloud transcription endpoint", "url"),
        ("aria-label=Cloud transcription API key", "apiKey"),
        ("aria-label=Cloud transcription model", "model"),
    ] {
        page.type_in(label, "typed");
        assert!(written(&page).is_empty());
        page.leave(label);
        let change = json!({ "dictation": { "remote": { key: "typed" } } });
        assert_eq!(written(&page), [saved(change)]);
    }
}

#[test]
fn a_dictation_that_crashed_says_so_and_lists_no_models() {
    for (error, expected) in [
        (
            json!({ "workerError": "exit code 3 (SIGSEGV)" }),
            "Dictation stopped after repeated crashes (exit code 3 (SIGSEGV)). Restart Kangentic to try again.",
        ),
        (
            json!({}),
            "Dictation stopped after repeated crashes. Restart Kangentic to try again.",
        ),
    ] {
        let crashed = with(best(&[]), json!({ "workerUnavailable": true }));
        let page = dictating(json!({}), with(crashed, error));
        assert_eq!(text(&page, "dictation-worker-unavailable"), expected);
        assert!(page.find(LANGUAGE_SELECT).is_some());
        assert!(page.find("dictation-model-lines").is_none());
    }
    let page = dictating(json!({}), best(&[]));
    assert!(page.find("dictation-worker-unavailable").is_none());
    assert!(page.find("dictation-model-lines").is_some());
}

#[test]
fn the_switch_shows_the_rest_and_the_rest_is_saved() {
    let state = json!({ "global": { "dictation": { "enabled": false } } });
    let mut page = TabPage::open("dictation", state, json!({}));
    assert!(page.find("dictation-release-buffer").is_none());
    page.asked();
    page.click("aria-label=Voice dictation@1");
    assert_eq!(
        written(&page),
        [saved(json!({ "dictation": { "enabled": true } }))]
    );
    page.type_in("dictation-release-buffer", "0");
    assert_eq!(
        written(&page),
        [saved(json!({ "dictation": { "releaseBufferMs": 0 } }))]
    );
    assert!(page.elements().iter().any(|element| element.text == "Off"));
    page.click("aria-label=Auto-submit");
    assert_eq!(
        written(&page),
        [saved(json!({ "dictation": { "autoSubmit": false } }))]
    );
    page.click("dictation-rebind-cta");
    assert_eq!(page.asked(), [json!(["navigate", ["hotkeys"]])]);
}

/// The words are of the language and of the cloud, which show only while dictation is on.
#[test]
fn a_search_for_a_hidden_row_shows_the_switch_that_brings_it() {
    const SWITCH: &str = "aria-label=Voice dictation";
    let off = json!({ "global": { "dictation": { "enabled": false } } });
    let mut page = TabPage::open("dictation", off, json!({}));
    for (words, is_shown) in [("multilingual", true), ("endpoint", true), ("zzz", false)] {
        page.search(words);
        assert_eq!(page.find(SWITCH).is_some(), is_shown, "{words}");
    }
    let mut page = dictating(json!({}), best(&[]));
    page.search("multilingual");
    assert!(page.find(SWITCH).is_none());
    assert!(page.find(LANGUAGE_SELECT).is_some());
}

#[test]
fn no_engine_and_the_one_it_stands_for_ask_once() {
    let mut page = dictating(json!({ "engineMode": null }), best(&[]));
    assert_eq!(asks_for_info(&page)[0]["engineMode"], "auto");
    page.inside(|tabs| tabs.fill(&json!({ "global": { "dictation": { "engineMode": "auto" } } })));
    assert!(asks_for_info(&page).is_empty());
}

#[test]
fn the_share_of_a_download_is_a_whole_percent_up_to_100() {
    let mut page = dictating(json!({}), best(&[]));
    for (bytes, total, percent) in [(429, 1000, 42), (1200, 1000, 100), (5, 0, 0)] {
        let progress = json!({
            "modelId": NEMOTRON, "status": "downloading", "modelDownloadedBytes": bytes, "modelTotalBytes": total,
        });
        download(&mut page, progress);
        assert_eq!(
            text(&page, LIVE_VALUE),
            format!("{}, {percent}%", name(NEMOTRON))
        );
    }
}

#[test]
fn main_is_asked_again_when_a_download_ends() {
    let mut page = dictating(json!({}), best(&[]));
    downloading(&mut page, NEMOTRON, 50);
    page.asked();
    page.inside(|tabs| tabs.fill(&json!({ "modelProgress": null })));
    assert_eq!(asks_for_info(&page).len(), 1);
}

#[test]
fn the_cloud_shows_what_is_stored() {
    let remote =
        json!({ "url": "https://speech.example.com/v1", "apiKey": "a-key", "model": "whisper" });
    let settings = json!({ "mode": "custom", "engineMode": "remote", "liveModelId": NEMOTRON, "remote": remote });
    let page = dictating(settings, best(&[]));
    for (label, stored) in [
        ("endpoint", "https://speech.example.com/v1"),
        ("API key", "a-key"),
        ("model", "whisper"),
    ] {
        let field = page.get(&format!("aria-label=Cloud transcription {label}"));
        assert_eq!(field.attribute("value"), Some(stored));
    }
}

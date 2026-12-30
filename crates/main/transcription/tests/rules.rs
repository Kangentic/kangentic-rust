//! The rules against recordings of the original.

use std::sync::{Arc, Mutex};

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{DictationEngineId, DictationRemoteEndpoint};
use kangentic_transcription::engines::{
    BoxFuture, CloudAnswer, CloudEngine, CloudHttp, CloudRequest, SessionOptions,
    TranscriptionEngine, build_offline_config,
};
use kangentic_transcription::hardware::select_tier;
use kangentic_transcription::info::{build_dictation_info, primary_model};
use kangentic_transcription::models::registry::{
    MODELS, final_capable_models, get_model, live_capable_models,
};
use kangentic_transcription::pcm::{concat_int16_to_float32, int16_to_float32};
use kangentic_transcription::selection::{
    EngineSelection, compute_engine_key, engine_info, final_needs_sentence_case, list_engine_infos,
    select_engine,
};
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn doubles(samples: &[f32]) -> Vec<f64> {
    samples.iter().copied().map(f64::from).collect()
}

#[test]
fn samples_become_numbers_as_in_the_original() {
    for case in cases("int16-to-float32") {
        case.assert_returns(&doubles(&int16_to_float32(&case.argument::<Vec<i16>>(0))));
    }
    for case in cases("concat-int16-to-float32") {
        case.assert_returns(&doubles(&concat_int16_to_float32(
            &case.argument::<Vec<Vec<i16>>>(0),
        )));
    }
}

#[test]
fn each_engine_describes_itself_as_in_the_original() {
    // The recording lists the module's constants by name.
    let all = [
        DictationEngineId::ChunkedOffline,
        DictationEngineId::RemoteOpenai,
        DictationEngineId::Hybrid,
        DictationEngineId::SherpaOnnx,
        DictationEngineId::WhisperCpp,
        DictationEngineId::Stub,
    ];
    let case = &cases("engine-infos")[0];
    case.assert_returns(&all.map(engine_info));
    cases("list-engine-infos")[0].assert_returns(&list_engine_infos());
}

#[test]
fn the_models_are_the_originals() {
    cases("models")[0].assert_returns(&MODELS);
    let live: Vec<_> = live_capable_models().map(|model| model.id).collect();
    cases("live-capable-models")[0].assert_returns(&live);
    let finals: Vec<_> = final_capable_models().map(|model| model.id).collect();
    cases("final-capable-models")[0].assert_returns(&finals);
    for case in cases("model-languages") {
        case.assert_returns(&get_model(&case.argument::<String>(0)).map(|model| model.languages()));
    }
}

#[test]
fn a_computer_gets_the_same_tier() {
    for case in cases("select-tier") {
        case.assert_returns(&select_tier(&case.argument(0)));
    }
}

#[test]
fn settings_lead_to_the_same_engine() {
    for case in cases("select-engine") {
        let config = case.argument(1);
        let selected = select_engine(&case.argument(0), &config);
        let mut written = serde_json::to_value(&selected).unwrap();
        written["models"] = selected.models.iter().map(|model| model.id).collect();
        case.assert_returns(&json!({
            "selected": written,
            "sentenceCase": final_needs_sentence_case(&selected),
            "key": compute_engine_key(&selected, &config),
        }));
    }
}

#[test]
fn a_selection_is_written_as_in_the_original_and_reads_back() {
    for case in cases("select-engine-whole") {
        let selected = select_engine(&case.argument(0), &case.argument(1));
        case.assert_returns(&selected);
        let text = serde_json::to_string(&selected).unwrap();
        assert_eq!(
            serde_json::from_str::<EngineSelection>(&text).unwrap(),
            selected
        );
    }
}

#[test]
fn the_settings_panel_gets_the_same_facts() {
    for case in cases("build-dictation-info") {
        let info = build_dictation_info(
            case.argument(0),
            &case.argument(1),
            case.argument(2),
            false,
            None,
        );
        case.assert_returns(&info);
    }
    for case in cases("primary-model") {
        let models: Vec<_> = case
            .argument::<Vec<String>>(0)
            .iter()
            .filter_map(|id| get_model(id))
            .collect();
        case.assert_returns(&primary_model(&models).map(|model| model.id));
    }
}

#[test]
fn an_offline_model_is_loaded_with_the_same_settings() {
    for case in cases("build-offline-config") {
        case.assert_returns(&build_offline_config(
            &case.argument(0),
            &case.argument::<String>(1),
        ));
    }
}

/// Answers every post with the same thing, and keeps what was posted.
struct FakeCloud {
    answer: Result<CloudAnswer, String>,
    posted: Mutex<Vec<CloudRequest>>,
}

impl CloudHttp for FakeCloud {
    fn post(&self, request: CloudRequest) -> BoxFuture<Result<CloudAnswer, String>> {
        self.posted.lock().unwrap().push(request);
        let answer = self.answer.clone();
        Box::pin(async { answer })
    }
}

/// Says `frames` to a cloud engine whose endpoint answers `status` and `body`.
async fn ask_cloud(
    endpoint: Value,
    frames: &[Vec<i16>],
    answer: Result<(u16, &str), &str>,
) -> (Result<String, String>, Vec<CloudRequest>) {
    let http = Arc::new(FakeCloud {
        answer: answer
            .map(|(status, body)| CloudAnswer {
                status,
                body: body.to_owned(),
            })
            .map_err(str::to_owned),
        posted: Mutex::default(),
    });
    let endpoint: DictationRemoteEndpoint = serde_json::from_value(endpoint).unwrap();
    let engine = CloudEngine::new(http.clone(), endpoint);
    let session = engine
        .create_session(SessionOptions::partials(|_| {}))
        .unwrap();
    for frame in frames {
        session.push(frame);
    }
    let text = session.finalize().await.map_err(|error| error.to_string());
    let posted = http.posted.lock().unwrap().clone();
    (text, posted)
}

#[tokio::test]
async fn the_cloud_gets_the_same_wav() {
    for case in cases("encode-wav") {
        let frames: Vec<Vec<i16>> = case.argument(0);
        if frames.is_empty() {
            continue;
        }
        let endpoint = json!({ "url": "https://speech.example/v1" });
        let (_, posted) = ask_cloud(endpoint, &frames, Ok((200, "{}"))).await;
        case.assert_returns(&posted[0].wav);
    }
}

#[tokio::test]
async fn the_cloud_gets_the_key_and_the_model() {
    let frames = [vec![0; 16]];
    let endpoint =
        json!({ "url": "https://speech.example/v1", "apiKey": "secret", "model": "whisper-large" });
    let (text, posted) = ask_cloud(endpoint, &frames, Ok((200, r#"{"text":"  Hello.  "}"#))).await;
    assert_eq!(text.unwrap(), "Hello.");
    assert_eq!(posted[0].url, "https://speech.example/v1");
    assert_eq!(posted[0].api_key.as_deref(), Some("secret"));
    assert_eq!(posted[0].model, "whisper-large");

    let endpoint = json!({ "url": "https://speech.example/v1", "apiKey": "" });
    let (_, posted) = ask_cloud(endpoint, &frames, Ok((200, "{}"))).await;
    assert_eq!(posted[0].api_key, None);
    assert_eq!(posted[0].model, "whisper-1");
}

#[tokio::test]
async fn a_cloud_failure_says_what_the_original_says() {
    let frames = [vec![0; 16]];
    let endpoint = || json!({ "url": "https://speech.example/v1" });
    let no_endpoint = "No cloud endpoint configured. Set it under Settings > Dictation > Cloud.";
    // The missing endpoint is noticed before the missing sound.
    assert_eq!(
        ask_cloud(json!({}), &[], Ok((200, "{}")))
            .await
            .0
            .unwrap_err(),
        no_endpoint
    );
    let (silent, posted) = ask_cloud(endpoint(), &[], Ok((200, "{}"))).await;
    assert_eq!((silent.unwrap().as_str(), posted.len()), ("", 0));

    let (failed, _) = ask_cloud(endpoint(), &frames, Err("fetch failed")).await;
    assert_eq!(failed.unwrap_err(), "fetch failed");
    for case in cases("cloud-answer") {
        let body: String = case.argument(1);
        let (text, _) = ask_cloud(endpoint(), &frames, Ok((case.argument(0), &body))).await;
        case.assert_result(&text);
    }
}

#[test]
fn a_model_in_a_log_line_is_named_by_its_id_alone() {
    let model = get_model("whisper-tiny-en").unwrap();
    assert_eq!(format!("{model:?}"), "ModelDef(whisper-tiny-en)");
}

/// An answer that only begins like JSON is no text to type.
#[tokio::test]
async fn a_cloud_answer_that_only_starts_as_json_is_an_error() {
    let frames = [vec![0; 16]];
    for body in ["true story", "nullx", "false alarm"] {
        let endpoint = json!({ "url": "https://speech.example/v1" });
        let (text, _) = ask_cloud(endpoint, &frames, Ok((200, body))).await;
        assert!(text.is_err(), "{body}");
    }
}

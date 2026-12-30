//! The app's own dictation service behind the messages, over a worker that is no process and a disk in memory.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_shared_types::{
    DictationConfig, DictationEngineMode, DictationMode, DictationStartOptions,
};
use kangentic_transcription::engines::BoxFuture;
use kangentic_transcription::hardware::{Computer, HardwareDetector, Processors};
use kangentic_transcription::messages::WorkerRequest;
use kangentic_transcription::models::{Downloader, ModelStore};
use kangentic_transcription::service::{ServiceParts, TranscriptionService};

use super::fake_worker::World;
use super::outside::{FakeDisk, FakeHost, FakeReports, folder_of};
use crate::transcription::Transcriber;

/// A computer with no graphics card to speak of.
struct Plain;

impl Computer for Plain {
    fn platform(&self) -> String {
        "linux".to_owned()
    }

    fn arch(&self) -> String {
        "x64".to_owned()
    }

    fn processors(&self) -> Processors {
        Processors {
            count: 32,
            model: "A processor".to_owned(),
        }
    }

    fn total_memory_bytes(&self) -> u64 {
        66_185_031_680
    }

    fn processor_flags(&self) -> Option<String> {
        None
    }

    fn graphics_vendors(&self) -> Option<Vec<u32>> {
        None
    }

    fn run(
        &self,
        _: &'static str,
        _: &'static [&'static str],
        _: Duration,
    ) -> BoxFuture<Option<String>> {
        Box::pin(async { None })
    }

    fn gl_renderer(&self) -> BoxFuture<Option<String>> {
        Box::pin(async { None })
    }
}

#[tokio::test]
async fn the_messages_download_warm_and_feed_the_apps_own_dictation() {
    let world = Arc::new(World::default());
    world.answers_loads.store(true, Ordering::SeqCst);
    let disk = Arc::new(FakeDisk::default());
    let host = Arc::new(FakeHost::default());
    let downloader = Downloader::new(Arc::<FakeDisk>::clone(&disk), Arc::<FakeHost>::clone(&host));
    let service = TranscriptionService::new(ServiceParts {
        client: world.client(),
        models: ModelStore::new(downloader, Arc::new(folder_of)),
        hardware: HardwareDetector::new(Arc::new(Plain)),
        reports: Arc::new(FakeReports::default()),
    });
    let config = DictationConfig {
        enabled: Some(true),
        engine_mode: Some(DictationEngineMode::Auto.into()),
        mode: Some(DictationMode::Fast.into()),
        language: Some("en".to_owned()),
        ..DictationConfig::default()
    };

    Transcriber::download_model(&service, &config)
        .await
        .unwrap();
    assert!(host.requests_for("streaming-zipformer-en") > 0);

    Transcriber::prewarm(&service, Some(config)).await;
    let sent = world.worker().sent();
    let warms = |request: &WorkerRequest| matches!(request, WorkerRequest::Prewarm { .. });
    assert!(sent.iter().any(warms), "{sent:?}");

    let options = DictationStartOptions {
        engine_mode: DictationEngineMode::Auto.into(),
        model_id: Some(None),
        live_model_id: Some(None),
        mode: Some(DictationMode::Fast.into()),
        language: "en".to_owned(),
    };
    let started = Transcriber::start(&service, options).await.unwrap();
    Transcriber::ingest(&service, &started.dictation_session_id, vec![7, -8]);
    let frame = WorkerRequest::Push {
        dictation_session_id: started.dictation_session_id,
        pcm: vec![7, -8],
    };
    assert_eq!(world.worker().sent().last(), Some(&frame));
}

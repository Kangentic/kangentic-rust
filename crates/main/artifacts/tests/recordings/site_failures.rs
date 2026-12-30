//! What the artifact server answers when there is nothing to give, or reading it fails.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::server::request::Served;
use kangentic_artifacts::server::site::{AnswerBody, ArtifactSite, Head, ServedArtifact};

use super::serve::no_viewer;
use super::support::{machine, plain_error};

const PORT: u16 = 5000;

#[derive(Default)]
struct Told(Mutex<usize>);

impl ErrorReports for Told {
    fn report_handled_error(&self, _error: &Caught, _details: ReportDetails) -> bool {
        *self.0.lock().unwrap() += 1;
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// An artifact that only reads, and fails at the file named `broken.css`.
struct OnlyReads;

#[async_trait]
impl ServedArtifact for OnlyReads {
    async fn read(&self, _content: Served, file: &str) -> Result<Option<Vec<u8>>> {
        if file == "broken.css" {
            return Err(plain_error("the disk failed"));
        }
        Ok(Some(b"p{}".to_vec()))
    }
}

fn get(target: String) -> Head {
    Head {
        method: "GET".to_owned(),
        target,
        host: Some(format!("127.0.0.1:{PORT}")),
        range: None,
        if_range: None,
        if_none_match: None,
    }
}

#[tokio::test]
async fn a_file_that_fails_to_load_is_an_empty_answer_and_is_reported() {
    let told = Arc::new(Told::default());
    let site = ArtifactSite::new(PORT, no_viewer(), machine(), told.clone());
    assert_eq!(site.origin(), "http://127.0.0.1:5000");
    let token = site.register("key", Arc::new(OnlyReads)).unwrap();
    let answer = site.answer(&get(format!("/a/{token}/v1/broken.css"))).await;
    assert_eq!(answer.status, 500);
    assert!(matches!(answer.body, AnswerBody::Nothing));
    assert_eq!(*told.0.lock().unwrap(), 1);
}

/// A quarter of what the server keeps for each file, and how often each was read.
#[derive(Default)]
struct Large(Mutex<Vec<String>>);

#[async_trait]
impl ServedArtifact for Large {
    async fn read(&self, _content: Served, file: &str) -> Result<Option<Vec<u8>>> {
        self.0.lock().unwrap().push(file.to_owned());
        // So that a second request for it finds nothing kept yet either.
        tokio::task::yield_now().await;
        Ok(Some(vec![0; 16 * 1024 * 1024]))
    }
}

#[tokio::test]
async fn a_file_that_two_requests_loaded_at_once_counts_once_against_what_is_kept() {
    let told = Arc::new(Told::default());
    let site = ArtifactSite::new(PORT, no_viewer(), machine(), told);
    let large = Arc::new(Large::default());
    let token = site.register("key", large.clone()).unwrap();
    let ask = async |file: &str| {
        let answer = site.answer(&get(format!("/a/{token}/v1/{file}"))).await;
        assert_eq!(answer.status, 200, "{file}");
    };
    tokio::join!(ask("a.bin"), ask("a.bin"));
    for file in ["b.bin", "c.bin", "d.bin"] {
        ask(file).await;
    }
    // Four quarters fit, so the first is still there.
    ask("a.bin").await;
    let read = large.0.lock().unwrap().clone();
    assert_eq!(read, ["a.bin", "a.bin", "b.bin", "c.bin", "d.bin"]);
}

#[tokio::test]
async fn what_is_not_there_to_give_is_not_found() {
    let site = ArtifactSite::new(PORT, no_viewer(), machine(), Arc::new(Told::default()));
    let token = site.register("key", Arc::new(OnlyReads)).unwrap();
    // No viewer page was built, and this artifact lists no files to check a version by.
    for target in ["/viewer/index.html".to_owned(), format!("/d/{token}/v1")] {
        let answer = site.answer(&get(target.clone())).await;
        assert_eq!(answer.status, 404, "{target}");
    }
    assert!(!OnlyReads.opens_files());
    let opened = OnlyReads.open(Served::Version(1), "a.css").await;
    assert!(opened.unwrap().is_none());
}

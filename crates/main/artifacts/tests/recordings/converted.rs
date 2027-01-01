//! Files made into pages.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::ArtifactCopySource;
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::originals::file::{
    ConvertedFile, FileAtPath, convert_file, convert_file_at, convert_file_with_pictures,
    decode_text, format_file_size, parse_delimited, safe_file_name, wrapper_page,
};
use kangentic_artifacts::originals::markdown::markdown_html;
use kangentic_artifacts::pictures::picture::{
    DecodedPicture, ENCODE_TIMEOUT, PICTURE_THREAD_TIMEOUT, PictureError, PictureJob,
    PictureThreads, PictureWork, Stop,
};
use kangentic_artifacts::store::{ArtifactFileInput, FileContent};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::ValueLocation;
use serde_json::{Value, json};

use super::support::load;

/// As `record.ts` shortens a long text.
fn shortened(text: String) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= 60_000 {
        return text;
    }
    let part = |units: &[u16]| String::from_utf16_lossy(units);
    format!(
        "{}: {} ... {}",
        units.len(),
        part(&units[..5_000]),
        part(&units[units.len() - 500..])
    )
}

pub fn shown_files(files: &[ArtifactFileInput]) -> Vec<Value> {
    files
        .iter()
        .map(|file| match &file.content {
            FileContent::Bytes(bytes) => {
                json!([
                    file.path,
                    shortened(String::from_utf8_lossy(bytes).into_owned())
                ])
            }
            FileContent::CopyFrom(source) => {
                json!([file.path, format!("copy of {}", source.path), source.size])
            }
        })
        .collect()
}

fn shown(converted: &ConvertedFile) -> Value {
    json!({
        "kind": converted.kind,
        "files": shown_files(&converted.files),
        "readable": converted.readable,
        "defect": converted.defect.is_some(),
    })
}

fn latin1(text: &str) -> Vec<u8> {
    text.chars()
        .map(|character| u8::try_from(u32::from(character)).unwrap())
        .collect()
}

struct FakeWork(String);

impl PictureWork for FakeWork {
    fn run(
        &self,
        _job: PictureJob,
        _stop: &Stop,
    ) -> std::result::Result<DecodedPicture, PictureError> {
        match self.0.as_str() {
            "good" => Ok(DecodedPicture {
                png: b"png".to_vec(),
                width: 1,
                height: 1,
            }),
            "unreadable" => Err(PictureError::File("damaged")),
            _ => Err(PictureError::Encoding("bug".to_owned())),
        }
    }
}

pub fn pictures(answer: &str) -> PictureThreads {
    let work = Arc::new(FakeWork(answer.to_owned()));
    PictureThreads::new(work, PICTURE_THREAD_TIMEOUT, ENCODE_TIMEOUT)
}

#[test]
fn a_file_becomes_the_page_the_original_makes() {
    for (fixture, platform) in [
        ("converted-names", Platform::Windows),
        ("converted-names-posix", Platform::Linux),
    ] {
        for case in load(fixture) {
            let converted = convert_file(platform, &case.argument::<String>(0), b"x\0y".to_vec());
            case.assert_returns(&shown(&converted));
        }
    }
    for case in load("converted-texts") {
        let times = case
            .raw_argument(2)
            .and_then(Value::as_u64)
            .map_or(1, |times| usize::try_from(times).unwrap());
        let bytes = latin1(&case.argument::<String>(1)).repeat(times);
        case.assert_returns(&shown(&convert_file(
            Platform::Windows,
            &case.argument::<String>(0),
            bytes,
        )));
    }
}

#[test]
fn a_sample_of_each_kind_becomes_the_page_the_original_makes() {
    let samples = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/artifact-samples"
    );
    for case in load("converted-samples") {
        let name: String = case.argument(0);
        let bytes = std::fs::read(format!("{samples}/{name}")).unwrap();
        case.assert_returns(&shown(&convert_file(Platform::Windows, &name, bytes)));
    }
}

#[tokio::test]
async fn an_heic_gets_a_png_beside_it_or_its_card() {
    for case in load("converted-pictures") {
        let (name, answer): (String, String) = (case.argument(0), case.argument(1));
        let converted = convert_file_with_pictures(
            Platform::Windows,
            &name,
            b"heic".to_vec(),
            &pictures(&answer),
        )
        .await
        .unwrap();
        case.assert_returns(&shown(&converted));
    }
}

struct FakeFile {
    name: String,
    source: ArtifactCopySource,
    bytes: Vec<u8>,
    reads: Mutex<Vec<u64>>,
}

impl FakeFile {
    fn of(case: &Case) -> Self {
        let name: String = case.argument(0);
        let source = ArtifactCopySource::new(
            ValueLocation::Local,
            format!("/files/{name}"),
            case.argument(1),
        );
        Self {
            name,
            source,
            bytes: case.argument::<String>(2).into_bytes(),
            reads: Mutex::default(),
        }
    }
}

#[async_trait]
impl FileAtPath for FakeFile {
    fn file_name(&self) -> &str {
        &self.name
    }

    fn copy_from(&self) -> &ArtifactCopySource {
        &self.source
    }

    async fn read_bytes(&self, max_bytes: u64) -> Result<Vec<u8>> {
        self.reads.lock().unwrap().push(max_bytes);
        Ok(self.bytes.clone())
    }
}

#[tokio::test]
async fn a_file_on_a_disk_is_read_only_when_its_page_needs_it() {
    for case in load("converted-at") {
        let file = FakeFile::of(&case);
        let decoder = case.argument::<Option<String>>(3);
        let threads = decoder.as_deref().map(pictures);
        let converted = convert_file_at(Platform::Windows, &file, threads.as_ref())
            .await
            .unwrap();
        let mut answer = shown(&converted);
        answer["reads"] = json!(*file.reads.lock().unwrap());
        case.assert_returns(&answer);
    }
}

#[derive(Default)]
struct Reports(Mutex<Vec<(String, Value)>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let name = error.error().name.clone().unwrap();
        self.0.lock().unwrap().push((name, json!(details.tags)));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The cases of `convert-file-reporting.test.ts`.
#[tokio::test]
async fn a_picture_thread_that_failed_is_reported_and_a_bad_picture_is_not() {
    for (answer, expected) in [
        (
            "broken",
            vec![
                json!({ "file_kind": "heic", "thread_outcome": "failed", "thread_error": "Error" }),
            ],
        ),
        ("unreadable", vec![]),
        ("good", vec![]),
    ] {
        let reports = Arc::new(Reports::default());
        let conversions =
            FileConversions::new(Platform::Linux, Arc::new(pictures(answer)), reports.clone());
        for _ in 0..2 {
            let converted = conversions.convert("Family photo.heic", b"heic".to_vec());
            assert_eq!(converted.await.unwrap().files[0].path, "Family photo.heic");
        }
        let sent = reports.0.lock().unwrap().clone();
        assert!(sent.iter().all(|(name, _)| name == "PictureThreadError"));
        let tags: Vec<Value> = sent
            .into_iter()
            .map(|(_, mut tags)| {
                // Which place reported it, which every reporter adds.
                tags.as_object_mut()
                    .unwrap()
                    .retain(|name, _| name.starts_with("thread_") || name == "file_kind");
                tags
            })
            .collect();
        assert_eq!(tags, expected, "{answer}");
    }
}

#[test]
fn names_sizes_and_tables_read_as_in_the_original() {
    for case in load("safe-names") {
        case.assert_returns(&safe_file_name(
            Platform::Windows,
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
    for case in load("file-sizes") {
        case.assert_returns(&format_file_size(case.argument(0)));
    }
    for case in load("delimited") {
        let separator = case.argument::<char>(1);
        case.assert_returns(&parse_delimited(
            &case.argument::<String>(0),
            separator,
            case.argument(2),
        ));
    }
    for case in load("decoded-text") {
        case.assert_returns(&decode_text(&latin1(&case.argument::<String>(0))));
    }
    for case in load("wrapper-page") {
        let page = wrapper_page(&case.argument::<String>(0), &case.argument::<String>(1));
        case.assert_returns(&String::from_utf8(page).unwrap());
    }
}

#[test]
fn markdown_becomes_the_html_the_original_makes() {
    for case in load("markdown") {
        case.assert_returns(&markdown_html(&case.argument::<String>(0)));
    }
}

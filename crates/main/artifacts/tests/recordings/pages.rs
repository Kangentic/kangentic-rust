//! Pages that are copied: the scripts, what is fetched for a copy, and how it is written.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::originals::claude::{
    HOLDS_ANOTHER_FRAME_SCRIPT, HOLDS_ONLY_A_FRAME_SCRIPT,
};
use kangentic_artifacts::originals::claude_canvas::{
    LEAVE_OUT_EDITOR_SCRIPT, READ_FRAME_SCRIPT, READ_LIST_SCRIPT, READ_MARKUP_SCRIPT,
};
use kangentic_artifacts::originals::link::{FRAME_ADDRESSES_SCRIPT, PAGE_ANSWER_SCRIPT};
use kangentic_artifacts::page::live_page::{FileAnswer, FileBody, PageFiles};
use kangentic_artifacts::page::page_copy::{
    SerializedPage, import_conditions, inline_files, kit_from_page, one_rule_per_line,
    serialize_kit_script, serialize_page_script, without_unused_font_slices,
};
use serde_json::{Value, json};
use tokio::task::yield_now;

use super::support::{load, plain_error};

const MEGABYTE: usize = 1024 * 1024;

#[test]
fn the_page_scripts_are_the_original_ones() {
    for case in load("serializer-scripts") {
        let mut picks = vec![".a \"b\"".to_owned(), "\u{2028}\\\u{7}$&".to_owned()];
        picks.extend((0..20).map(|index| format!("#n{index}")));
        case.assert_returns(&[
            serialize_page_script(""),
            serialize_page_script(LEAVE_OUT_EDITOR_SCRIPT),
            serialize_kit_script(&[]),
            serialize_kit_script(&picks),
        ]);
    }
    for case in load("copy-scripts") {
        case.assert_returns(&[
            READ_LIST_SCRIPT,
            READ_MARKUP_SCRIPT,
            READ_FRAME_SCRIPT,
            LEAVE_OUT_EDITOR_SCRIPT,
            PAGE_ANSWER_SCRIPT,
            FRAME_ADDRESSES_SCRIPT,
            HOLDS_ONLY_A_FRAME_SCRIPT,
            HOLDS_ANOTHER_FRAME_SCRIPT,
        ]);
    }
}

#[test]
fn a_page_is_known_by_its_shape() {
    for case in load("serialized-shapes") {
        let value = case.raw_argument(0).unwrap().clone();
        case.assert_returns(&SerializedPage::read(value).is_some());
    }
}

struct Parts(Vec<Vec<u8>>);

#[async_trait]
impl FileBody for Parts {
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        yield_now().await;
        Ok((!self.0.is_empty()).then(|| self.0.remove(0)))
    }
}

fn answer(bytes: Vec<u8>, content_type: Option<&str>) -> FileAnswer {
    FileAnswer {
        ok: true,
        content_length: None,
        content_type: content_type.map(str::to_owned),
        body: Box::new(Parts(vec![bytes])),
    }
}

type Answers = Box<dyn Fn(&str) -> Result<FileAnswer> + Send + Sync>;

/// A site, and what was asked of it.
pub struct Site {
    answers: Answers,
    asked: Mutex<Vec<String>>,
}

impl Site {
    pub fn new(answers: impl Fn(&str) -> Result<FileAnswer> + Send + Sync + 'static) -> Self {
        Self {
            answers: Box::new(answers),
            asked: Mutex::default(),
        }
    }

    /// Every address is the same picture.
    pub fn of(text: &'static str) -> Self {
        Self::new(move |_| Ok(answer(text.into(), Some("image/png"))))
    }

    fn recorded(site: Value) -> Self {
        Self::new(move |address| {
            let found = &site[address];
            if let Some(message) = found["throws"].as_str() {
                return Err(plain_error(message));
            }
            let status = found["status"].as_u64().unwrap_or(200);
            let header = |name: &str| found["headers"][name].as_str().map(str::to_owned);
            let text = |value: &Value| value.as_str().unwrap_or_default().as_bytes().to_vec();
            let parts = found["chunks"].as_array();
            let parts = parts.map_or_else(
                || vec![text(&found["text"])],
                |parts| parts.iter().map(text).collect(),
            );
            Ok(FileAnswer {
                ok: found.is_object() && (200..300).contains(&status),
                content_length: header("content-length"),
                content_type: header("content-type"),
                body: Box::new(Parts(parts)),
            })
        })
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl PageFiles for Site {
    async fn fetch(&self, address: &str) -> Result<FileAnswer> {
        self.asked.lock().unwrap().push(address.to_owned());
        yield_now().await;
        (self.answers)(address)
    }
}

#[tokio::test]
async fn a_page_is_copied_as_in_the_original() {
    for case in load("copied-pages") {
        let page: SerializedPage = case.argument(0);
        let site = Site::recorded(case.argument(1));
        let html = inline_files(&site, &page).await;
        let mut asked = site.asked();
        asked.sort();
        let kit = kit_from_page(&site, &page).await;
        let mut assets: Vec<(&String, String)> = kit
            .assets
            .iter()
            .map(|(name, bytes)| (name, String::from_utf8_lossy(bytes).into_owned()))
            .collect();
        assets.sort();
        case.assert_returns(&json!({
            "html": html,
            "asked": asked,
            "kit": { "sheets": kit.sheets, "page": kit.page, "fragments": kit.fragments, "assets": assets },
        }));
    }
}

#[test]
fn styles_are_read_as_in_the_original() {
    for case in load("font-slices") {
        let ranges: Vec<String> = case.argument(1);
        case.assert_returns(&without_unused_font_slices(
            &case.argument::<String>(0),
            &ranges,
        ));
    }
    for case in load("import-conditions") {
        case.assert_returns(&import_conditions(&case.argument::<String>(0)));
    }
    for case in load("rule-lines") {
        case.assert_returns(&one_rule_per_line(&case.argument::<String>(0)));
    }
}

// The rest are the cases of `artifact-originals.test.ts` about what is fetched.

fn page_of(images: &[String]) -> SerializedPage {
    let marks = (0..images.len()).map(|index| format!("<img src=\"kng-image-{index}\">"));
    SerializedPage::read(json!({
        "html": format!("<html>{}</html>", marks.collect::<String>()),
        "images": images, "styles": [], "attributeStyles": [], "base": "https://example.com/", "loaded": [],
        "fontRanges": [], "title": "Page", "width": 1280,
    }))
    .unwrap()
}

fn numbered(count: usize) -> Vec<String> {
    (0..count)
        .map(|index| format!("https://example.com/{index}.png"))
        .collect()
}

fn styled(styles: Value, loaded: Option<Vec<String>>) -> SerializedPage {
    SerializedPage {
        html: "<style data-kng=\"0\"></style>".to_owned(),
        styles: serde_json::from_value(styles).unwrap(),
        loaded,
        ..page_of(&[])
    }
}

fn data_url(text: &str) -> String {
    format!("data:image/png;base64,{}", BASE64_STANDARD.encode(text))
}

#[tokio::test]
async fn starts_no_further_fetch_once_the_bytes_taken_pass_30_mb() {
    let site = Site::new(|address| {
        let is_first = address.ends_with("/0.png");
        let bytes = if is_first {
            vec![0; 31 * MEGABYTE]
        } else {
            b"small".to_vec()
        };
        Ok(answer(bytes, Some("image/png")))
    });
    let html = inline_files(&site, &page_of(&numbered(8))).await;
    assert_eq!(site.asked().len(), 6);
    assert_eq!(html, format!("<html>{}</html>", "<img src=\"\">".repeat(8)));
}

#[tokio::test]
async fn asks_for_at_most_80_images_and_80_files_of_styles() {
    let site = Site::of("p");
    let html = inline_files(&site, &page_of(&numbered(85))).await;
    assert_eq!(site.asked().len(), 80);
    assert_eq!(
        html.matches("<img src=\"data:image/png;base64,").count(),
        80
    );
    assert_eq!(html.matches("<img src=\"\">").count(), 5);

    let css: String = (0..85)
        .map(|index| format!(".n{index}{{background:url(f{index}.png)}}\n"))
        .collect();
    let sheet = json!([{ "css": css, "base": "https://example.com/site.css", "conditions": [], "root": 0 }]);
    let site = Site::of("p");
    inline_files(&site, &styled(sheet, None)).await;
    assert_eq!(site.asked().len(), 80);
}

/// A body of 1 MB parts that counts how many were read, and notes when it is dropped.
struct Endless {
    read: Arc<AtomicUsize>,
    dropped: Arc<AtomicBool>,
}

#[async_trait]
impl FileBody for Endless {
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let count = self.read.fetch_add(1, Ordering::SeqCst);
        Ok((count < 40).then(|| vec![0; MEGABYTE]))
    }
}

impl Drop for Endless {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn a_file_over_the_30_mb_is_cut_off() {
    let too_long = (31 * MEGABYTE).to_string();
    for (declared, parts_read) in [(Some(too_long.as_str()), 0), (None, 31), (Some("10"), 31)] {
        let read = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicBool::new(false));
        let (body_read, body_dropped) = (Arc::clone(&read), Arc::clone(&dropped));
        let declared = declared.map(str::to_owned);
        let site = Site::new(move |_| {
            Ok(FileAnswer {
                ok: true,
                content_length: declared.clone(),
                content_type: Some("image/png".to_owned()),
                body: Box::new(Endless {
                    read: Arc::clone(&body_read),
                    dropped: Arc::clone(&body_dropped),
                }),
            })
        });
        let html = inline_files(&site, &page_of(&numbered(1))).await;
        assert_eq!(html, "<html><img src=\"\"></html>");
        assert_eq!(read.load(Ordering::SeqCst), parts_read);
        assert!(dropped.load(Ordering::SeqCst));
    }
}

#[tokio::test]
async fn a_refused_file_costs_the_page_nothing_else() {
    let site = Site::new(|address| {
        let mut found = answer(b"small".to_vec(), Some("image/png"));
        if address.ends_with("/0.png") {
            found.content_length = Some((31 * MEGABYTE).to_string());
        }
        Ok(found)
    });
    let html = inline_files(&site, &page_of(&numbered(2))).await;
    assert_eq!(
        html,
        format!(
            "<html><img src=\"\"><img src=\"{}\"></html>",
            data_url("small")
        )
    );
}

#[tokio::test]
async fn a_stylesheet_counts_toward_the_same_30_mb() {
    for (sheet_bytes, is_kept) in [(20 * MEGABYTE, false), (1000, true)] {
        let site = Site::new(move |address| {
            let is_sheet = address.ends_with(".css");
            Ok(if is_sheet {
                let text = format!(".a{{background:url(a.png)}}/*{}*/", "x".repeat(sheet_bytes));
                answer(text.into_bytes(), Some("text/css"))
            } else {
                answer(vec![0; 11 * MEGABYTE], Some("image/png"))
            })
        });
        let sheet = json!([{ "css": null, "base": "https://fonts.test/v1/big.css", "conditions": [], "root": 0 }]);
        let html = inline_files(&site, &styled(sheet, None)).await;
        assert_eq!(site.asked().len(), 2);
        assert_eq!(html.contains("url(\"data:image/png;base64,"), is_kept);
        assert_eq!(html.contains("url(\"data:,\")"), !is_kept);
    }
}

/// Never answers.
struct Silent;

#[async_trait]
impl FileBody for Silent {
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn a_file_has_ten_seconds() {
    let site = Site::new(|address| {
        let mut found = answer(b"small".to_vec(), Some("image/png"));
        if address.ends_with("/0.png") {
            found.body = Box::new(Silent);
        }
        Ok(found)
    });
    let started = tokio::time::Instant::now();
    let html = inline_files(&site, &page_of(&numbered(2))).await;
    assert_eq!(
        html,
        format!(
            "<html><img src=\"\"><img src=\"{}\"></html>",
            data_url("small")
        )
    );
    assert_eq!(started.elapsed().as_secs(), 10);
}

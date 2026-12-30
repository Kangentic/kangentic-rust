//! Compares what is read from a vault with the original. The recorded vaults are in memory, and what
//! depends on the file system is from the original's own tests, on a real folder.

use std::collections::HashSet;
use std::io::Result as IoResult;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::file_url;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{FileAttachmentRef, ImportFetchInput, Number};
use serde_json::json;
use tokio::sync::oneshot;

use super::checklist::{task_priority_name, task_title};
use super::embeds::{VaultIndex, embed_targets, resolve_embed};
use super::frontmatter::{is_kanban_board, property_list, property_text, split_note};
use super::markdown_text::{
    body_tags, code_line_mask, inline_tags, lines_of, note_name, strip_inline_tags, unique_tags,
};
use super::reader::{VaultItemKind, read_vault_items};
use super::vault::MAX_NOTE_BYTES;
use super::*;
use crate::error::BoardError;
use crate::outside::HttpResponse;
use crate::shared::adapter::{BoardAdapter, FindImported};
use crate::shared::download_file::MAX_ATTACHMENT_SIZE;
use crate::testing::{FakeHttp, FixedClock, to_json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn adapter(kind: VaultItemKind, files: Arc<dyn VaultFiles>, http: FakeHttp) -> ObsidianAdapter {
    let make = match kind {
        VaultItemKind::Notes => ObsidianAdapter::notes,
        VaultItemKind::Checklist => ObsidianAdapter::checklist,
    };
    make(Arc::new(http), Arc::new(FixedClock(0)), files)
}

fn input(adapter: &ObsidianAdapter, repository: &str, page: f64) -> ImportFetchInput {
    let input =
        json!({ "source": adapter.id(), "repository": repository, "page": page, "perPage": 100 });
    serde_json::from_value(input).unwrap()
}

fn reference(url: &str) -> FileAttachmentRef {
    FileAttachmentRef {
        url: url.to_owned(),
        filename: url.rsplit('/').next().unwrap().to_owned(),
        size_bytes: Number::ZERO,
        external_ref: None,
    }
}

/// The recorded folders are on a Windows drive, because the original was recorded on Windows.
#[cfg(windows)]
mod recorded_vaults {
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::{Error, ErrorKind};

    use serde_json::Value;

    use super::super::adapter::{label_of, parse_folder};
    use super::*;
    use crate::testing::outcome;

    /// The files of a recording, which were all made at the start of 2026.
    struct RecordedFiles(BTreeMap<String, String>);

    fn key(path: &Path) -> String {
        path.to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned()
    }

    impl RecordedFiles {
        fn text(&self, path: &Path) -> IoResult<&String> {
            self.0
                .get(&key(path))
                .ok_or_else(|| Error::from(ErrorKind::NotFound))
        }

        fn under(&self, folder: &Path) -> impl Iterator<Item = &str> {
            let start = format!("{}/", key(folder));
            self.0
                .keys()
                .filter_map(move |file| file.strip_prefix(&start))
        }
    }

    impl VaultFiles for RecordedFiles {
        fn is_folder(&self, path: &Path) -> bool {
            self.under(path).next().is_some()
        }

        fn is_file(&self, path: &Path) -> bool {
            self.text(path).is_ok()
        }

        fn entries(&self, folder: &Path) -> IoResult<Vec<VaultEntry>> {
            let names: BTreeSet<&str> = self
                .under(folder)
                .filter_map(|file| file.split('/').next())
                .collect();
            let entry = |name: &str| VaultEntry {
                name: name.to_owned(),
                kind: if self.is_file(&folder.join(name)) {
                    VaultEntryKind::File
                } else {
                    VaultEntryKind::Folder
                },
            };
            Ok(names.into_iter().map(entry).collect())
        }

        fn stats(&self, file: &Path) -> IoResult<VaultFileStats> {
            Ok(VaultFileStats {
                size: self.text(file)?.len() as u64,
                created: Some(1_767_225_600_000),
                modified: 1_767_225_600_000,
            })
        }

        fn read(&self, file: &Path) -> IoResult<Vec<u8>> {
            Ok(self.text(file)?.clone().into_bytes())
        }

        fn real_path(&self, path: &Path) -> IoResult<PathBuf> {
            if self.is_file(path) || self.is_folder(path) {
                Ok(path.to_path_buf())
            } else {
                Err(ErrorKind::NotFound.into())
            }
        }
    }

    fn kind_of(name: &str) -> VaultItemKind {
        match name {
            "notes" => VaultItemKind::Notes,
            "checklist" => VaultItemKind::Checklist,
            kind => panic!("{kind}"),
        }
    }

    async fn step(adapter: &ObsidianAdapter, step: &Value) -> Result<Value, BoardError> {
        let folder = step[1].as_str();
        Ok(match step[0].as_str().unwrap() {
            "fetch" => {
                let count = step[3].as_u64().unwrap() as usize;
                let find: FindImported = Arc::new(move |_, ids: &[String]| {
                    Ok(ids.iter().take(count).cloned().collect())
                });
                let input = input(adapter, folder.unwrap(), step[2].as_f64().unwrap());
                to_json(adapter.fetch(&input, find, None).await?)
            }
            "check" => to_json(adapter.check_cli(folder, None).await?),
            "ids" => to_json(
                adapter
                    .list_external_ids(adapter.id(), folder.unwrap(), None)
                    .unwrap()
                    .await?,
            ),
            "files" => {
                let urls = step[1].as_array().unwrap();
                let references: Vec<_> = urls
                    .iter()
                    .map(|url| reference(url.as_str().unwrap()))
                    .collect();
                to_json(
                    adapter
                        .download_file_attachments(&references)
                        .unwrap()
                        .await?,
                )
            }
            method => panic!("{method}"),
        })
    }

    #[tokio::test]
    async fn reads_a_vault_as_the_original_does() {
        let files = |case: &Case| Arc::new(RecordedFiles(case.files().clone()));
        let items = cases("obsidian-items");
        for case in items.into_iter().chain(cases("obsidian-broken-note")) {
            let kind = kind_of(&case.argument::<String>(1));
            let read = read_vault_items(&*files(&case), &case.argument::<String>(0), kind);
            case.assert_returns(&outcome(read.map(to_json)));
        }
        for case in cases("obsidian-adapter") {
            let kind = kind_of(&case.argument::<String>(0));
            let adapter = adapter(kind, files(&case), FakeHttp::default());
            let mut outcomes = Vec::new();
            for given in case.raw_argument(1).unwrap().as_array().unwrap() {
                outcomes.push(outcome(step(&adapter, given).await));
            }
            case.assert_returns(&outcomes);
        }
        let folders = cases("obsidian-folder")
            .into_iter()
            .chain(cases("obsidian-shared-folder"));
        for case in folders {
            let (files, folder) = (files(&case), case.argument::<String>(0));
            let parsed = parse_folder(&*files, &folder)
                .map(|parsed| json!([parsed, label_of(&*files, &folder)]));
            case.assert_returns(&outcome(parsed));
        }
        for case in cases("obsidian-label") {
            case.assert_returns(&label_of(&*files(&case), &case.argument::<String>(0)));
        }
    }
}

#[test]
fn reads_a_note_as_the_original_does() {
    for case in cases("obsidian-properties") {
        let note: String = case.argument(0);
        let (properties, body) = split_note(&note);
        case.assert_returns(&json!({
            "properties": properties,
            "body": body,
            "isBoard": is_kanban_board(&properties),
            "title": property_text(&properties, "title"),
            "tags": property_list(&properties, "tags"),
        }));
    }
    for case in cases("obsidian-task") {
        let task: String = case.argument(0);
        case.assert_returns(&(task_title(&task), task_priority_name(&task)));
    }
    for case in cases("obsidian-tags") {
        let note: String = case.argument(0);
        case.assert_returns(&json!({
            "body": body_tags(&note),
            "line": inline_tags(&note),
            "stripped": strip_inline_tags(&note),
            "mask": code_line_mask(&lines_of(&note).collect::<Vec<_>>()),
            "unique": unique_tags(note.split(' ').map(str::to_owned)),
            "name": note_name(&note),
        }));
    }
}

/// The files the recorder has, which it does not write into the recording.
const INDEX: [&str; 18] = [
    "Assets/deep/logo.png",
    "logo.png",
    "Projects/logo.png",
    "Projects/Plan.md",
    "Assets/old.jpg",
    "Projects/img/a.png",
    "shared.png",
    "Plan v1.2.md",
    "Assets/photo.2024.png",
    "Assets/Hero.png",
    "caf\u{e9}.png",
    "x/b.png",
    "y/b.png",
    "longer/c.png",
    "z/c.png",
    "Case.png",
    "case.png",
    "Other/.hidden.png",
];

#[test]
fn finds_what_a_note_shows_as_the_original_does() {
    let index = VaultIndex::new(INDEX.map(str::to_owned).to_vec());
    for case in cases("obsidian-embeds") {
        let [target, note]: [String; 2] = [0, 1].map(|index| case.argument(index));
        case.assert_returns(&json!({
            "targets": embed_targets(&target),
            "resolved": resolve_embed(&target, &note, &index),
        }));
    }
}

/// A vault in a real folder that is deleted after the test.
struct Sandbox {
    folder: tempfile::TempDir,
    vault: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let vault = folder.path().join("Work");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        Self { folder, vault }
    }

    fn write(&self, vault_path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.vault.join(vault_path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn address(&self) -> &str {
        self.vault.to_str().unwrap()
    }

    fn notes(&self) -> ObsidianAdapter {
        adapter(
            VaultItemKind::Notes,
            Arc::new(SystemVaultFiles),
            FakeHttp::default(),
        )
    }

    async fn ids(&self, adapter: &ObsidianAdapter) -> Vec<String> {
        let ids = adapter.list_external_ids(adapter.id(), self.address(), None);
        ids.unwrap().await.unwrap()
    }
}

fn url_of(path: &Path) -> String {
    file_url(path.to_str().unwrap())
}

/// From `obsidian-vault.test.ts`.
#[test]
fn leaves_out_a_note_over_the_size_limit() {
    let sandbox = Sandbox::new();
    sandbox.write("Notes/small.md", "small");
    sandbox.write("Notes/big.md", vec![b'a'; MAX_NOTE_BYTES as usize + 1]);
    let read =
        read_vault_items(&SystemVaultFiles, sandbox.address(), VaultItemKind::Notes).unwrap();
    let ids: Vec<&str> = read
        .items
        .iter()
        .map(|item| item.external_id.as_str())
        .collect();
    assert_eq!(ids, ["Notes/small.md"]);
    let made = &read.items[0].created_at;
    assert!(made.starts_with("20") && made.ends_with('Z'), "{made}");
}

#[test]
fn attaches_what_a_note_shows_and_counts_what_it_cannot() {
    let sandbox = Sandbox::new();
    sandbox.write("Assets/hero-mockup.png", "png");
    sandbox.write("Projects/Launch brief.pdf", "pdf");
    sandbox.write("Assets/huge.mov", vec![0; MAX_ATTACHMENT_SIZE + 1]);
    sandbox.write("Assets/largest.mov", vec![0; MAX_ATTACHMENT_SIZE]);
    sandbox.write("Brand guide.md", "guide");
    let lines = [
        "![[hero-mockup.png|300]]",
        "![[Launch brief.pdf]]",
        "![](Assets/hero-mockup.png)",
        "![[Brand guide]]",
        "![[logo-dark.svg]]",
        "![[huge.mov]] ![[largest.mov]]",
        "![remote](https://example.com/a.png)",
        "See [[Brand guide]].",
    ];
    sandbox.write("Projects/Plan.md", lines.join("\n"));
    let folder = sandbox.vault.join("Projects");
    let read = read_vault_items(
        &SystemVaultFiles,
        folder.to_str().unwrap(),
        VaultItemKind::Notes,
    )
    .unwrap();
    let [plan] = read.items.as_slice() else {
        panic!("{read:?}");
    };
    let files: Vec<&str> = plan
        .embedded_files
        .iter()
        .map(|file| file.vault_path.as_str())
        .collect();
    let expected = [
        "Assets/hero-mockup.png",
        "Projects/Launch brief.pdf",
        "Assets/largest.mov",
    ];
    assert_eq!(
        (files.as_slice(), plan.skipped_embed_count),
        (expected.as_slice(), 2)
    );
}

/// The rest is from `obsidian-adapter.test.ts`.
#[tokio::test(start_paused = true)]
async fn one_read_answers_for_five_seconds() {
    let sandbox = Sandbox::new();
    sandbox.write("Notes/a.md", "a");
    let adapter = sandbox.notes();
    let find: FindImported = Arc::new(|_, _| Ok(HashSet::new()));
    let input = input(&adapter, sandbox.address(), 1.0);
    adapter.fetch(&input, find, None).await.unwrap();
    sandbox.write("Notes/b.md", "b");
    assert_eq!(sandbox.ids(&adapter).await, ["Notes/a.md"]);
    assert_eq!(
        sandbox.ids(&sandbox.notes()).await,
        ["Notes/a.md", "Notes/b.md"]
    );
    tokio::time::sleep(Duration::from_millis(5_001)).await;
    assert_eq!(sandbox.ids(&adapter).await, ["Notes/a.md", "Notes/b.md"]);
}

/// Tells when its note is read, and reads it only once the test has said so.
struct SlowNote {
    files: SystemVaultFiles,
    begins: Mutex<Option<oneshot::Sender<()>>>,
    goes_on: Mutex<Receiver<()>>,
}

impl VaultFiles for SlowNote {
    fn is_folder(&self, path: &Path) -> bool {
        self.files.is_folder(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.is_file(path)
    }

    fn entries(&self, folder: &Path) -> IoResult<Vec<VaultEntry>> {
        self.files.entries(folder)
    }

    fn stats(&self, file: &Path) -> IoResult<VaultFileStats> {
        self.files.stats(file)
    }

    fn read(&self, file: &Path) -> IoResult<Vec<u8>> {
        if file.ends_with("slow.md") {
            let begins = self.begins.lock().unwrap().take();
            begins.unwrap().send(()).unwrap();
            let goes_on = self.goes_on.lock().unwrap();
            let is_let_go = goes_on.recv_timeout(Duration::from_secs(20));
            is_let_go.map_err(std::io::Error::other)?;
        }
        self.files.read(file)
    }

    fn real_path(&self, path: &Path) -> IoResult<PathBuf> {
        self.files.real_path(path)
    }
}

/// The runtime has one thread, so the note is let go only if the vault is read on another.
#[tokio::test]
async fn a_vault_is_read_beside_everything_else() {
    let sandbox = Sandbox::new();
    sandbox.write("slow.md", "a");
    let ((begins, has_begun), (go_on, goes_on)) = (oneshot::channel(), channel());
    let files = Arc::new(SlowNote {
        files: SystemVaultFiles,
        begins: Mutex::new(Some(begins)),
        goes_on: Mutex::new(goes_on),
    });
    let adapter = adapter(VaultItemKind::Notes, files, FakeHttp::default());
    let other = async {
        has_begun.await.unwrap();
        // Nobody listens any more when the read waited in vain.
        let _ = go_on.send(());
    };
    let (ids, ()) = tokio::join!(sandbox.ids(&adapter), other);
    assert_eq!(ids, ["slow.md"]);
}

#[tokio::test]
async fn a_read_that_failed_is_not_kept() {
    let sandbox = Sandbox::new();
    let adapter = sandbox.notes();
    let later = sandbox.vault.join("Later");
    let ids = || {
        adapter
            .list_external_ids(adapter.id(), later.to_str().unwrap(), None)
            .unwrap()
    };
    let error = ids().await.unwrap_err();
    assert_eq!(
        error,
        BoardError::Refusal(format!("Folder not found: {}", later.display()))
    );
    sandbox.write("Later/a.md", "a");
    assert_eq!(ids().await.unwrap(), ["Later/a.md"]);
}

#[tokio::test]
async fn copies_only_files_of_a_vault() {
    let sandbox = Sandbox::new();
    let inside = sandbox.write("Assets/brief.pdf", "pdf-bytes");
    let hidden = sandbox.write(".obsidian/plugins/x/data.json", "{}");
    let too_big = sandbox.write("Assets/huge.mov", "");
    let file = std::fs::File::options().write(true).open(&too_big).unwrap();
    file.set_len(MAX_ATTACHMENT_SIZE as u64 + 1).unwrap();
    let outside = sandbox.folder.path().join("secret.png");
    std::fs::write(&outside, "secret").unwrap();
    let references = [
        url_of(&inside),
        url_of(&hidden),
        url_of(&too_big),
        url_of(&outside),
        url_of(&sandbox.vault.join("Assets")),
        url_of(&sandbox.vault.join("Assets/gone.png")),
    ]
    .map(|url| reference(&url));
    let adapter = sandbox.notes();
    let downloads = adapter.download_file_attachments(&references).unwrap();
    let downloads = to_json(downloads.await.unwrap());
    let expected = json!({
        "attachments": [{
            "filename": "brief.pdf",
            "data": "cGRmLWJ5dGVz",
            "mediaType": "application/pdf",
            "sizeBytes": 9,
            "sourceUrl": references[0].url,
        }],
        "skippedCount": 5,
    });
    assert_eq!(downloads, expected);
}

#[cfg(unix)]
#[tokio::test]
async fn follows_no_link_out_of_the_vault() {
    let sandbox = Sandbox::new();
    let outside = sandbox.folder.path().join("secret.png");
    std::fs::write(&outside, "secret").unwrap();
    let link = sandbox.vault.join("linked.png");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let references = [reference(&url_of(&link))];
    let downloads = sandbox
        .notes()
        .download_file_attachments(&references)
        .unwrap()
        .await;
    assert_eq!(downloads.unwrap().skipped_count, 1);
}

/// The file system says that a file of the vault is really somewhere else, as it does for a link. Making a
/// link on Windows needs a right the test does not have.
struct LinkedOut(SystemVaultFiles, PathBuf);

impl VaultFiles for LinkedOut {
    fn is_folder(&self, path: &Path) -> bool {
        self.0.is_folder(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.0.is_file(path)
    }

    fn entries(&self, folder: &Path) -> IoResult<Vec<VaultEntry>> {
        self.0.entries(folder)
    }

    fn stats(&self, file: &Path) -> IoResult<VaultFileStats> {
        self.0.stats(file)
    }

    fn read(&self, file: &Path) -> IoResult<Vec<u8>> {
        self.0.read(file)
    }

    fn real_path(&self, path: &Path) -> IoResult<PathBuf> {
        let is_link = path.ends_with("linked.png");
        self.0.real_path(if is_link { &self.1 } else { path })
    }
}

#[tokio::test]
async fn takes_no_file_that_is_really_outside() {
    let sandbox = Sandbox::new();
    let outside = sandbox.folder.path().join("secret.png");
    std::fs::write(&outside, "secret").unwrap();
    let link = sandbox.write("linked.png", "");
    let files = Arc::new(LinkedOut(SystemVaultFiles, outside));
    let adapter = adapter(VaultItemKind::Notes, files, FakeHttp::default());
    let references = [reference(&url_of(&link))];
    let downloads = adapter
        .download_file_attachments(&references)
        .unwrap()
        .await;
    assert_eq!(downloads.unwrap().skipped_count, 1);
}

#[tokio::test]
async fn downloads_the_images_of_a_note() {
    let http = FakeHttp::answering([
        HttpResponse::whole(200, Vec::new(), "png"),
        HttpResponse::whole(404, Vec::new(), ""),
    ]);
    let adapter = adapter(VaultItemKind::Notes, Arc::new(SystemVaultFiles), http);
    let text = "![a](https://example.com/a.png) ![b](https://example.com/b.png)";
    let downloads = adapter.download_images(text).await.unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (1, 1)
    );
}

/// The original waits for its downloads with `Promise.all`, so one address nobody can ask fails them all. The
/// other boards count such an image as skipped.
#[tokio::test]
async fn fails_on_an_image_with_no_real_address() {
    let http = FakeHttp::answering([HttpResponse::whole(200, Vec::new(), "png")]);
    let adapter = adapter(VaultItemKind::Notes, Arc::new(SystemVaultFiles), http);
    let text = "![a](https://example.com/a.png) ![b](https://[bad/b.png)";
    let error = adapter.download_images(text).await.unwrap_err();
    assert_eq!(
        (error.name(), error.to_string().as_str()),
        ("TypeError", "Invalid URL")
    );
}

/// The name a saved source gets when the user gives it none.
#[test]
fn names_a_source_by_its_vault() {
    let sandbox = Sandbox::new();
    assert_eq!((URL_PARSER.build_label)(sandbox.address()), "Work");
}

/// There is nothing to install or to sign in to for a folder of this computer.
#[tokio::test]
async fn is_ready_without_any_set_up() {
    let adapter = Sandbox::new().notes();
    let ready = adapter.check_prerequisites(None).await.unwrap();
    assert!(ready.cli_ok && ready.auth_ok && ready.message.is_none());
}

#[test]
fn reads_the_time_of_a_note_from_before_1970() {
    let sandbox = Sandbox::new();
    let note = sandbox.write("old.md", "text");
    let file = std::fs::File::options().write(true).open(&note).unwrap();
    let before = std::time::UNIX_EPOCH - Duration::from_millis(1500);
    file.set_modified(before).unwrap();
    assert_eq!(SystemVaultFiles.stats(&note).unwrap().modified, -1500);
}

/// A link in a vault can lead anywhere on the computer, so nothing behind one is imported.
#[cfg(unix)]
#[test]
fn passes_over_a_link_in_a_vault() {
    let sandbox = Sandbox::new();
    let elsewhere = sandbox.folder.path().join("elsewhere.md");
    std::fs::write(&elsewhere, "private").unwrap();
    std::os::unix::fs::symlink(&elsewhere, sandbox.vault.join("linked.md")).unwrap();
    sandbox.write("own.md", "own");
    let read =
        read_vault_items(&SystemVaultFiles, sandbox.address(), VaultItemKind::Notes).unwrap();
    let ids: Vec<&str> = read
        .items
        .iter()
        .map(|item| item.external_id.as_str())
        .collect();
    assert_eq!(ids, ["own.md"]);
}

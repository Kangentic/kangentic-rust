//! The design kit: an app's stylesheet and markup, kept as files a design agent can search.
//!
//! A project has one kit per build it captured. A capture only adds to its build's kit, and a kit is copied into
//! a task's drawing folder in two parts: `kit/`, which boards link, and `kit-markup/`, which a save leaves out.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use futures_util::future::{OptionFuture, join_all};
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_agent_common::js_regex::{JsRegex, escape};
use kangentic_git_core::git::Git;
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use kangentic_shared_content::artifacts::local_artifacts::MAX_ARTIFACT_FILE_BYTES;
use kangentic_shared_domain::js::{length, to_iso_string};
use sha2::{Digest, Sha256};

use crate::design_kit::kit_folders::{
    KIT_ASSETS_FOLDER, KIT_BUILDS_FOLDER, KIT_FOLDER_FROM_BOARD, KIT_FRAGMENTS_FOLDER,
    KIT_MARKUP_FOLDER, KIT_PAGES_FOLDER, KIT_RECORD_FILE, KIT_STYLES_FILE,
};
use crate::error::{Result, failed, refused};
use crate::files::{ArtifactDirEntry, ArtifactFs, map_in_batches};
use crate::js::in_object_order;
use crate::service::LocalArtifacts;
use crate::store::{ArtifactFileInput, by_locale};
use kangentic_app_access::PartError;

mod answers;
pub mod kit_folders;
mod record;

pub use answers::{KitSource, age_text, copied_kit_answer, kit_answer, kit_line};
pub use record::{
    FRAGMENT_NAME, KitBuild, KitFragmentRecord, KitKey, KitRecord, KitSheetRecord, origin_kit_key,
    page_slug, parse_kit_record,
};
use record::{is_kit_key, written};

const MAX_RECORD_BYTES: u64 = 1024 * 1024;
const COPY_CONCURRENCY: usize = 6;
/// A project keeps the kits of this many builds.
pub const MAX_BUILD_KITS: usize = 6;

/// What a page gave: its stylesheets, its markup, the parts asked for and the files its styles load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageKit {
    pub sheets: Vec<String>,
    pub page: String,
    /// In the order they were asked for. `None` for one that matched nothing.
    pub fragments: Vec<Option<String>>,
    pub assets: IndexMap<String, Vec<u8>>,
}

/// A part of the page an agent asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitPick {
    pub name: String,
    pub selector: String,
}

pub struct KitCapture {
    pub url: String,
    pub kit: PageKit,
    pub picks: Vec<KitPick>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitFileLine {
    /// As the drawing folder has it.
    pub path: String,
    pub bytes: usize,
}

#[derive(Debug, Clone)]
pub struct KitWriteResult {
    pub record: KitRecord,
    pub previous: Option<KitRecord>,
    pub added_sheets: usize,
    pub missed: Vec<KitPick>,
    pub written: Vec<KitFileLine>,
    pub kept_pages: Vec<String>,
    pub kept_fragments: Vec<String>,
    pub asset_count: usize,
    pub legacy_cleared: bool,
    pub pruned: Vec<String>,
}

fn kit_file(kit: &dyn ArtifactFs, key: &str, parts: &[&str]) -> String {
    let mut path = vec![kit.root(), KIT_BUILDS_FOLDER, key];
    path.extend(parts);
    kit.join(&path)
}

/// `None` for a kit that is not there, or whose record cannot be read.
pub async fn read_kit_record(kit: &dyn ArtifactFs, key: &str) -> Option<KitRecord> {
    let file = kit_file(kit, key, &[KIT_RECORD_FILE]);
    let bytes = kit.read_file(&file, MAX_RECORD_BYTES).await.ok()?;
    parse_kit_record(bytes.as_deref()).filter(|record| record.key == key)
}

/// The folder of each build, with its record.
async fn build_folders(kit: &dyn ArtifactFs) -> Result<Vec<(String, Option<KitRecord>)>> {
    let listed = kit
        .list_dir(&kit.join(&[kit.root(), KIT_BUILDS_FOLDER]))
        .await?;
    let folders = listed
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry.is_directory && is_kit_key(&entry.name));
    map_in_batches(folders, COPY_CONCURRENCY, async |entry| {
        let record = read_kit_record(kit, &entry.name).await;
        Ok((entry.name, record))
    })
    .await
}

fn newest_first(records: &mut [KitRecord]) {
    records.sort_by(|first, second| by_locale(&second.captured_at, &first.captured_at));
}

/// The project's kits, the newest capture first.
///
/// # Errors
/// When the folder cannot be listed.
pub async fn list_kit_records(kit: &dyn ArtifactFs) -> Result<Vec<KitRecord>> {
    let folders = build_folders(kit).await?;
    let mut records: Vec<KitRecord> = folders
        .into_iter()
        .filter_map(|(_, record)| record)
        .collect();
    newest_first(&mut records);
    Ok(records)
}

type KitLock = Arc<tokio::sync::Mutex<()>>;

/// Runs the work on one kit in the order it was asked for. The app has one.
#[derive(Default)]
pub struct KitLocks(Mutex<HashMap<String, KitLock>>);

impl KitLocks {
    /// `withKitLock(kitFs, work)`
    pub async fn with<T>(&self, kit: &dyn ArtifactFs, work: impl Future<Output = T>) -> T {
        let lock = crate::lock(&self.0)
            .entry(kit.root().to_owned())
            .or_default()
            .clone();
        let turn = lock.lock().await;
        let answer = work.await;
        drop(turn);
        let mut locks = crate::lock(&self.0);
        // This one and the map's are all there are, so nobody waits.
        if Arc::strong_count(&lock) == 2 {
            locks.remove(kit.root());
        }
        answer
    }
}

/// Removes the one kit a project had before kits were kept per build.
async fn clear_legacy_kit(kit: &dyn ArtifactFs) -> Result<bool> {
    let at = |name: &str| kit.join(&[kit.root(), name]);
    let is_legacy = kit.open_read(&at(KIT_RECORD_FILE)).await?.is_some()
        || kit.open_read(&at(KIT_STYLES_FILE)).await?.is_some()
        || kit.list_dir(&at(KIT_PAGES_FOLDER)).await?.is_some();
    if !is_legacy {
        return Ok(false);
    }
    kit.remove_tree(&at(KIT_RECORD_FILE)).await?;
    let rest = [
        KIT_STYLES_FILE,
        KIT_PAGES_FOLDER,
        KIT_FRAGMENTS_FOLDER,
        KIT_ASSETS_FOLDER,
    ];
    remove_all(kit, rest.map(at)).await?;
    Ok(true)
}

/// Removes every folder, also when one of them fails.
async fn remove_all(kit: &dyn ArtifactFs, folders: impl IntoIterator<Item = String>) -> Result<()> {
    let removed = folders
        .into_iter()
        .map(|folder| async move { kit.remove_tree(&folder).await });
    join_all(removed).await.into_iter().collect()
}

/// Removes the oldest kits above [`MAX_BUILD_KITS`], and every build folder without a record.
async fn prune_build_kits(kit: &dyn ArtifactFs, keep: &str) -> Result<Vec<String>> {
    let mut records = Vec::new();
    let mut unrecorded = Vec::new();
    for (name, record) in build_folders(kit).await? {
        if name == keep {
            continue;
        }
        match record {
            Some(record) => records.push(record),
            None => unrecorded.push(name),
        }
    }
    newest_first(&mut records);
    let old = records.into_iter().skip(MAX_BUILD_KITS - 1);
    let stale: Vec<String> = old.map(|record| record.key).chain(unrecorded).collect();
    remove_all(kit, stale.iter().map(|key| kit_file(kit, key, &[]))).await?;
    Ok(stale)
}

/// Whether the text holds the sheet as whole lines, and not inside another sheet's.
fn holds_whole_sheet(text: &str, sheet: &str) -> bool {
    let mut from = 0;
    while let Some(found) = text.get(from..).and_then(|rest| rest.find(sheet)) {
        let start = from + found;
        let (before, after) = (&text[..start], &text[start + sheet.len()..]);
        if (before.is_empty() || before.ends_with('\n'))
            && (after.is_empty() || after.starts_with('\n'))
        {
            return true;
        }
        let Some(character) = text[start..].chars().next() else {
            return false;
        };
        from = start + character.len_utf8();
    }
    false
}

struct SheetMerge {
    sheets: Vec<KitSheetRecord>,
    appended: usize,
    styles: Vec<u8>,
    is_changed: bool,
}

/// Adds the sheets the kit does not hold after the ones it does.
fn merge_sheets(
    previous: Option<&KitRecord>,
    existing: Option<Vec<u8>>,
    captured: &[String],
    source: &str,
) -> SheetMerge {
    let mut sheets = match (&existing, previous) {
        (Some(_), Some(previous)) => previous.sheets.clone(),
        _ => Vec::new(),
    };
    let mut known: HashSet<String> = sheets.iter().map(|sheet| sheet.hash().to_owned()).collect();
    let existing_text = existing.as_deref().map(String::from_utf8_lossy);
    let mut texts = Vec::new();
    let mut added = Vec::new();
    for sheet in captured {
        let hash = bytes_to_hex(&Sha256::digest(sheet));
        let record = KitSheetRecord::new(&hash, source);
        if !known.insert(hash) {
            continue;
        }
        if existing_text
            .as_ref()
            .is_some_and(|text| holds_whole_sheet(text, sheet))
        {
            sheets.push(record);
        } else {
            texts.push(sheet.as_str());
            added.push(record);
        }
    }
    drop(existing_text);
    let addition = texts.join("\n");
    let (mut styles, is_changed) = match existing {
        Some(styles) => (styles, !addition.is_empty()),
        None => (Vec::new(), true),
    };
    if !styles.is_empty() && !addition.is_empty() {
        styles.push(b'\n');
    }
    styles.extend_from_slice(addition.as_bytes());
    let appended = added.len();
    sheets.extend(added);
    SheetMerge {
        sheets,
        appended,
        styles,
        is_changed,
    }
}

/// Adds a capture to its build's kit. Run it inside [`KitLocks::with`].
///
/// # Errors
/// When a part is larger than a file may be, which changes nothing, or when the folder cannot be written.
pub async fn write_design_kit(
    kit: &dyn ArtifactFs,
    capture: &KitCapture,
    target: &KitKey,
    now_ms: i64,
) -> Result<KitWriteResult> {
    let key = target.key.as_str();
    if !is_kit_key(key) {
        return Err(failed("A design kit key must be a plain folder name"));
    }
    let at = |parts: &[&str]| kit_file(kit, key, parts);
    let previous = read_kit_record(kit, key).await;
    let slug = page_slug(&capture.url);
    let page = capture.kit.page.as_bytes();
    let existing = match previous {
        Some(_) => {
            kit.read_file(&at(&[KIT_STYLES_FILE]), MAX_ARTIFACT_FILE_BYTES)
                .await?
        }
        None => None,
    };
    let merged = merge_sheets(
        previous.as_ref(),
        existing,
        &capture.kit.sheets,
        &capture.url,
    );
    let mut missed = Vec::new();
    let mut taken: Vec<(&KitPick, Vec<u8>)> = Vec::new();
    for (index, pick) in capture.picks.iter().enumerate() {
        let Some(Some(markup)) = capture.kit.fragments.get(index) else {
            missed.push(pick.clone());
            continue;
        };
        // Two dashes would end the comment early.
        let fragment = format!(
            "<!-- {}: {} on {} -->\n{markup}\n",
            pick.name,
            pick.selector.replace("--", "- -"),
            capture.url.replace("--", "- -")
        );
        taken.push((pick, fragment.into_bytes()));
    }
    refuse_oversized(&merged.styles, page, &taken)?;

    let legacy_cleared = previous.is_none() && clear_legacy_kit(kit).await?;
    let (mut pages, mut fragments) = match &previous {
        Some(previous) => (previous.pages.clone(), previous.fragments.clone()),
        None => (IndexMap::new(), IndexMap::new()),
    };
    if merged.is_changed {
        kit.write_file(&at(&[KIT_STYLES_FILE]), &merged.styles)
            .await?;
    }
    let mut lines = vec![KitFileLine {
        path: format!("{KIT_FOLDER_FROM_BOARD}/{KIT_STYLES_FILE}"),
        bytes: merged.styles.len(),
    }];
    let listed = kit.list_dir(&at(&[KIT_ASSETS_FOLDER])).await?;
    let present: HashSet<String> = listed
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    let mut assets = Vec::new();
    for (name, bytes) in &capture.kit.assets {
        if !present.contains(name) {
            assets.push((name, bytes));
        }
    }
    let written_assets = map_in_batches(assets, COPY_CONCURRENCY, async |(name, bytes)| {
        kit.write_file(&at(&[KIT_ASSETS_FOLDER, name]), bytes).await
    })
    .await?;
    kit.write_file(&at(&[KIT_PAGES_FOLDER, &format!("{slug}.html")]), page)
        .await?;
    lines.push(KitFileLine {
        path: format!("{KIT_MARKUP_FOLDER}/{KIT_PAGES_FOLDER}/{slug}.html"),
        bytes: page.len(),
    });
    map_in_batches(&taken, COPY_CONCURRENCY, async |(pick, bytes)| {
        let file = format!("{}.html", pick.name);
        kit.write_file(&at(&[KIT_FRAGMENTS_FOLDER, &file]), bytes)
            .await
    })
    .await?;

    let kept_pages: Vec<String> = pages
        .keys()
        .filter(|kept| **kept != slug)
        .cloned()
        .collect();
    let kept_fragments: Vec<String> = fragments
        .keys()
        .filter(|kept| !taken.iter().any(|(pick, _)| pick.name == **kept))
        .cloned()
        .collect();
    for (pick, bytes) in &taken {
        lines.push(KitFileLine {
            path: format!(
                "{KIT_MARKUP_FOLDER}/{KIT_FRAGMENTS_FOLDER}/{}.html",
                pick.name
            ),
            bytes: bytes.len(),
        });
        let fragment = KitFragmentRecord::new(&pick.selector, &slug);
        fragments.insert(pick.name.clone(), fragment);
    }
    pages.insert(slug, capture.url.clone());
    in_object_order(&mut pages);
    in_object_order(&mut fragments);
    let record = KitRecord {
        key: key.to_owned(),
        url: capture.url.clone(),
        captured_at: to_iso_string(Timestamp::from_millisecond(now_ms).unwrap_or_default()),
        build: target.build.clone(),
        sheets: merged.sheets,
        pages,
        fragments,
    };
    kit.write_file(&at(&[KIT_RECORD_FILE]), &written(&record)?)
        .await?;
    let pruned = prune_build_kits(kit, key).await?;
    Ok(KitWriteResult {
        record,
        previous,
        added_sheets: merged.appended,
        missed,
        written: lines,
        kept_pages,
        kept_fragments,
        asset_count: present.len() + written_assets.len(),
        legacy_cleared,
        pruned,
    })
}

fn refuse_oversized(styles: &[u8], page: &[u8], fragments: &[(&KitPick, Vec<u8>)]) -> Result<()> {
    let is_oversized = |bytes: &[u8]| bytes.len() as u64 > MAX_ARTIFACT_FILE_BYTES;
    let what = if is_oversized(styles) {
        "stylesheet".to_owned()
    } else if is_oversized(page) {
        "page".to_owned()
    } else if let Some((pick, _)) = fragments.iter().find(|(_, bytes)| is_oversized(bytes)) {
        format!("fragment \"{}\"", pick.name)
    } else {
        return Ok(());
    };
    refused(format!(
        "The captured {what} is larger than {} MB, so the design kit was not changed. Name a smaller part of the page.",
        MAX_ARTIFACT_FILE_BYTES / (1024 * 1024)
    ))
}

fn file_names(entries: Option<Vec<ArtifactDirEntry>>) -> Vec<String> {
    let files = entries
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| !entry.is_directory);
    files.map(|entry| entry.name).collect()
}

/// Copies a kit into a task's drawing folder. Files the agent put in `kit/` stay, and `kit-markup/` is replaced.
///
/// # Errors
/// When a file cannot be read or written.
pub async fn copy_kit_into(
    kit: &dyn ArtifactFs,
    key: &str,
    drawings: &dyn ArtifactFs,
    task_folder: &str,
) -> Result<()> {
    let record = read_kit_record(kit, key).await;
    let from_board = |folder: &str, name: &str| {
        let parts = [folder, name].map(str::to_owned);
        (parts.to_vec(), KIT_FOLDER_FROM_BOARD)
    };
    // Where each file is in the kit, and the folder it goes to under the same name.
    let mut files: Vec<(Vec<String>, &str)> =
        vec![(vec![KIT_STYLES_FILE.to_owned()], KIT_FOLDER_FROM_BOARD)];
    if let Some(record) = &record {
        let pages = record.pages.keys().map(|slug| (KIT_PAGES_FOLDER, slug));
        let fragments = record
            .fragments
            .keys()
            .map(|name| (KIT_FRAGMENTS_FOLDER, name));
        files.extend(pages.chain(fragments).map(|(folder, name)| {
            (
                vec![folder.to_owned(), format!("{name}.html")],
                KIT_MARKUP_FOLDER,
            )
        }));
    }
    let assets = file_names(
        kit.list_dir(&kit_file(kit, key, &[KIT_ASSETS_FOLDER]))
            .await?,
    );
    let assets_copy = drawings.join(&[task_folder, KIT_FOLDER_FROM_BOARD, KIT_ASSETS_FOLDER]);
    let mut copied = file_names(drawings.list_dir(&assets_copy).await?);
    if copied.iter().any(|name| !assets.contains(name)) {
        // They are from another build.
        drawings.remove_tree(&assets_copy).await?;
        copied.clear();
    }
    let missing = assets.iter().filter(|name| !copied.contains(name));
    files.extend(missing.map(|name| from_board(KIT_ASSETS_FOLDER, name)));
    drawings
        .remove_tree(&drawings.join(&[task_folder, KIT_MARKUP_FOLDER]))
        .await?;
    map_in_batches(files, COPY_CONCURRENCY, async |(parts, folder)| {
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let source = kit_file(kit, key, &parts);
        if let Some(bytes) = kit.read_file(&source, MAX_ARTIFACT_FILE_BYTES).await? {
            let target = [&[task_folder, folder], parts.as_slice()].concat();
            drawings.write_file(&drawings.join(&target), &bytes).await?;
        }
        Ok::<_, PartError>(())
    })
    .await?;
    Ok(())
}

/// Whether a commit is in the history of what a checkout has out. No when git cannot tell.
pub async fn is_ancestor_of_head(git: &Git, checkout: &str, commit: &str) -> bool {
    let Ok(client) = git.git_at(checkout).await else {
        return false;
    };
    match client.raw(&["merge-base", commit, "HEAD"]).await {
        // A recorded commit may be short.
        Ok(base) => !base.trim().is_empty() && base.trim().starts_with(commit),
        Err(_) => false,
    }
}

/// The kit to copy, and whether it is from the task's branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitChoice {
    pub record: KitRecord,
    pub on_branch: bool,
}

/// Picks a kit from the project's, the newest first: the build served for the task, then the newest one on its
/// branch, then the newest of any build, then any.
pub async fn choose_kit_to_copy<Answer: Future<Output = bool>>(
    records: &[KitRecord],
    served_key: Option<&str>,
    on_branch: impl Fn(String) -> Answer,
) -> Option<KitChoice> {
    let choice = |record: &KitRecord, on_branch| {
        Some(KitChoice {
            record: record.clone(),
            on_branch,
        })
    };
    if let Some(served) = records
        .iter()
        .find(|record| Some(record.key.as_str()) == served_key)
    {
        return choice(served, true);
    }
    let asked = records.iter().map(|record| {
        let commit = record.build.as_ref().map(|build| build.commit.clone());
        OptionFuture::from(commit.map(&on_branch))
    });
    let answers = join_all(asked.collect::<Vec<_>>()).await;
    if let Some((record, _)) = records
        .iter()
        .zip(answers)
        .find(|(_, on_branch)| *on_branch == Some(true))
    {
        return choice(record, true);
    }
    let any_build = records.iter().find(|record| record.build.is_some());
    choice(any_build.or(records.first())?, false)
}

/// The files of a save without the parts of the kit no board uses.
#[must_use]
pub fn without_unused_kit(files: Vec<ArtifactFileInput>) -> Vec<ArtifactFileInput> {
    let kit_prefix = format!("{KIT_FOLDER_FROM_BOARD}/");
    let styles_path = format!("{kit_prefix}{KIT_STYLES_FILE}");
    let is_in_kit = |file: &ArtifactFileInput| file.path.to_lowercase().starts_with(&kit_prefix);
    if !files.iter().any(is_in_kit) {
        return files;
    }
    let text_of = |file: &ArtifactFileInput| {
        let bytes = file.as_bytes().unwrap_or_default();
        String::from_utf8_lossy(bytes).into_owned()
    };
    let is_board = |file: &ArtifactFileInput| {
        let path = file.path.to_lowercase();
        !is_in_kit(file)
            && [".html", ".htm", ".css"]
                .iter()
                .any(|extension| path.ends_with(extension))
    };
    let mut naming: Vec<String> = files
        .iter()
        .filter(|file| is_board(file))
        .map(text_of)
        .collect();
    let styles = files
        .iter()
        .position(|file| file.path.to_lowercase() == styles_path);
    let is_linked = styles.is_some() && naming.iter().any(|text| text.contains(&styles_path));
    if let Some(styles) = styles
        .and_then(|index| files.get(index))
        .filter(|_| is_linked)
    {
        naming.push(text_of(styles));
    }
    let kit_names = files
        .iter()
        .enumerate()
        .filter(|(index, file)| is_in_kit(file) && Some(*index) != styles);
    let mut names: Vec<&str> = kit_names.map(|(_, file)| name_of(file)).collect();
    // The longest first, so that a name inside a longer one is not found there.
    names.sort_by_key(|name| std::cmp::Reverse(length(name)));
    let mut named: HashSet<String> = HashSet::new();
    if !names.is_empty() {
        let pattern: Vec<String> = names.iter().map(|name| escape(name)).collect();
        let any_name = JsRegex::new(&pattern.join("|"), "g");
        for text in &naming {
            named.extend(any_name.all(text).into_iter().map(str::to_owned));
        }
    }
    let kept = files.into_iter().enumerate().filter(|(index, file)| {
        if !is_in_kit(file) {
            true
        } else if Some(*index) == styles {
            is_linked
        } else {
            named.contains(name_of(file))
        }
    });
    kept.map(|(_, file)| file).collect()
}

fn name_of(file: &ArtifactFileInput) -> &str {
    file.path
        .rsplit_once('/')
        .map_or(&file.path, |(_, name)| name)
}

/// The size of a kit's stylesheet, or `None` when it cannot be read.
pub async fn kit_styles_bytes(kit: &dyn ArtifactFs, key: &str) -> Option<usize> {
    let file = kit_file(kit, key, &[KIT_STYLES_FILE]);
    let bytes = kit.read_file(&file, MAX_ARTIFACT_FILE_BYTES).await.ok()??;
    Some(bytes.len())
}

impl LocalArtifacts {
    /// `designKitLineFor(projectPath)`: the newest kit in one line, or `None` for a project without one.
    pub async fn design_kit_line(&self, project_path: Option<&str>) -> Option<String> {
        let project_path = project_path.filter(|path| !path.is_empty())?;
        let kit = self.design_kit(&self.place(project_path).ok()?).ok()?;
        let records = list_kit_records(kit.as_ref()).await.ok()?;
        records.first().map(kit_line)
    }
}

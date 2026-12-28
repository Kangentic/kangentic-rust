//! Finds the files a note shows: `embeds.ts`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use kangentic_i18n::compare_text;
use regex::{Captures, Regex};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::js_pattern;
use super::vault::{VaultFiles, from_vault_path};
use crate::js::{decode_uri_component, length, trim};
use crate::shared::download_file::MAX_ATTACHMENT_SIZE;

/// `VaultIndex`: every file of the vault, by what a note can call it.
#[derive(Debug, Default)]
pub(super) struct VaultIndex {
    files: HashSet<String>,
    by_path: HashMap<String, String>,
    by_name: HashMap<String, Vec<String>>,
    /// The size of each file a note showed so far. `None` when it could not be read.
    sizes: HashMap<String, Option<u64>>,
}

/// `foldPath`: the same for every case, and for both ways to write an accent.
fn fold(vault_path: &str) -> String {
    vault_path.nfc().collect::<String>().to_lowercase()
}

/// `path.posix.dirname`
fn folder_of(vault_path: &str) -> &str {
    vault_path
        .rsplit_once('/')
        .map_or(".", |(folder, _)| folder)
}

impl VaultIndex {
    /// `buildVaultIndex`
    pub(super) fn new(files: Vec<String>) -> Self {
        let mut index = Self::default();
        for file in &files {
            let folded = fold(file);
            let name = folded.rsplit('/').next().unwrap_or_default().to_owned();
            index.by_name.entry(name).or_default().push(file.clone());
            index.by_path.entry(folded).or_insert_with(|| file.clone());
        }
        index.files = files.into_iter().collect();
        index
    }

    /// `lookupPath`
    fn at_path(&self, vault_path: &str) -> Option<&str> {
        self.files
            .get(vault_path)
            .or_else(|| self.by_path.get(&fold(vault_path)))
            .map(String::as_str)
    }

    /// `resolveFile`: the file a note means, which Obsidian looks for in the same places.
    fn find(&self, target: &str, note: &str) -> Option<&str> {
        let folder = folder_of(note);
        let beside_note = || match folder {
            "." => normalize(target),
            folder => normalize(&format!("{folder}/{target}")),
        };
        if target.starts_with("./") || target.starts_with("../") {
            return self.at_path(&beside_note());
        }
        if target.contains('/') {
            let from_top = normalize(target.trim_start_matches('/'));
            return self
                .at_path(&from_top)
                .or_else(|| self.at_path(&beside_note()));
        }
        let candidates = self.by_name.get(&fold(target))?;
        candidates
            .iter()
            .find(|candidate| folder_of(candidate) == folder)
            .or_else(|| {
                candidates
                    .iter()
                    .min_by(|left, right| closer_to_top(left, right))
            })
            .map(String::as_str)
    }
}

/// `path.posix.normalize`
fn normalize(path: &str) -> String {
    let is_absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if is_absolute => {}
            part => parts.push(part),
        }
    }
    let start = if is_absolute { "/" } else { "" };
    let end = if path.ends_with('/') && !parts.is_empty() {
        "/"
    } else {
        ""
    };
    match parts.join("/") {
        path if path.is_empty() && !is_absolute => ".".to_owned(),
        path => format!("{start}{path}{end}"),
    }
}

/// `path.posix.extname`, in small letters.
fn extension(path: &str) -> String {
    let path = path.trim_end_matches('/');
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        None | Some(0) => String::new(),
        Some(_) if name == ".." => String::new(),
        Some(dot) => name[dot..].to_lowercase(),
    }
}

/// `closerToTop`: the file in fewer folders first, then the shorter path.
fn closer_to_top(left: &str, right: &str) -> Ordering {
    let depth = |path: &str| path.split('/').count();
    depth(left)
        .cmp(&depth(right))
        .then_with(|| length(left).cmp(&length(right)))
        .then_with(|| compare_text(left, right))
}

/// `decodeURI`: like `decodeURIComponent`, but an escaped `#`, `/` and the like stays escaped.
fn decode_uri(text: &str) -> Option<String> {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"%([0-9A-Fa-f]{2})"));
    let kept = ESCAPE.replace_all(text, |escape: &Captures<'_>| {
        let code = u8::from_str_radix(&escape[1], 16).unwrap_or_default();
        if b";/?:@&=+$,#".contains(&code) {
            format!("%25{}", &escape[1])
        } else {
            escape[0].to_owned()
        }
    });
    decode_uri_component(&kept)
}

/// `embedTargets`: what `![[...]]` and `![](...)` name, in that order.
pub(super) fn embed_targets(text: &str) -> Vec<String> {
    static WIKI: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"!\[\[([^\]\n]+)\]\]"));
    static MARKDOWN: LazyLock<Regex> = LazyLock::new(|| {
        js_pattern(r#"!\[[^\]\n]*\]\(\s*(<[^>\n]+>|[^)\s]+)(?:\s+"[^"\n]*")?\s*\)"#)
    });
    static SCHEME: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"^(?i-u)[a-z][a-z0-9+.\-]*:"));
    let until = |text: &str, end: char| trim(text.split(end).next().unwrap_or_default()).to_owned();
    let wiki = WIKI.captures_iter(text).map(|found| {
        let target = found[1].split('|').next().unwrap_or_default();
        until(target, '#')
    });
    let markdown = MARKDOWN.captures_iter(text).filter_map(|found| {
        let target = trim(&found[1]);
        let target = target
            .strip_prefix('<')
            .and_then(|target| target.strip_suffix('>'))
            .unwrap_or(target);
        if SCHEME.is_match(target) {
            return None;
        }
        let target = decode_uri(target).unwrap_or_else(|| target.to_owned());
        Some(until(&target, '#'))
    });
    wiki.chain(markdown)
        .filter(|target| !target.is_empty())
        .collect()
}

/// `EmbedResolution`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub(super) enum EmbedResolution {
    File {
        vault_path: String,
    },
    /// Another note, which stays a link.
    Note,
    Missing,
}

/// `resolveEmbed`
pub(super) fn resolve_embed(target: &str, note: &str, index: &VaultIndex) -> EmbedResolution {
    let target = target.replace('\\', "/");
    if matches!(extension(&target).as_str(), "" | ".md") {
        return EmbedResolution::Note;
    }
    if let Some(file) = index.find(&target, note) {
        return EmbedResolution::File {
            vault_path: file.to_owned(),
        };
    }
    // The dot can be part of a note's name.
    match index.find(&format!("{target}.md"), note) {
        Some(_) => EmbedResolution::Note,
        None => EmbedResolution::Missing,
    }
}

/// `EmbeddedFile`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EmbeddedFile {
    pub(super) vault_path: String,
    pub(super) size_bytes: u64,
}

/// `collectEmbeddedFiles`: the files a text shows, and how many of them cannot be attached.
pub(super) fn collect_embedded_files(
    files: &dyn VaultFiles,
    text: &str,
    note: &str,
    index: &mut VaultIndex,
    vault_root: &Path,
) -> (Vec<EmbeddedFile>, usize) {
    let (mut found, mut skipped, mut seen) = (Vec::new(), 0, HashSet::new());
    for target in embed_targets(text) {
        let vault_path = match resolve_embed(&target, note, index) {
            EmbedResolution::Note => continue,
            EmbedResolution::Missing => {
                skipped += 1;
                continue;
            }
            EmbedResolution::File { vault_path } => vault_path,
        };
        if !seen.insert(vault_path.clone()) {
            continue;
        }
        let size = *index.sizes.entry(vault_path.clone()).or_insert_with(|| {
            let stats = files
                .stats(&from_vault_path(vault_root, &vault_path))
                .ok()?;
            Some(stats.size)
        });
        match size.filter(|size| *size <= MAX_ATTACHMENT_SIZE as u64) {
            Some(size_bytes) => found.push(EmbeddedFile {
                vault_path,
                size_bytes,
            }),
            None => skipped += 1,
        }
    }
    (found, skipped)
}

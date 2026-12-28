//! `project-relocation.ts`: what Gemini saved about a project that moved.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::{replace_path_prefix, to_forward_slash};
use kangentic_agent_launch::folders::{
    RelocationPathPair, RewriteOptions, atomic_write_file_with_backup, collect_relocation_pairs,
    rename_or_merge_directory,
};
use kangentic_shared_domain::js;
use serde_json::{Value, json};

use super::home::gemini_home_directory;
use crate::Machine;
use crate::json::{Record, object, parse_record};

/// Gemini names a project's folder the same in both.
const SLUG_ROOTS: [&str; 2] = ["tmp", "history"];
const REWRITE: RewriteOptions<'static> = RewriteOptions {
    backup: true,
    log_tag: "[GEMINI_RELOCATE]",
};

/// `mirrorPathStyle(template, targetPath)`: a path written the way another one is.
fn in_style_of(template: &str, path: &str, platform: Platform) -> String {
    let is_forward = template.contains('/') && !template.contains('\\');
    let path = if is_forward {
        to_forward_slash(path)
    } else {
        path.to_owned()
    };
    if platform.is_windows() && template == template.to_lowercase() {
        path.to_lowercase()
    } else {
        path
    }
}

/// `migrateGeminiProjectData(oldProjectPath, newProjectPath)`: only for a Gemini on this computer, as in the
/// original.
///
/// The app calls it through `GeminiTrust::migrate_project`, because both write the file of trusted folders.
pub fn migrate_gemini_project_data(machine: &Machine, old_path: &str, new_path: &str) {
    let platform = machine.platform;
    let mover = Mover {
        machine,
        home: gemini_home_directory(machine, None),
    };
    let (old, new) = (platform.resolve(&[old_path]), platform.resolve(&[new_path]));
    let registry = mover.registry();
    let known: Vec<String> = registry.keys().cloned().collect();
    let mut moved = IndexMap::new();
    for pair in collect_relocation_pairs(&*machine.disk, platform, &old, &new, &known) {
        match mover.migrate_pair(&pair, &registry) {
            Ok(Some((key, project))) => {
                moved.insert(key, project);
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(
                    "[GEMINI_RELOCATE] Failed to migrate {}: {error}",
                    pair.old_absolute
                );
            }
        }
    }
    if !moved.is_empty() {
        mover.rewrite_registry(&registry, &moved);
    }
    mover.rewrite_trusted_folders(&old, &new);
}

/// Where the registry has a project now.
struct MovedProject {
    key: String,
    slug: String,
}

struct Mover<'a> {
    machine: &'a Machine,
    home: String,
}

impl Mover<'_> {
    fn path(&self, parts: &[&str]) -> String {
        self.machine
            .platform
            .join(&[&[self.home.as_str()], parts].concat())
    }

    /// `readProjectsRegistry()`: the folder's name of each project.
    fn registry(&self) -> IndexMap<String, String> {
        let text = self
            .machine
            .disk
            .read_text(&self.path(&["projects.json"]))
            .ok();
        let file = text.as_deref().and_then(parse_record).unwrap_or_default();
        let projects = object(&file, "projects").map(js::in_property_order);
        let projects = projects.into_iter().flatten();
        projects
            .filter_map(|(path, slug)| Some((path.clone(), slug.as_str()?.to_owned())))
            .collect()
    }

    /// `migratePair(pair, registry, keyRewrites)`. A project keeps its folder's name when the new one is taken.
    fn migrate_pair(
        &self,
        pair: &RelocationPathPair,
        registry: &IndexMap<String, String>,
    ) -> io::Result<Option<(String, MovedProject)>> {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let is_project = |key: &String| platform.relative(key, &pair.old_absolute).is_empty();
        let old_key = registry
            .keys()
            .find(|key| is_project(key))
            .filter(|key| !key.is_empty());
        let named_after = |path: &str| platform.basename(path).to_lowercase();
        let old_slug = old_key
            .and_then(|key| registry.get(key))
            .filter(|slug| !slug.is_empty());
        let old_slug = old_slug
            .cloned()
            .unwrap_or_else(|| named_after(&pair.old_absolute));
        let new_slug = named_after(&pair.new_absolute);

        let is_free = |slug: &str| {
            SLUG_ROOTS
                .iter()
                .all(|root| !disk.exists(&self.path(&[root, slug])))
        };
        let slug = if new_slug != old_slug && is_free(&new_slug) {
            for root in SLUG_ROOTS {
                let (from, to) = (self.path(&[root, &old_slug]), self.path(&[root, &new_slug]));
                rename_or_merge_directory(disk, platform, &from, &to)?;
            }
            new_slug
        } else {
            old_slug
        };
        for root in SLUG_ROOTS {
            self.rewrite_marker(&self.path(&[root, &slug, ".project_root"]), pair);
        }
        Ok(old_key.map(|old_key| {
            let key = in_style_of(old_key, &pair.new_absolute, platform);
            (old_key.clone(), MovedProject { key, slug })
        }))
    }

    /// `rewriteProjectRootMarker(...)`: the file in a project's folder that says whose it is.
    fn rewrite_marker(&self, path: &str, pair: &RelocationPathPair) {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let Ok(content) = disk.read_text(path) else {
            return;
        };
        let marked = js::trim(&content);
        let (old, new) = (
            platform.resolve(&[&pair.old_absolute]),
            platform.resolve(&[&pair.new_absolute]),
        );
        let Some(moved) =
            replace_path_prefix(marked, &old, &new, platform).filter(|path| !path.is_empty())
        else {
            return;
        };
        let line_end = if content.ends_with('\n') { "\n" } else { "" };
        let contents = in_style_of(marked, &moved, platform) + line_end;
        let options = RewriteOptions {
            backup: false,
            ..REWRITE
        };
        atomic_write_file_with_backup(disk, path, &contents, options);
    }

    /// `rewriteProjectsRegistry(registry, keyRewrites)`: a project the new place has already wins.
    ///
    /// Kept from the original: only `projects` is written back, so any other member of the file is lost, and so is a
    /// project whose name is no text.
    fn rewrite_registry(
        &self,
        registry: &IndexMap<String, String>,
        moved: &IndexMap<String, MovedProject>,
    ) {
        let mut rebuilt = Record::new();
        for (path, slug) in registry {
            let (path, slug) = match moved.get(path) {
                Some(project) if registry.contains_key(&project.key) => continue,
                Some(project) => (&project.key, &project.slug),
                None => (path, slug),
            };
            rebuilt
                .entry(path.clone())
                .or_insert_with(|| slug.clone().into());
        }
        let contents = js::stringify_pretty(&json!({ "projects": rebuilt }));
        atomic_write_file_with_backup(
            &*self.machine.disk,
            &self.path(&["projects.json"]),
            &contents,
            REWRITE,
        );
    }

    /// `rewriteTrustedFolders(oldResolved, newResolved)`: an entry the new place has already wins.
    fn rewrite_trusted_folders(&self, old: &str, new: &str) {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let path = self.path(&["trustedFolders.json"]);
        let Some(entries) = disk.read_text(&path).ok().as_deref().and_then(parse_record) else {
            return;
        };
        let moved_to = |folder: &str| {
            let moved = replace_path_prefix(folder, old, new, platform)?;
            (!moved.is_empty()).then(|| in_style_of(folder, &moved, platform))
        };
        let mut rebuilt = Record::new();
        let mut has_moved = false;
        for (folder, level) in js::in_property_order(&entries) {
            let moved = moved_to(folder);
            has_moved |= moved.is_some();
            if moved
                .as_ref()
                .is_some_and(|moved| entries.contains_key(moved))
            {
                continue;
            }
            rebuilt
                .entry(moved.unwrap_or_else(|| folder.clone()))
                .or_insert_with(|| level.clone());
        }
        if has_moved {
            let contents = js::stringify_pretty(&Value::Object(rebuilt));
            atomic_write_file_with_backup(disk, &path, &contents, REWRITE);
        }
    }
}

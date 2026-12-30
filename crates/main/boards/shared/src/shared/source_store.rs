//! The sources a project imports from, kept in the project's own settings.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kangentic_shared_types::{ExternalSource, ImportSource, StringEnum as _};
use serde::Deserialize as _;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::adapter::PreparedSource;
use super::in_order::lock;
use crate::error::BoardError;
use crate::js::{to_iso_string, trim};
use crate::outside::Clock;

/// How one service's links are read.
#[derive(Debug, Clone, Copy)]
pub struct SourceUrlParser {
    /// What a link covers, or a refusal that tells what a link should look like.
    pub parse: fn(&str) -> Result<String, BoardError>,
    /// The name of a source nobody named.
    pub build_label: fn(&str) -> String,
}

/// The readers of every service there is.
#[derive(Debug, Clone, Default)]
pub struct SourceUrlParsers(HashMap<ExternalSource, SourceUrlParser>);

impl SourceUrlParsers {
    /// `registerSourceUrlParser`
    pub fn register(&mut self, source: ExternalSource, parser: SourceUrlParser) {
        self.0.insert(source, parser);
    }

    /// `parseUrlForSource`: what the link covers.
    ///
    /// # Errors
    ///
    /// When it is not a link of this service.
    pub fn parse(&self, source: ExternalSource, url: &str) -> Result<String, BoardError> {
        let parser = self
            .0
            .get(&source)
            .ok_or_else(|| BoardError::Other(format!("Unsupported source type: {source}")))?;
        (parser.parse)(trim(url).trim_end_matches('/'))
    }
}

/// The settings a project has of its own.
///
/// The original reads and saves them in one go on one thread. A change of the sources holds a lock from
/// `load` to `save`, so two of those never lose each other. Whoever else saves these settings has to keep
/// clear of them in its own `save`.
pub trait ProjectOverrides: Send + Sync {
    /// `loadProjectOverrides`
    fn load(&self, project_path: &str) -> Option<Map<String, Value>>;

    /// `saveProjectOverrides`. It reports a write that fails, and says whether it worked.
    fn save(&self, project_path: &str, overrides: Map<String, Value>) -> bool;
}

/// `ImportSourceStore`: the sources of one project.
pub struct ImportSourceStore {
    project_path: String,
    overrides: Arc<dyn ProjectOverrides>,
    parsers: Arc<SourceUrlParsers>,
    clock: Arc<dyn Clock>,
}

const KEY: &str = "importSources";

/// Held while a change reads and saves the settings. Every store shares it, because each call makes a store
/// of its own, and two of them can be of the same project.
static CHANGING: Mutex<()> = Mutex::new(());

impl ImportSourceStore {
    /// The store of the project in this folder.
    #[must_use]
    pub fn new(
        project_path: String,
        overrides: Arc<dyn ProjectOverrides>,
        parsers: Arc<SourceUrlParsers>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            project_path,
            overrides,
            parsers,
            clock,
        }
    }

    /// Every source of a service this version has.
    #[must_use]
    pub fn list(&self) -> Vec<ImportSource> {
        self.read().1.iter().filter_map(typed).collect()
    }

    /// Adds a source, or returns the one that covers the same already.
    ///
    /// # Errors
    ///
    /// When the link is not one of this service.
    pub fn add(
        &self,
        source: ExternalSource,
        url: &str,
        prepared: Option<&PreparedSource>,
        task_label: Option<&str>,
        name: Option<&str>,
    ) -> Result<ImportSource, BoardError> {
        let _changing = lock(&CHANGING);
        let (config, mut sources) = self.read();
        let repository = match prepared.and_then(|prepared| prepared.repository.clone()) {
            Some(repository) => repository,
            None => self.parsers.parse(source, url)?,
        };
        let has = |existing: &Value, key: &str, text: &str| existing[key].as_str() == Some(text);
        let existing = sources
            .iter()
            .find(|existing| {
                has(existing, "source", source.as_str()) && has(existing, "repository", &repository)
            })
            .and_then(typed);
        if let Some(existing) = existing {
            return Ok(existing);
        }
        let label = [name, prepared.map(|prepared| prepared.label.as_str())]
            .into_iter()
            .flatten()
            .find_map(filled)
            .unwrap_or_else(|| match self.parsers.0.get(&source) {
                Some(parser) => (parser.build_label)(&repository),
                None => repository.clone(),
            });
        let added = ImportSource {
            id: Uuid::new_v4().to_string(),
            source: source.into(),
            label,
            repository,
            url: url.to_owned(),
            created_at: to_iso_string(self.clock.now_ms()).unwrap_or_default(),
            scope_kind: prepared
                .and_then(|prepared| prepared.scope_kind)
                .map(Into::into),
            host: prepared
                .and_then(|prepared| prepared.host.clone())
                .filter(|host| !host.is_empty()),
            task_label: task_label.and_then(filled),
        };
        sources.push(
            serde_json::to_value(&added).map_err(|error| BoardError::Other(error.to_string()))?,
        );
        self.write(config, sources);
        Ok(added)
    }

    /// Removes a source.
    pub fn remove(&self, id: &str) {
        let _changing = lock(&CHANGING);
        let (config, mut sources) = self.read();
        sources.retain(|source| !has_id(source, id));
        self.write(config, sources);
    }

    /// Renames a source. `None` when there is none with this id, or the name is blank.
    pub fn update_label(&self, id: &str, label: &str) -> Option<ImportSource> {
        let label = filled(label)?;
        self.change(id, |source| {
            source.insert("label".to_owned(), label.into());
        })
    }

    /// Changes the label a source puts on its items, and its name unless that is blank. `None` when there is
    /// no source with this id.
    pub fn update(&self, id: &str, task_label: &str, name: Option<&str>) -> Option<ImportSource> {
        self.change(id, |source| {
            if let Some(name) = name.and_then(filled) {
                source.insert("label".to_owned(), name.into());
            }
            match filled(task_label) {
                Some(label) => source.insert("taskLabel".to_owned(), label.into()),
                None => source.shift_remove("taskLabel"),
            };
        })
    }

    fn change(
        &self,
        id: &str,
        change: impl FnOnce(&mut Map<String, Value>),
    ) -> Option<ImportSource> {
        let _changing = lock(&CHANGING);
        let (config, mut sources) = self.read();
        let source = sources.iter_mut().find(|source| has_id(source, id))?;
        change(source.as_object_mut()?);
        let changed = typed(source);
        self.write(config, sources);
        changed
    }

    /// The settings, and the sources in them as they were written.
    fn read(&self) -> (Map<String, Value>, Vec<Value>) {
        let config = self.overrides.load(&self.project_path).unwrap_or_default();
        let sources = config.get(KEY).and_then(Value::as_array);
        let sources = sources
            .into_iter()
            .flatten()
            .filter(|source| {
                let source = source.get("source").and_then(Value::as_str);
                source
                    .and_then(ExternalSource::from_text)
                    .is_some_and(|source| self.parsers.0.contains_key(&source))
            })
            .cloned()
            .collect();
        (config, sources)
    }

    fn write(&self, mut config: Map<String, Value>, sources: Vec<Value>) {
        config.insert(KEY.to_owned(), Value::Array(sources));
        self.overrides.save(&self.project_path, config);
    }
}

/// The source for the screen. The original hands on whatever was saved, so a text that is missing or damaged
/// is an empty one here, and never hides the source. The saved one stays as it is.
fn typed(source: &Value) -> Option<ImportSource> {
    let mut source = source.as_object()?.clone();
    for key in ["id", "label", "repository", "url", "createdAt"] {
        if !source.get(key).is_some_and(Value::is_string) {
            source.insert(key.to_owned(), "".into());
        }
    }
    for key in ["scopeKind", "host", "taskLabel"] {
        if source.get(key).is_some_and(|value| !value.is_string()) {
            source.shift_remove(key);
        }
    }
    ImportSource::deserialize(Value::Object(source)).ok()
}

fn has_id(source: &Value, id: &str) -> bool {
    source.get("id").and_then(Value::as_str) == Some(id)
}

/// The text without the space around it, unless nothing is left.
fn filled(text: &str) -> Option<String> {
    Some(trim(text))
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FixedClock;
    use kangentic_shared_types::ImportSourceScopeKind;
    use serde_json::json;

    const URL: &str = "https://trello.com/b/abc123";

    #[derive(Default)]
    struct Overrides(Mutex<Map<String, Value>>);

    impl ProjectOverrides for Overrides {
        fn load(&self, project_path: &str) -> Option<Map<String, Value>> {
            assert_eq!(project_path, "/repo");
            let config = self.0.lock().unwrap().clone();
            // A file takes a while, so that two changes at once really overlap.
            std::thread::sleep(std::time::Duration::from_millis(1));
            Some(config)
        }

        fn save(&self, _project_path: &str, overrides: Map<String, Value>) -> bool {
            *self.0.lock().unwrap() = overrides;
            true
        }
    }

    /// A folder nobody may write to. The settings in memory take the change all the same.
    #[derive(Default)]
    struct ReadOnly(Overrides);

    impl ProjectOverrides for ReadOnly {
        fn load(&self, project_path: &str) -> Option<Map<String, Value>> {
            self.0.load(project_path)
        }

        fn save(&self, project_path: &str, overrides: Map<String, Value>) -> bool {
            self.0.save(project_path, overrides);
            false
        }
    }

    fn rig(config: Value) -> (Arc<Overrides>, ImportSourceStore) {
        let overrides = Arc::new(Overrides(Mutex::new(config.as_object().unwrap().clone())));
        (overrides.clone(), store_of(overrides))
    }

    fn store_of(overrides: Arc<dyn ProjectOverrides>) -> ImportSourceStore {
        let mut parsers = SourceUrlParsers::default();
        parsers.register(
            ExternalSource::Trello,
            SourceUrlParser {
                parse: |url| Ok(url.trim_start_matches("https://").to_owned()),
                build_label: |repository| format!("Trello: {repository}"),
            },
        );
        let clock = Arc::new(FixedClock(1_767_225_600_000));
        ImportSourceStore::new("/repo".to_owned(), overrides, Arc::new(parsers), clock)
    }

    fn add(store: &ImportSourceStore, prepared: Option<&PreparedSource>) -> ImportSource {
        store
            .add(ExternalSource::Trello, URL, prepared, None, None)
            .unwrap()
    }

    fn prepared(label: &str, repository: &str) -> PreparedSource {
        PreparedSource {
            label: label.to_owned(),
            repository: Some(repository.to_owned()),
            ..Default::default()
        }
    }

    /// These are the cases of `source-store.test.ts`.
    #[test]
    fn adds_a_source_once_and_keeps_the_other_settings() {
        let (overrides, store) =
            rig(json!({ "importSources": "damaged", "someOtherSetting": "keep-me" }));
        let added = store
            .add(
                ExternalSource::Trello,
                " https://trello.com/b/abc123// ",
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(add(&store, None), added);
        assert_eq!(store.list(), std::slice::from_ref(&added));
        assert_eq!(
            Value::Object(overrides.0.lock().unwrap().clone()).to_string(),
            json!({
                "importSources": [{
                    "id": added.id,
                    "source": "trello",
                    "label": "Trello: trello.com/b/abc123",
                    "repository": "trello.com/b/abc123",
                    "url": " https://trello.com/b/abc123// ",
                    "createdAt": "2026-01-01T00:00:00.000Z",
                }],
                "someOtherSetting": "keep-me",
            })
            .to_string()
        );
    }

    #[test]
    fn changes_and_removes_a_source() {
        let (_, store) = rig(json!({}));
        let id = add(&store, None).id;
        assert_eq!(
            store.update_label(&id, " My Renamed Board ").unwrap().label,
            "My Renamed Board"
        );
        assert_eq!(store.update_label(&id, "  "), None);
        assert_eq!(store.update_label("gone", "x"), None);
        let changed = store.update(&id, " openspec ", Some("Changes")).unwrap();
        assert_eq!(
            (changed.label.as_str(), changed.task_label.as_deref()),
            ("Changes", Some("openspec"))
        );
        assert_eq!(changed.repository, "trello.com/b/abc123");
        let cleared = store.update(&id, "", Some("   ")).unwrap();
        assert_eq!(
            (cleared.label.as_str(), cleared.task_label),
            ("Changes", None)
        );
        assert_eq!(store.update("gone", "x", None), None);
        store.remove(&id);
        assert_eq!(store.list(), []);
    }

    /// Whoever saves the settings tells of a write that fails.
    #[test]
    fn a_save_that_fails_does_not_fail_the_change() {
        let store = store_of(Arc::new(ReadOnly::default()));
        let added = add(&store, None);
        assert_eq!(store.list(), std::slice::from_ref(&added));
        store.remove(&added.id);
        assert_eq!(store.list(), []);
    }

    #[test]
    fn takes_what_the_service_knows_over_what_was_typed() {
        let (_, store) = rig(json!({}));
        let scoped = PreparedSource {
            scope_kind: Some(ImportSourceScopeKind::Group),
            host: Some("git.example.com".to_owned()),
            ..prepared("acme/platform", "git.example.com|group:acme/platform")
        };
        let added = add(&store, Some(&scoped));
        assert_eq!(
            (added.label.as_str(), added.repository.as_str()),
            ("acme/platform", "git.example.com|group:acme/platform")
        );
        assert_eq!(
            (added.scope_kind.clone(), added.host.as_deref()),
            (
                Some(ImportSourceScopeKind::Group.into()),
                Some("git.example.com")
            )
        );
        let same = prepared("Renamed", "git.example.com|group:acme/platform");
        assert_eq!(add(&store, Some(&same)), added);
        let plain = add(&store, Some(&prepared("   ", "site.example|two")));
        assert_eq!(plain.label, "Trello: site.example|two");
        assert_eq!((plain.scope_kind, plain.host), (None, None));
        assert_eq!(store.list().len(), 2);
    }

    #[test]
    fn a_typed_name_wins_and_a_label_is_trimmed() {
        let (_, store) = rig(json!({}));
        let service = prepared("From the service", "x");
        let added = store
            .add(
                ExternalSource::Trello,
                URL,
                Some(&service),
                Some("  web  "),
                Some("  OpenSpec changes "),
            )
            .unwrap();
        assert_eq!(
            (added.label.as_str(), added.task_label.as_deref()),
            ("OpenSpec changes", Some("web"))
        );
    }

    #[test]
    fn drops_a_source_of_a_service_that_is_gone_with_the_next_write() {
        let folder = json!({ "id": "old", "source": "repo_folder", "label": "a", "repository": "a", "url": "a", "createdAt": "" });
        let (overrides, store) = rig(json!({ "importSources": [folder] }));
        assert_eq!(store.list(), []);
        add(&store, None);
        let saved = overrides.0.lock().unwrap()["importSources"].clone();
        assert_eq!(saved.as_array().unwrap().len(), 1);
        assert_eq!(saved[0]["source"], "trello");
    }

    #[test]
    fn shows_a_damaged_source_and_adds_it_no_second_time() {
        let damaged = json!({ "id": "old", "source": "trello", "repository": "trello.com/b/abc123", "label": 5, "host": null });
        let (overrides, store) = rig(json!({ "importSources": [damaged] }));
        let listed = store.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (
                listed[0].id.as_str(),
                listed[0].label.as_str(),
                &listed[0].host
            ),
            ("old", "", &None)
        );
        assert_eq!(add(&store, None), listed[0]);
        assert_eq!(
            store
                .update("old", "web", None)
                .unwrap()
                .task_label
                .unwrap(),
            "web"
        );
        let saved = overrides.0.lock().unwrap()["importSources"].clone();
        let expected = json!([{ "id": "old", "source": "trello", "repository": "trello.com/b/abc123", "label": 5, "host": null, "taskLabel": "web" }]);
        assert_eq!(saved, expected);
    }

    #[test]
    fn keeps_every_source_that_is_added_at_once() {
        let (_, store) = rig(json!({}));
        std::thread::scope(|scope| {
            for number in 0..8 {
                let store = &store;
                scope.spawn(move || add(store, Some(&prepared("", &number.to_string()))));
            }
        });
        assert_eq!(store.list().len(), 8);
    }

    #[test]
    fn refuses_a_service_it_has_no_reader_for() {
        let (_, store) = rig(json!({}));
        let error = store
            .add(ExternalSource::Jira, "x", None, None, None)
            .unwrap_err();
        assert_eq!(error.to_string(), "Unsupported source type: jira");
    }

    /// A board can name what it prepared without this version knowing how to read its links.
    #[test]
    fn a_source_nobody_can_name_is_called_what_it_covers() {
        let (_, store) = rig(json!({}));
        let found = PreparedSource {
            label: String::new(),
            repository: Some("ACME".to_owned()),
            ..Default::default()
        };
        let added = store
            .add(ExternalSource::Jira, URL, Some(&found), None, None)
            .unwrap();
        assert_eq!(added.label, "ACME");
    }
}

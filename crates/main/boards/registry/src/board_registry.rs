//! Every service issues can be imported from.

use std::sync::Arc;

use indexmap::IndexMap;
use indexmap::map::Entry;
use kangentic_shared_types::ExternalSource;

use crate::error::BoardError;
use crate::shared::adapter::{AdapterStatus, BoardAdapter};

/// `trackFeatureUsed`, which counts that a feature was used.
pub type FeatureUsed = Box<dyn Fn(&'static str) + Send + Sync>;

/// `BoardRegistry`: the adapters, in the order they were added.
pub struct BoardRegistry {
    adapters: IndexMap<ExternalSource, Arc<dyn BoardAdapter>>,
    feature_used: FeatureUsed,
}

impl BoardRegistry {
    /// An empty one.
    #[must_use]
    pub fn new(feature_used: FeatureUsed) -> Self {
        Self {
            adapters: IndexMap::new(),
            feature_used,
        }
    }

    /// Adds an adapter.
    ///
    /// # Errors
    ///
    /// When there is one for the same service.
    pub fn register(&mut self, adapter: Arc<dyn BoardAdapter>) -> Result<(), BoardError> {
        let id = adapter.id();
        match self.adapters.entry(id) {
            Entry::Occupied(_) => Err(BoardError::Other(format!(
                "Board adapter '{id}' is already registered"
            ))),
            Entry::Vacant(place) => {
                place.insert(adapter);
                Ok(())
            }
        }
    }

    /// The adapter of a service.
    #[must_use]
    pub fn get(&self, id: ExternalSource) -> Option<&Arc<dyn BoardAdapter>> {
        self.adapters.get(&id)
    }

    /// The adapter of a service that has to be there.
    ///
    /// # Errors
    ///
    /// When it is not.
    pub fn get_or_error(&self, id: ExternalSource) -> Result<&Arc<dyn BoardAdapter>, BoardError> {
        self.get(id)
            .ok_or_else(|| BoardError::Other(format!("Board adapter not registered: {id}")))
    }

    /// Whether a service has an adapter.
    #[must_use]
    pub fn has(&self, id: ExternalSource) -> bool {
        self.adapters.contains_key(&id)
    }

    /// Every adapter.
    #[must_use]
    pub fn list(&self) -> Vec<Arc<dyn BoardAdapter>> {
        self.adapters.values().cloned().collect()
    }

    /// The adapter of a service the user wants to import from now.
    ///
    /// # Errors
    ///
    /// When it cannot be used yet.
    pub fn require_stable(&self, id: ExternalSource) -> Result<&Arc<dyn BoardAdapter>, BoardError> {
        let adapter = self.get_or_error(id)?;
        if adapter.status() == AdapterStatus::Stub {
            return Err(BoardError::refusal(format!(
                "{} integration is not yet implemented.",
                adapter.display_name()
            )));
        }
        (self.feature_used)("board_integration");
        Ok(adapter)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::shared::adapter::{
        Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    };
    use async_trait::async_trait;
    use kangentic_shared_types::{ImportFetchInput, ImportFetchResult};
    use std::sync::Mutex;

    type Renew = Box<dyn Fn() -> Supported<'static, ()> + Send + Sync>;

    /// An adapter that only has an id, a status and a renewal.
    pub(crate) struct NamedAdapter {
        pub(crate) id: ExternalSource,
        pub(crate) status: AdapterStatus,
        pub(crate) renew: Renew,
    }

    impl NamedAdapter {
        pub(crate) fn new(id: ExternalSource) -> Self {
            Self {
                id,
                status: AdapterStatus::Stable,
                renew: Box::new(|| None),
            }
        }
    }

    #[async_trait]
    impl BoardAdapter for NamedAdapter {
        fn id(&self) -> ExternalSource {
            self.id
        }

        fn display_name(&self) -> &'static str {
            "Sample"
        }

        fn icon(&self) -> &'static str {
            "sample"
        }

        fn status(&self) -> AdapterStatus {
            self.status
        }

        async fn check_prerequisites(
            &self,
            _repository: Option<&str>,
        ) -> Result<PrerequisiteResult, BoardError> {
            unreachable!()
        }

        async fn fetch(
            &self,
            _input: &ImportFetchInput,
            _find_already_imported: FindImported,
            _project: Option<&SourceProject>,
        ) -> Result<ImportFetchResult, BoardError> {
            unreachable!()
        }

        async fn download_images(&self, _markdown_body: &str) -> Result<Downloads, BoardError> {
            unreachable!()
        }

        fn keep_sign_in_alive(&self, _now: Option<i64>) -> Supported<'_, ()> {
            (self.renew)()
        }
    }

    #[test]
    fn keeps_adapters_in_order_and_takes_each_service_once() {
        let mut registry = BoardRegistry::new(Box::new(|_| {}));
        for id in [ExternalSource::Trello, ExternalSource::Asana] {
            registry.register(Arc::new(NamedAdapter::new(id))).unwrap();
        }
        let again = registry
            .register(Arc::new(NamedAdapter::new(ExternalSource::Trello)))
            .unwrap_err();
        assert_eq!(
            again.to_string(),
            "Board adapter 'trello' is already registered"
        );
        let ids: Vec<_> = registry.list().iter().map(|adapter| adapter.id()).collect();
        assert_eq!(ids, [ExternalSource::Trello, ExternalSource::Asana]);
        assert!(
            registry.has(ExternalSource::Asana) && registry.get(ExternalSource::Jira).is_none()
        );
        let missing = registry.get_or_error(ExternalSource::Jira).err().unwrap();
        assert_eq!(missing.to_string(), "Board adapter not registered: jira");
    }

    #[test]
    fn counts_only_an_import_that_can_start() {
        let used = Arc::new(Mutex::new(Vec::new()));
        let counted = used.clone();
        let mut registry = BoardRegistry::new(Box::new(move |feature| {
            counted.lock().unwrap().push(feature)
        }));
        let stub = NamedAdapter {
            status: AdapterStatus::Stub,
            ..NamedAdapter::new(ExternalSource::Asana)
        };
        registry.register(Arc::new(stub)).unwrap();
        registry
            .register(Arc::new(NamedAdapter::new(ExternalSource::Trello)))
            .unwrap();
        let refused = registry
            .require_stable(ExternalSource::Asana)
            .err()
            .unwrap();
        assert_eq!(
            refused,
            BoardError::refusal("Sample integration is not yet implemented.")
        );
        assert!(used.lock().unwrap().is_empty());
        assert!(registry.require_stable(ExternalSource::Trello).is_ok());
        assert_eq!(*used.lock().unwrap(), ["board_integration"]);
    }
}

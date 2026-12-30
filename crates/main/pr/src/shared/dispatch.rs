//! `pr-dispatch.ts`: which connector answers for a repository. A connector that could not answer never
//! turns into "there is no pull request".

use std::sync::Arc;

use super::connector::{PrConnector, ResolvedPr, Supported};
use super::errors::PrError;

/// `ResolveKind`: how a pull request is looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveKind {
    /// By its branch.
    ForBranch,
    /// By its number.
    ByNumber,
    /// By a commit.
    ByCommit,
}

impl ResolveKind {
    /// The original's name for it, which a message shows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ForBranch => "resolveForBranch",
            Self::ByNumber => "resolveByNumber",
            Self::ByCommit => "resolveByCommit",
        }
    }
}

/// `createDeferredDegrade`: puts off the failures of connectors that could not answer until every one was
/// asked.
#[derive(Debug, Default)]
pub struct DeferredDegrade {
    first_unavailable: Option<PrError>,
    first_transient: Option<PrError>,
}

impl DeferredDegrade {
    /// `attempt`: the answer, or `None` for one that could not be had. Any other failure comes back at once.
    ///
    /// # Errors
    /// A failure that says neither "not available" nor "try again".
    pub fn attempt<T>(
        &mut self,
        outcome: Result<Option<T>, PrError>,
    ) -> Result<Option<T>, PrError> {
        let error = match outcome {
            Ok(answer) => return Ok(answer),
            Err(error) => error,
        };
        let first = if error.is_transient() {
            &mut self.first_transient
        } else if error.is_unavailable() {
            &mut self.first_unavailable
        } else {
            return Err(error);
        };
        first.get_or_insert(error);
        Ok(None)
    }

    /// `pending`: the failure to end with when nobody had an answer. One the next try may not have goes first.
    #[must_use]
    pub fn pending(self) -> Option<PrError> {
        self.first_transient.or(self.first_unavailable)
    }
}

/// `selectOwningConnectors`: the connectors of the first remote, or else of any remote.
#[must_use]
pub fn select_owning_connectors<'connectors>(
    connectors: &'connectors [Arc<dyn PrConnector>],
    remote_urls: &[String],
    allow_secondary_fallback: bool,
) -> Vec<&'connectors dyn PrConnector> {
    let matching = |urls: &[String]| {
        connectors
            .iter()
            .map(AsRef::as_ref)
            .filter(|connector| connector.matches_remote(urls))
            .collect::<Vec<_>>()
    };
    let by_primary = matching(&remote_urls[..remote_urls.len().min(1)]);
    if by_primary.is_empty() && allow_secondary_fallback {
        matching(remote_urls)
    } else {
        by_primary
    }
}

/// `dispatchResolve`: asks each connector that owns the repository until one knows the pull request.
/// `invoke` answers `None` for a connector that has no such lookup.
///
/// # Errors
/// When no connector owns the repository, or none that does could answer.
pub async fn dispatch_resolve<'call>(
    connectors: &'call [Arc<dyn PrConnector>],
    remote_urls: Option<&[String]>,
    repo_cwd: &str,
    kind: ResolveKind,
    invoke: impl Fn(&'call dyn PrConnector) -> Supported<'call, Option<ResolvedPr>> + Send,
) -> Result<Option<ResolvedPr>, PrError> {
    let Some(remote_urls) = remote_urls else {
        return Err(PrError::Unavailable(format!(
            "Could not read the git remotes for {repo_cwd}, so no PR connector can be shown to own it."
        )));
    };
    // A number means nothing in another repository, so a secondary remote cannot answer for one.
    let owning = select_owning_connectors(connectors, remote_urls, kind != ResolveKind::ByNumber);
    if owning.is_empty() {
        return Err(PrError::Unavailable(match remote_urls.first() {
            None => {
                format!("No git remote is configured for {repo_cwd}, so no PR connector owns it.")
            }
            Some(first) => format!("No PR connector matches the remote {first}."),
        }));
    }
    let lookups: Vec<_> = owning
        .iter()
        .filter_map(|connector| invoke(*connector))
        .collect();
    if lookups.is_empty() {
        let names: Vec<&str> = owning.iter().map(|connector| connector.name()).collect();
        return Err(PrError::Unavailable(format!(
            "{} owns this remote but has no {} resolver.",
            names.join(", "),
            kind.as_str()
        )));
    }
    let mut degrade = DeferredDegrade::default();
    for lookup in lookups {
        if let Some(found) = degrade.attempt(lookup.await)? {
            return Ok(Some(found));
        }
    }
    degrade.pending().map_or(Ok(None), Err)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kangentic_boards_shared::error::BoardError;
    use kangentic_shared_types::{Number, PRState};
    use serde::Deserialize;
    use serde_json::json;

    use super::super::connector::{DetectedPr, PrResolveOptions};
    use super::*;

    /// The log names the lookup by the method of the original's connector.
    #[test]
    fn each_lookup_goes_by_the_name_of_its_method() {
        let kinds = [
            ResolveKind::ForBranch,
            ResolveKind::ByNumber,
            ResolveKind::ByCommit,
        ];
        assert_eq!(
            kinds.map(ResolveKind::as_str),
            ["resolveForBranch", "resolveByNumber", "resolveByCommit"]
        );
    }

    /// A connector of the recording: what it owns, and what each lookup does.
    #[derive(Clone, Deserialize)]
    struct Recorded {
        name: String,
        owns: Vec<String>,
        /// `None` has no lookup. Else `miss`, `found`, or the kind of a failure and its text.
        answer: Option<(String, String)>,
    }

    struct FakeConnector {
        name: &'static str,
        recorded: Recorded,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl PrConnector for FakeConnector {
        fn name(&self) -> &'static str {
            self.name
        }
        fn matches_remote(&self, remote_urls: &[String]) -> bool {
            remote_urls
                .iter()
                .any(|url| self.recorded.owns.contains(url))
        }
        fn matches_command(&self, _command_detail: &str) -> bool {
            false
        }
        fn extract(&self, _scrollback: &str) -> Option<DetectedPr> {
            None
        }
        fn resolve_for_branch<'call>(
            &'call self,
            _repo_cwd: &'call str,
            _branch_name: &'call str,
            _base_branch: Option<&'call str>,
            _options: PrResolveOptions,
        ) -> Supported<'call, Option<ResolvedPr>> {
            let (kind, text) = self.recorded.answer.clone()?;
            Some(Box::pin(async move {
                self.asked.lock().unwrap().push(self.recorded.name.clone());
                match kind.as_str() {
                    "miss" => Ok(None),
                    "found" => Ok(Some(ResolvedPr {
                        url: text,
                        number: Number::from(7),
                        state: PRState::Open,
                        base_ref_name: None,
                        updated_at: None,
                        merge_readiness: None,
                        head: None,
                    })),
                    "unavailable" => Err(PrError::Unavailable(text)),
                    "sign-in" => Err(PrError::SignInRequired { host: text }),
                    "transient" => Err(PrError::Transient(text)),
                    _ => Err(PrError::Board(BoardError::Other(text))),
                }
            }))
        }
    }

    fn connectors(
        recorded: Vec<Recorded>,
        asked: &Arc<Mutex<Vec<String>>>,
    ) -> Vec<Arc<dyn PrConnector>> {
        recorded
            .into_iter()
            .map(|recorded| -> Arc<dyn PrConnector> {
                Arc::new(FakeConnector {
                    name: recorded.name.clone().leak(),
                    recorded,
                    asked: Arc::clone(asked),
                })
            })
            .collect()
    }

    #[tokio::test]
    async fn dispatches_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "dispatch-resolve") {
            let asked = Arc::default();
            let connectors = connectors(case.argument(0), &asked);
            let remote_urls: Option<Vec<String>> = case.argument(1);
            let kind = match case.argument::<String>(2).as_str() {
                "resolveForBranch" => ResolveKind::ForBranch,
                "resolveByNumber" => ResolveKind::ByNumber,
                _ => ResolveKind::ByCommit,
            };
            let outcome = dispatch_resolve(
                &connectors,
                remote_urls.as_deref(),
                "/repo",
                kind,
                |connector| {
                    connector.resolve_for_branch("/repo", "work", None, PrResolveOptions::default())
                },
            )
            .await;
            let (found, error) = match outcome {
                Ok(found) => (found.map(|found| found.url), None),
                Err(error) => (None, Some(error)),
            };
            case.assert_returns(&json!({
                "found": found,
                "error": error.as_ref().map(|error| [error.name().to_owned(), error.to_string()]),
                "asked": *asked.lock().unwrap(),
            }));
        }
    }

    #[test]
    fn selects_owners_like_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "select-owning-connectors")
        {
            let connectors = connectors(case.argument(0), &Arc::default());
            let remote_urls: Vec<String> = case.argument(1);
            let fallback: Option<bool> = case.argument(2);
            let owning =
                select_owning_connectors(&connectors, &remote_urls, fallback.unwrap_or(true));
            case.assert_returns(&owning.iter().map(|owner| owner.name()).collect::<Vec<_>>());
        }
    }
}

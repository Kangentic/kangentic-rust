use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use indexmap::IndexSet;
use kangentic_boards_shared::shared::adapter::IssueLookupResult;
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_shared_domain::issue_links::parse_issue_or_pull_request_link;

use super::{IssueLinkHost, look_up_issue, ready_issue_link_servers};

/// How many titles one refresh asks for.
pub const ISSUE_TITLE_REFRESH_LIMIT: usize = 20;

/// The issue links of one project, as its database has them. Each call does its work on a thread for blocking
/// work, and answers `None` when the database is closed by then: one that looks first and works later could find
/// it closed in between.
pub trait IssueLinkTitles: Sync {
    type Failure;

    /// The addresses of links with no title, without the ones in `except`.
    fn list_untitled(
        &self,
        limit: usize,
        except: HashSet<String>,
    ) -> impl Future<Output = Result<Option<Vec<String>>, Self::Failure>> + Send;

    /// Gives every link to this address its title. Returns the tasks that have one.
    fn set_title(
        &self,
        url: &str,
        title: &str,
    ) -> impl Future<Output = Result<Option<Vec<String>>, Self::Failure>> + Send;
}

/// Looks up the titles of links that have none. The app has one.
#[derive(Debug, Default)]
pub struct IssueTitleRefresher {
    refreshing: Mutex<HashSet<String>>,
    /// By project, the addresses no tracker answered for. They are not asked again until the app restarts.
    unanswered: Mutex<HashMap<String, HashSet<String>>>,
}

fn locked<Held>(mutex: &Mutex<Held>) -> MutexGuard<'_, Held> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets the next refresh of the project start, however this one ends.
struct Refreshing<'a>(&'a IssueTitleRefresher, &'a str);

impl Drop for Refreshing<'_> {
    fn drop(&mut self) {
        locked(&self.0.refreshing).remove(self.1);
    }
}

impl IssueTitleRefresher {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the tasks whose links got a title. A second call for a project that is being refreshed does
    /// nothing.
    ///
    /// # Errors
    /// When the database fails.
    pub async fn refresh<Titles: IssueLinkTitles>(
        &self,
        host: &impl IssueLinkHost,
        project_id: &str,
        titles: &Titles,
    ) -> Result<Vec<String>, Titles::Failure> {
        if !locked(&self.refreshing).insert(project_id.to_owned()) {
            return Ok(Vec::new());
        }
        let _refreshing = Refreshing(self, project_id);
        let servers = ready_issue_link_servers(host).await;
        let unanswered = locked(&self.unanswered)
            .entry(project_id.to_owned())
            .or_default()
            .clone();
        let untitled = titles.list_untitled(ISSUE_TITLE_REFRESH_LIMIT, unanswered);
        let mut touched = IndexSet::new();
        for url in untitled.await?.unwrap_or_default() {
            let lookup = match parse_issue_or_pull_request_link(&url, &servers, parse_artifact_url)
            {
                Some(parsed) => look_up_issue(host, &parsed).await,
                None => IssueLookupResult::Unavailable,
            };
            let IssueLookupResult::Found { title } = lookup else {
                locked(&self.unanswered)
                    .entry(project_id.to_owned())
                    .or_default()
                    .insert(url);
                continue;
            };
            let Some(tasks) = titles.set_title(&url, &title).await? else {
                break;
            };
            touched.extend(tasks);
        }
        Ok(touched.into_iter().collect())
    }
}

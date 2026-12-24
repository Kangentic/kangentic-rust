//! `git-remotes.ts`: the remotes of a repository, kept for a moment.

use std::sync::{Arc, LazyLock, Mutex};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_diagnostics::project_log::carry_project_log;
use kangentic_git_core::git_read_queue::GitReadPriority;
use kangentic_shared_domain::js;
use serde::Serialize;

use crate::worktree_porcelain::lines;
use crate::worktrees::{Worktrees, lock};

const HIT_TTL_MS: i64 = 60_000;
const MISS_TTL_MS: i64 = 10_000;
const MAX_CACHE_ENTRIES: usize = 64;

static REMOTE_LINE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(\S+)\s+(.+?)\s+\((fetch|push)\)$", ""));

/// `GitRemote`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GitRemote {
    /// Its name, such as `origin`.
    pub name: String,
    /// Where it fetches from.
    pub url: String,
}

/// The remotes, `origin` first. `None` when git does not say.
pub type Remotes = Option<Arc<[GitRemote]>>;

struct Kept {
    remotes: Remotes,
    expires_at: i64,
}

#[derive(Default)]
pub(crate) struct RemotesCache {
    kept: Mutex<IndexMap<String, Kept>>,
    in_flight: Mutex<IndexMap<String, Shared<BoxFuture<'static, Remotes>>>>,
}

/// `parseRemoteOutput(raw)`
fn parse_remote_output(raw: &str) -> Vec<GitRemote> {
    let mut by_name = IndexMap::new();
    for line in lines(raw) {
        let Some(found) = REMOTE_LINE.captures(js::trim(line)) else {
            continue;
        };
        if &found[3] == "fetch" {
            by_name
                .entry(found[1].to_owned())
                .or_insert_with(|| found[2].to_owned());
        }
    }
    let mut remotes: Vec<GitRemote> = by_name
        .into_iter()
        .map(|(name, url)| GitRemote { name, url })
        .collect();
    remotes.sort_by_key(|remote| remote.name != "origin");
    remotes
}

impl RemotesCache {
    fn keep(&self, key: String, remotes: Remotes, now: i64) {
        let mut kept = lock(&self.kept);
        kept.retain(|_, entry| entry.expires_at > now);
        while kept.len() >= MAX_CACHE_ENTRIES {
            kept.shift_remove_index(0);
        }
        let lifetime = if remotes.is_none() {
            MISS_TTL_MS
        } else {
            HIT_TTL_MS
        };
        let entry = Kept {
            remotes,
            expires_at: now + lifetime,
        };
        kept.insert(key, entry);
    }
}

impl Worktrees {
    /// `readRemoteUrls(repoCwd)`
    pub async fn read_remote_urls(&self, repo_cwd: &str) -> Option<Vec<String>> {
        let remotes = self.read_remotes(repo_cwd).await?;
        Some(remotes.iter().map(|remote| remote.url.clone()).collect())
    }

    /// `readRemotes(repoCwd)`. Two calls at once read once.
    pub async fn read_remotes(&self, repo_cwd: &str) -> Remotes {
        if repo_cwd.is_empty() {
            return None;
        }
        let cache = self.remotes_cache();
        let key = self.platform().resolve(&[repo_cwd]);
        let reading = {
            // Held while the cache is looked at, so that no read ends in between.
            let mut in_flight = lock(&cache.in_flight);
            let now = self.now_ms();
            if let Some(entry) = lock(&cache.kept).get(&key)
                && entry.expires_at > now
            {
                return entry.remotes.clone();
            }
            let started = in_flight.entry(key.clone()).or_insert_with(|| {
                let reading = carry_project_log(self.clone().read_and_keep(key))
                    .boxed()
                    .shared();
                tokio::spawn(reading.clone());
                reading
            });
            started.clone()
        };
        reading.await
    }

    async fn read_and_keep(self, key: String) -> Remotes {
        let reading = self.git().via_git_read(GitReadPriority::User, async {
            let output = self.raw(&key, &["remote", "-v"]).await.ok()?;
            Some(Arc::from(parse_remote_output(&output)))
        });
        let remotes: Remotes = reading.await;
        let cache = self.remotes_cache();
        let mut in_flight = lock(&cache.in_flight);
        cache.keep(key.clone(), remotes.clone(), self.now_ms());
        in_flight.shift_remove(&key);
        remotes
    }

    /// `invalidateRemoteUrlsCache(repoCwd)`. Without a folder it forgets them all.
    pub fn invalidate_remote_urls_cache(&self, repo_cwd: Option<&str>) {
        let mut kept = lock(&self.remotes_cache().kept);
        match repo_cwd {
            Some(folder) => {
                kept.shift_remove(&self.platform().resolve(&[folder]));
            }
            None => kept.clear(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeWorktrees, ScriptedRemote, fake_worktrees_at_host};
    use kangentic_port_fixtures::load;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn reads_the_list_of_git_the_same() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "remote-urls") {
            let urls: Vec<String> = parse_remote_output(&case.argument::<String>(0))
                .into_iter()
                .map(|remote| remote.url)
                .collect();
            case.assert_returns(&urls);
        }
    }

    fn with_one_remote() -> (FakeWorktrees, Arc<ScriptedRemote>, Arc<AtomicBool>) {
        let is_down = Arc::new(AtomicBool::new(false));
        let down = Arc::clone(&is_down);
        let host = ScriptedRemote::answering(move |_| {
            if down.load(Ordering::SeqCst) {
                Err("no")
            } else {
                Ok("origin\thttps://example.com/a.git (fetch)\n".to_owned())
            }
        });
        (fake_worktrees_at_host(&host), host, is_down)
    }

    #[tokio::test]
    async fn keeps_an_answer_for_a_minute_and_a_failure_for_ten_seconds() {
        let (fake, host, is_down) = with_one_remote();
        let folder = fake.host_folder("repo");
        let read = || fake.worktrees.read_remote_urls(&folder);
        let url = Some(vec!["https://example.com/a.git".to_owned()]);
        assert_eq!(read().await, url);
        fake.clock.advance(59_999);
        assert_eq!(read().await, url);
        assert_eq!(host.asked().len(), 1);
        is_down.store(true, Ordering::SeqCst);
        fake.clock.advance(1);
        assert_eq!(read().await, None);
        is_down.store(false, Ordering::SeqCst);
        fake.clock.advance(9_999);
        assert_eq!(read().await, None);
        fake.clock.advance(1);
        assert_eq!(read().await, url);
        assert_eq!(host.asked().len(), 3);
        fake.worktrees.invalidate_remote_urls_cache(Some(&folder));
        assert_eq!(read().await, url);
        fake.worktrees.invalidate_remote_urls_cache(None);
        assert_eq!(read().await, url);
        assert_eq!(host.asked().len(), 5);
        assert_eq!(fake.worktrees.read_remote_urls("").await, None);
    }

    #[tokio::test]
    async fn two_at_once_read_once_and_only_so_many_are_kept() {
        let (fake, host, _) = with_one_remote();
        let folder = fake.host_folder("repo");
        let both = tokio::join!(
            fake.worktrees.read_remote_urls(&folder),
            fake.worktrees.read_remote_urls(&folder)
        );
        assert!(both.0.is_some() && both.0 == both.1);
        assert_eq!(host.asked().len(), 1);
        for number in 0..MAX_CACHE_ENTRIES {
            let other = fake.host_folder(&format!("other-{number}"));
            fake.worktrees.read_remotes(&other).await;
        }
        let asked = host.asked().len();
        fake.worktrees.read_remotes(&folder).await;
        assert_eq!(host.asked().len(), asked + 1);
    }
}

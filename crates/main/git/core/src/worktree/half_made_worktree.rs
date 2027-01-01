//! A fetch beside a worktree that git is still making. The original has none of this, and starts such a task from the
//! commit that this computer had before.
//!
//! `git worktree add` first writes a HEAD of only zeros, and the real one some milliseconds later. A fetch that looks
//! at every HEAD just then refuses what origin sent: `fatal: bad object worktrees/<name>/HEAD`. The branch stays where
//! it was, and a task would start from there without a word. The refusal says nothing about origin, so the fetch runs
//! again. Seen with git 2.51.
//!
//! For a new branch that starts on origin's, `git worktree add` also writes into the repository's settings from where the
//! branch pulls. Windows then lets nobody else open that file for a moment, and a fetch that begins just then ends with
//! `fatal: unknown error occurred while reading the configuration files`. Seen with git 2.56, once in about a thousand starts.

use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::error::GitError;
use crate::git::Git;
use crate::process::git_spawn::GitSpawnOptions;
use crate::process::spawn_with_abort::RunOutput;

/// How long to wait before each further try. The first is longer than git needs. The later ones are for a computer that
/// is busy, and for the next of many worktrees. A worktree that git never finished refuses every fetch, so there is an end.
const PAUSES: [Duration; 4] = [
    Duration::from_millis(50),
    Duration::from_millis(150),
    Duration::from_millis(500),
    Duration::from_millis(1000),
];

/// Whether git refused a fetch because of a worktree that has no commit yet, or because the settings were being written
/// for one, by what it said.
#[must_use]
pub fn met_half_made_worktree(said: &str) -> bool {
    said.contains("bad object worktrees/")
        || said.contains("unknown error occurred while reading the configuration files")
}

/// The same of a git that failed.
#[must_use]
pub fn failed_at_half_made_worktree<Said>(answer: &Result<Said, GitError>) -> bool {
    answer
        .as_ref()
        .is_err_and(|error| met_half_made_worktree(&error.to_string()))
}

/// Runs a fetch, and again while `met` says of its answer that it met such a worktree. Gives the last answer. No try
/// begins at `until` or later. When `signal` calls it off in a pause, the next fetch comes at once, and answers that it
/// was called off.
pub async fn past_half_made_worktrees<Answer, Running>(
    signal: Option<&CancellationToken>,
    until: Option<Instant>,
    met: impl Fn(&Answer) -> bool,
    mut fetch: impl FnMut() -> Running,
) -> Answer
where
    Running: Future<Output = Answer>,
{
    let mut answer = fetch().await;
    for pause in PAUSES {
        if !met(&answer) || until.is_some_and(|until| Instant::now() + pause >= until) {
            break;
        }
        tracing::info!("[FETCH] met a worktree that git is still making, so it runs again");
        let waited = tokio::time::sleep(pause);
        let is_called_off = match signal {
            Some(signal) => signal.run_until_cancelled(waited).await.is_none(),
            None => {
                waited.await;
                false
            }
        };
        answer = fetch().await;
        if is_called_off {
            break;
        }
    }
    answer
}

impl Git {
    /// [`Git::run_git_with_timeout`] for a fetch. All tries together have the time limit.
    pub(crate) async fn run_fetch(
        &self,
        cwd: &str,
        args: &[&str],
        options: GitSpawnOptions,
    ) -> Result<RunOutput, GitError> {
        let signal = options.signal.clone();
        let until = Instant::now() + options.timeout;
        let met = failed_at_half_made_worktree;
        let mut whole = Some(options.timeout);
        past_half_made_worktrees(signal.as_ref(), Some(until), met, || {
            let left = || until.saturating_duration_since(Instant::now());
            let options = GitSpawnOptions {
                timeout: whole.take().unwrap_or_else(left),
                ..options.clone()
            };
            self.run_git_with_timeout(cwd, args, options)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::fetch_throttle::{FetchFailureReason, FetchIfStaleOutcome, FetchOptions};
    use crate::process::remote_git::RemoteGitResult;
    use crate::test_support::{FakeGit, FakeRemote, Repository, fake_git, real_git};
    use std::sync::Arc;

    const REFUSAL: &str =
        "fatal: bad object worktrees/half/HEAD\nerror: origin did not send all necessary objects";

    const LOCKED_SETTINGS: &str = "warning: unable to access '.git/config': Permission denied\n\
         fatal: unknown error occurred while reading the configuration files";

    fn refusal() -> RemoteGitResult {
        refusal_with(REFUSAL)
    }

    fn refusal_with(said: &str) -> RemoteGitResult {
        RemoteGitResult {
            code: 1,
            stderr: said.to_owned(),
            ..RemoteGitResult::default()
        }
    }

    /// A git that refuses its first fetches so, and then does what it is asked.
    fn refuses(times: usize) -> (FakeGit, Arc<FakeRemote>) {
        let fake = fake_git();
        let remote = FakeRemote::answering_for(&fake.git, "");
        for _ in 0..times {
            remote.answer(refusal());
        }
        remote.answer(RemoteGitResult::default());
        (fake, remote)
    }

    #[tokio::test(start_paused = true)]
    async fn a_fetch_that_met_a_half_made_worktree_runs_again() {
        for times in [1, PAUSES.len()] {
            let (fake, remote) = refuses(times);
            let fetched = fake
                .git
                .fetch_if_stale("/p", "main", FetchOptions::default())
                .await;
            assert_eq!(fetched.outcome, FetchIfStaleOutcome::Fetched);
            assert_eq!(fetched.start_point, "origin/main");
            assert_eq!(remote.asked().len(), times + 1);
        }
        let (fake, remote) = refuses(1);
        assert!(
            !fake.git.fetch_tag_from_origin("/p", "v1", None).await,
            "no such tag"
        );
        let fetches = remote
            .asked()
            .iter()
            .filter(|line| line.starts_with("fetch"))
            .count();
        assert_eq!(fetches, 2);
        let fake = fake_git();
        let remote = FakeRemote::answering_for(&fake.git, "");
        remote.answer(RemoteGitResult::default());
        remote.answer(refusal());
        remote.answer(RemoteGitResult::default());
        fake.git.fetch_all_remotes_if_stale("/p", false).await;
        assert_eq!(remote.asked().len(), 3, "which repository, and two fetches");
    }

    #[tokio::test(start_paused = true)]
    async fn a_fetch_that_could_not_read_the_settings_runs_again() {
        let fake = fake_git();
        let remote = FakeRemote::answering_for(&fake.git, "");
        remote.answer(refusal_with(LOCKED_SETTINGS));
        remote.answer(RemoteGitResult::default());
        let fetched = fake
            .git
            .fetch_if_stale("/p", "main", FetchOptions::default())
            .await;
        assert_eq!(fetched.outcome, FetchIfStaleOutcome::Fetched);
        assert_eq!(remote.asked().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_one_that_git_never_finished() {
        let (fake, remote) = refuses(PAUSES.len() + 1);
        let fetched = fake
            .git
            .fetch_if_stale("/p", "main", FetchOptions::default())
            .await;
        assert_eq!(fetched.start_point, "main");
        assert!(matches!(
            fetched.outcome,
            FetchIfStaleOutcome::Failed {
                reason: FetchFailureReason::Other,
                ..
            }
        ));
        let asked = remote.asked();
        assert_eq!(asked.len(), PAUSES.len() + 1);
        // The limit of 15 seconds is for all of them.
        assert!(asked[0].ends_with("(15s)") && asked[4].ends_with("(13.3s)"));
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_go_on_when_it_is_called_off() {
        let (fake, remote) = refuses(1);
        let signal = CancellationToken::new();
        let options = FetchOptions {
            signal: Some(signal.clone()),
            ..FetchOptions::default()
        };
        let calls_off = async {
            tokio::time::sleep(PAUSES[0] / 2).await;
            signal.cancel();
        };
        let (fetched, ()) = tokio::join!(fake.git.fetch_if_stale("/p", "main", options), calls_off);
        assert_eq!(remote.asked().len(), 1);
        assert!(matches!(
            fetched.outcome,
            FetchIfStaleOutcome::Failed {
                reason: FetchFailureReason::Abort,
                ..
            }
        ));
    }

    /// Holds the words of the git that is installed, and that the next try works once the worktree has its commit.
    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn git_says_so_and_fetches_once_the_worktree_has_its_commit() {
        let origin = Repository::new();
        let first = origin.commit_file("first");
        let clone = origin.clone_here();
        let newest = origin.commit_file("on origin");
        let half_made = ".git/worktrees/half";
        std::fs::create_dir_all(clone.at(half_made)).unwrap();
        std::fs::create_dir_all(clone.at("half")).unwrap();
        clone.write(
            &format!("{half_made}/gitdir"),
            format!("{}/.git\n", clone.at("half")).as_bytes(),
        );
        clone.write(&format!("{half_made}/commondir"), b"../..\n");
        let head = format!("{half_made}/HEAD");
        clone.write(&head, format!("{}\n", "0".repeat(40)).as_bytes());

        let git = real_git();
        let args = ["fetch", "origin", "main"];
        let limit = GitSpawnOptions::within(Duration::from_secs(20));
        let refused = git
            .run_git_with_timeout(&clone.path(), &args, limit)
            .await
            .unwrap_err();
        assert!(met_half_made_worktree(&refused.to_string()), "{refused}");

        let folder = clone.path();
        let (fetched, ()) = tokio::join!(
            git.fetch_if_stale(&folder, "main", FetchOptions::default()),
            async {
                tokio::time::sleep(PAUSES[0]).await;
                clone.write(&head, format!("{first}\n").as_bytes());
            }
        );
        assert_eq!(fetched.outcome, FetchIfStaleOutcome::Fetched);
        assert_eq!(clone.git(&["rev-parse", "origin/main"]).trim(), newest);
    }

    /// Holds the words of the git that is installed for settings that another program has open for itself alone.
    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[cfg(windows)]
    #[tokio::test]
    async fn git_says_so_and_fetches_once_the_settings_are_free() {
        use std::os::windows::fs::OpenOptionsExt;

        let origin = Repository::new();
        origin.commit_file("first");
        let clone = origin.clone_here();
        let newest = origin.commit_file("on origin");
        let hold = || {
            let mut options = std::fs::OpenOptions::new();
            let held = options.read(true).share_mode(0);
            held.open(clone.at(".git/config")).unwrap()
        };

        let git = real_git();
        let folder = clone.path();
        let held = hold();
        let args = ["fetch", "origin", "main"];
        let limit = GitSpawnOptions::within(Duration::from_secs(20));
        let refused = git
            .run_git_with_timeout(&folder, &args, limit)
            .await
            .unwrap_err();
        assert!(met_half_made_worktree(&refused.to_string()), "{refused}");

        let (fetched, ()) = tokio::join!(
            git.fetch_if_stale(&folder, "main", FetchOptions::default()),
            async {
                tokio::time::sleep(PAUSES[0]).await;
                drop(held);
            }
        );
        assert_eq!(fetched.outcome, FetchIfStaleOutcome::Fetched);
        assert_eq!(clone.git(&["rev-parse", "origin/main"]).trim(), newest);
    }
}

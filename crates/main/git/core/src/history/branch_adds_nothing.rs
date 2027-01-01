//! `branch-adds-nothing.ts`: whether merging a branch would change nothing in its base.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

use crate::error::GitError;
use crate::git::Git;
use crate::history::base_ref::is_option_shaped_ref;
use crate::process::git_command_error::lines;

const ANSWER_CAP: usize = 256;

/// `ReadGit`: what git prints, or `None` when it refuses. An error ends the whole question.
pub type ReadGit =
    Arc<dyn Fn(Vec<String>) -> BoxFuture<'static, Result<Option<String>, GitError>> + Send + Sync>;

type Check = Shared<BoxFuture<'static, Result<bool, GitError>>>;

/// The answers so far, by the two commits, and the questions that still run.
#[derive(Default)]
pub(crate) struct AddsNothing(Mutex<Answers>);

#[derive(Default)]
struct Answers {
    by_commits: IndexMap<String, bool>,
    in_flight: HashMap<String, Check>,
}

impl AddsNothing {
    fn lock(&self) -> MutexGuard<'_, Answers> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

static OBJECT_ID: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f]{40,64}$", ""));

struct ResolvedCommits {
    base_ref: String,
    key: String,
}

async fn ask(read_git: &ReadGit, args: &[&str]) -> Result<Option<String>, GitError> {
    read_git(args.iter().map(|argument| (*argument).to_owned()).collect()).await
}

async fn resolve_commits(
    read_git: &ReadGit,
    base_branch: &str,
    tip: &str,
) -> Result<Option<ResolvedCommits>, GitError> {
    if base_branch.is_empty() || is_option_shaped_ref(base_branch) {
        return Ok(None);
    }
    for base_ref in [format!("origin/{base_branch}"), base_branch.to_owned()] {
        let commit = format!("{base_ref}^{{commit}}");
        let Some(output) = ask(read_git, &["rev-parse", &commit, tip]).await? else {
            continue;
        };
        let mut ids = lines(&output).map(js::trim);
        if let (Some(base_sha), Some(tip_sha)) = (ids.next(), ids.next())
            && OBJECT_ID.is_match(base_sha)
            && OBJECT_ID.is_match(tip_sha)
        {
            let key = format!("{base_sha}:{tip_sha}");
            return Ok(Some(ResolvedCommits { base_ref, key }));
        }
    }
    Ok(None)
}

/// The answer, and whether it holds for these two commits for good.
async fn check_content(
    read_git: &ReadGit,
    base_ref: &str,
    tip: &str,
) -> Result<(bool, bool), GitError> {
    let merge_base = ask(read_git, &["merge-base", base_ref, tip]).await?;
    let merge_base = merge_base.as_deref().map(js::trim).unwrap_or_default();
    if merge_base.is_empty() {
        return Ok((false, false));
    }
    let tree_of = |commit: &str| format!("{commit}^{{tree}}");
    let args = [
        "rev-parse",
        &tree_of(tip),
        &tree_of(base_ref),
        &tree_of(merge_base),
    ];
    let Some(trees) = ask(read_git, &args).await? else {
        return Ok((false, false));
    };
    let mut trees = lines(&trees).map(js::trim);
    let mut tree = || trees.next().unwrap_or_default();
    let (tip_tree, base_tree, fork_tree) = (tree(), tree(), tree());
    if tip_tree.is_empty() || base_tree.is_empty() {
        return Ok((false, false));
    }
    if tip_tree == base_tree || tip_tree == fork_tree {
        return Ok((true, true));
    }
    let merged = ask(read_git, &["merge-tree", "--write-tree", base_ref, tip]).await?;
    let merged_tree = merged.as_deref().and_then(|merged| lines(merged).next());
    Ok((merged_tree.map(js::trim) == Some(base_tree), true))
}

impl Git {
    /// `branchAddsNothing(readGit, baseBranch, tip)`. The original's `tip` is `HEAD` when it is not given.
    pub async fn branch_adds_nothing(
        &self,
        read_git: ReadGit,
        base_branch: &str,
        tip: &str,
    ) -> Result<bool, GitError> {
        let Some(commits) = resolve_commits(&read_git, base_branch, tip).await? else {
            return Ok(false);
        };
        let check = {
            let mut answers = self.adds_nothing().lock();
            if let Some(known) = answers.by_commits.get(&commits.key) {
                return Ok(*known);
            }
            if let Some(running) = answers.in_flight.get(&commits.key) {
                running.clone()
            } else {
                let key = commits.key.clone();
                let check = self
                    .clone()
                    .check_and_remember(read_git, commits, tip.to_owned())
                    .boxed()
                    .shared();
                answers.in_flight.insert(key, check.clone());
                // So that it ends, and is forgotten, when nobody waits for it any more.
                tokio::spawn(check.clone());
                check
            }
        };
        check.await
    }

    async fn check_and_remember(
        self,
        read_git: ReadGit,
        commits: ResolvedCommits,
        tip: String,
    ) -> Result<bool, GitError> {
        let result = check_content(&read_git, &commits.base_ref, &tip).await;
        let mut answers = self.adds_nothing().lock();
        answers.in_flight.remove(&commits.key);
        let (answer, is_final) = result?;
        if is_final {
            if answers.by_commits.len() >= ANSWER_CAP {
                answers.by_commits.shift_remove_index(0);
            }
            answers.by_commits.insert(commits.key, answer);
        }
        Ok(answer)
    }
}

/// Recordings of what it asks and answers, and the cases of `tests/unit/branch-adds-nothing.test.ts` about
/// what it remembers.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::fake_git;
    use kangentic_port_fixtures::load;
    use serde_json::json;
    use std::collections::BTreeMap;
    use tokio::sync::watch;

    type Asked = Arc<Mutex<Vec<String>>>;

    /// Answers a command by its words, and notes it.
    fn reader(answers: BTreeMap<String, String>) -> (ReadGit, Asked) {
        let asked = Asked::default();
        let notes = Arc::clone(&asked);
        let read: ReadGit = Arc::new(move |args| {
            let line = args.join(" ");
            let answer = answers.get(&line).cloned();
            notes.lock().unwrap().push(line);
            Box::pin(async move { Ok(answer) })
        });
        (read, asked)
    }

    fn script(base: &str, tip: &str, trees: &str) -> BTreeMap<String, String> {
        [
            (
                "rev-parse origin/main^{commit} HEAD",
                format!("{base}\n{tip}\n"),
            ),
            ("merge-base origin/main HEAD", "fork\n".to_owned()),
            (
                "rev-parse HEAD^{tree} origin/main^{tree} fork^{tree}",
                trees.to_owned(),
            ),
        ]
        .map(|(line, answer)| (line.to_owned(), answer))
        .into()
    }

    #[tokio::test]
    async fn asks_and_answers_the_same() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "branch-adds-nothing") {
            let (read, asked) = reader(case.argument(0));
            let base: String = case.argument(1);
            let git = fake_git().git;
            let answer = git.branch_adds_nothing(read, &base, "HEAD").await.unwrap();
            let asked = asked.lock().unwrap().clone();
            case.assert_returns(&json!({ "answer": answer, "asked": asked }));
        }
    }

    #[tokio::test]
    async fn remembers_only_what_holds_for_good() {
        let (base, tip) = ("3".repeat(40), "4".repeat(40));
        for (trees, asks_again) in [("a\na\nb\n", 1), ("a\nb\nc\n", 1), ("\n", 3)] {
            let git = fake_git().git;
            let (read, asked) = reader(script(&base, &tip, trees));
            let first = git.branch_adds_nothing(read.clone(), "main", "HEAD").await;
            let before = asked.lock().unwrap().len();
            let second = git.branch_adds_nothing(read, "main", "HEAD").await;
            assert_eq!(first.unwrap(), second.unwrap());
            assert_eq!(
                asked.lock().unwrap().len() - before,
                asks_again,
                "{trees:?}"
            );
        }
    }

    #[tokio::test]
    async fn forgets_the_oldest_of_too_many() {
        let git = fake_git().git;
        let ask = async |index: usize| {
            let (base, tip) = (format!("{index:040x}"), format!("{:040x}", index + 100_000));
            let (read, asked) = reader(script(&base, &tip, "a\na\na\n"));
            assert!(git.branch_adds_nothing(read, "main", "HEAD").await.unwrap());
            asked.lock().unwrap().len()
        };
        for index in 0..=ANSWER_CAP {
            assert_eq!(ask(index).await, 3);
        }
        assert_eq!(ask(ANSWER_CAP).await, 1);
        assert_eq!(ask(0).await, 3);
    }

    #[tokio::test]
    async fn shares_a_question_that_runs() {
        let git = fake_git().git;
        let (open, gate) = watch::channel(false);
        let (answers, asked) = reader(script(&"7".repeat(40), &"8".repeat(40), "a\na\na\n"));
        let read: ReadGit = Arc::new(move |args| {
            let (answer, mut gate) = (answers(args.clone()), gate.clone());
            Box::pin(async move {
                if args[0] == "merge-base" {
                    gate.wait_for(|open| *open).await.unwrap();
                }
                answer.await
            })
        });
        let (first, second, ()) = tokio::join!(
            git.branch_adds_nothing(read.clone(), "main", "HEAD"),
            git.branch_adds_nothing(read, "main", "HEAD"),
            async {
                tokio::task::yield_now().await;
                open.send(true).unwrap();
            },
        );
        assert!(first.unwrap() && second.unwrap());
        let merge_bases = asked
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with("merge-base"))
            .count();
        assert_eq!(merge_bases, 1);
        assert!(git.adds_nothing().lock().in_flight.is_empty());
    }

    #[tokio::test]
    async fn ends_a_question_nobody_waits_for() {
        let git = fake_git().git;
        let (open, gate) = watch::channel(false);
        let (answers, asked) = reader(script(&"5".repeat(40), &"6".repeat(40), "a\na\na\n"));
        let read: ReadGit = Arc::new(move |args| {
            let (answer, mut gate) = (answers(args.clone()), gate.clone());
            Box::pin(async move {
                if args[0] == "merge-base" {
                    gate.wait_for(|open| *open).await.unwrap();
                }
                answer.await
            })
        });
        let dropped = tokio::time::timeout(
            std::time::Duration::ZERO,
            git.branch_adds_nothing(read.clone(), "main", "HEAD"),
        );
        assert!(dropped.await.is_err());
        open.send(true).unwrap();
        while !git.adds_nothing().lock().in_flight.is_empty() {
            tokio::task::yield_now().await;
        }
        let before = asked.lock().unwrap().len();
        assert!(git.branch_adds_nothing(read, "main", "HEAD").await.unwrap());
        // Only which commits they are, because the answer is known.
        assert_eq!(asked.lock().unwrap().len() - before, 1);
    }
}

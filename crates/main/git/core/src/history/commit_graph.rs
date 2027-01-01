//! `commit-graph.ts`: the commits of a branch and the base it left, newest first.

use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use kangentic_shared_types::{GitCommitGraphCommit, GitCommitGraphInput, GitCommitGraphResult};

use crate::git::Git;
use crate::process::git_client::GitClient;
use crate::process::git_command_error::lines;

const COMMIT_FORMAT: &str = "%H%x1f%h%x1f%P%x1f%an%x1f%aI%x1f%s";
const DEFAULT_MAX_COMMITS: f64 = 200.0;
const DEFAULT_BASE_CONTEXT_COUNT: f64 = 5.0;

/// Between the fields of a commit.
const SEPARATOR: char = '\u{1F}';

/// The fields of each commit `git log` printed. The last field keeps every separator that is in it.
pub(crate) fn log_records<const FIELDS: usize>(
    stdout: &str,
) -> impl Iterator<Item = [&str; FIELDS]> {
    lines(stdout)
        .filter(|line| !js::trim(line).is_empty())
        .filter_map(|line| {
            let mut fields = line.splitn(FIELDS, SEPARATOR);
            let record: [&str; FIELDS] = std::array::from_fn(|_| fields.next().unwrap_or_default());
            record
                .first()
                .is_some_and(|hash| !hash.is_empty())
                .then_some(record)
        })
}

/// `parseCommitGraphLog(stdout)`
#[must_use]
pub fn parse_commit_graph_log(stdout: &str) -> Vec<GitCommitGraphCommit> {
    log_records(stdout)
        .map(
            |[
                hash,
                short_hash,
                parents,
                author_name,
                author_timestamp,
                subject,
            ]| {
                let parents = js::trim(parents);
                GitCommitGraphCommit {
                    hash: hash.to_owned(),
                    short_hash: short_hash.to_owned(),
                    parents: if parents.is_empty() {
                        Vec::new()
                    } else {
                        parents.split(' ').map(str::to_owned).collect()
                    },
                    author_name: author_name.to_owned(),
                    author_timestamp: author_timestamp.to_owned(),
                    subject: subject.to_owned(),
                    web_url: None,
                }
            },
        )
        .collect()
}

/// Where the branch left its base.
struct ForkPoint {
    base_ref: String,
    base_hash: String,
    merge_base_hash: String,
}

/// As in the original, a ref whose merge base is found and whose own commit is not counts as no base.
async fn find_fork_point(client: &GitClient, base_branch: &str) -> Option<ForkPoint> {
    for base_ref in [format!("origin/{base_branch}"), base_branch.to_owned()] {
        let Ok(merge_base) = client.raw(&["merge-base", &base_ref, "HEAD"]).await else {
            continue;
        };
        let Ok(base) = client.raw(&["rev-parse", &base_ref]).await else {
            continue;
        };
        return Some(ForkPoint {
            base_hash: js::trim(&base).to_owned(),
            merge_base_hash: js::trim(&merge_base).to_owned(),
            base_ref,
        });
    }
    None
}

impl Git {
    /// `getCommitGraph(input)`. No commits when git cannot tell.
    pub async fn get_commit_graph(&self, input: &GitCommitGraphInput) -> GitCommitGraphResult {
        let folder = input.worktree_path.as_ref().unwrap_or(&input.project_path);
        let max_commits = input.max_commits.map_or(DEFAULT_MAX_COMMITS, Number::get);
        let context = input
            .base_context_count
            .map_or(DEFAULT_BASE_CONTEXT_COUNT, Number::get);
        let mut result = GitCommitGraphResult {
            commits: Vec::new(),
            tip_hash: None,
            base_hash: None,
            merge_base_hash: None,
            current_branch: None,
            truncated: false,
            web_provider_name: None,
        };
        let Ok(client) = self.git_at(folder).await else {
            return result;
        };
        let head = self.read_worktree_head_unqueued(folder).await;
        result.current_branch = head.branch;
        result.tip_hash = head.sha;
        let fork = find_fork_point(&client, &input.base_branch).await;

        let max_count = format!("--max-count={}", Number::new(max_commits + 1.0));
        let format = format!("--format={COMMIT_FORMAT}");
        let mut args = vec!["log", "--topo-order", &max_count, &format, "HEAD"];
        let head_only = args.len();
        args.extend(fork.as_ref().map(|fork| fork.base_ref.as_str()));
        let whole_base = args.len();
        let before_the_fork = fork
            .as_ref()
            .filter(|fork| !fork.merge_base_hash.is_empty() && context > 0.0)
            .map(|fork| format!("{}~{}", fork.merge_base_hash, Number::new(context)));
        if let Some(before_the_fork) = &before_the_fork {
            args.extend(["--not", before_the_fork]);
        }
        // The narrowest range first. A short history has no commit that far before the fork.
        let mut log = None;
        for length in [args.len(), whole_base, head_only] {
            log = client.raw(&args[..length]).await.ok();
            if log.is_some() {
                break;
            }
        }
        let Some(log) = log else {
            return result;
        };
        result.commits = parse_commit_graph_log(&log);
        let found = result.commits.len() as f64;
        result.truncated = found > max_commits;
        if result.truncated {
            // `slice(0, maxCommits)`, where a negative end counts from the last.
            let end = if max_commits < 0.0 {
                found + max_commits.trunc()
            } else {
                max_commits
            };
            result.commits.truncate(end as usize);
        }
        if let Some(fork) = fork {
            result.base_hash = Some(fork.base_hash);
            result.merge_base_hash = Some(fork.merge_base_hash);
        }
        result
    }
}

/// The cases of `tests/unit/commit-graph-reader.test.ts`, and of the parser's own test.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Repository, fake_git, printed, real_git};
    use kangentic_agent_common::utility_process::off_main_exec::ExecError;

    /// The cases of `tests/unit/commit-graph-parse.test.ts`. The recorder cannot load this original, whose queue
    /// library asks for a module of Node.
    #[test]
    fn reads_what_log_prints() {
        let commit =
            |hash: &str, short_hash: &str, parents: &[&str], subject: &str| GitCommitGraphCommit {
                hash: hash.to_owned(),
                short_hash: short_hash.to_owned(),
                parents: parents.iter().map(|parent| (*parent).to_owned()).collect(),
                author_name: "Ada Lovelace".to_owned(),
                author_timestamp: "2026-07-03T12:00:00-04:00".to_owned(),
                subject: subject.to_owned(),
                web_url: None,
            };
        let line = |hash: &str, short_hash: &str, parents: &str, subject: &str| {
            let written = "Ada Lovelace\u{1F}2026-07-03T12:00:00-04:00";
            format!("{hash}\u{1F}{short_hash}\u{1F}{parents}\u{1F}{written}\u{1F}{subject}")
        };
        for (parents, expected) in [
            ("b", vec!["b"]),
            ("p1 p2 p3", vec!["p1", "p2", "p3"]),
            ("", vec![]),
        ] {
            assert_eq!(
                parse_commit_graph_log(&line("a", "aa", parents, "feat: graph")),
                [commit("a", "aa", &expected, "feat: graph")]
            );
        }
        for nothing in ["", "\n  \n"] {
            assert_eq!(parse_commit_graph_log(nothing), []);
        }
        let (second, first) = (
            line("c2", "c2", "c1", "second"),
            line("c1", "c1", "", "first"),
        );
        for end in ["\n", "\r\n"] {
            assert_eq!(
                parse_commit_graph_log(&format!("{second}{end}{first}{end}")),
                [
                    commit("c2", "c2", &["c1"], "second"),
                    commit("c1", "c1", &[], "first")
                ]
            );
        }
        let subject = "weird\u{1F}subject";
        assert_eq!(
            parse_commit_graph_log(&line("h", "hh", "", subject)),
            [commit("h", "hh", &[], subject)]
        );
    }

    fn input(folder: &str) -> GitCommitGraphInput {
        GitCommitGraphInput {
            worktree_path: Some(folder.to_owned()),
            project_path: "/no/such/project".to_owned(),
            base_branch: "main".to_owned(),
            max_commits: None,
            base_context_count: None,
        }
    }

    /// What a case answers after the read of HEAD, how it asks for commits, and the base it reports.
    type Case<'a> = (
        &'a [Option<&'a str>],
        Option<f64>,
        &'a [&'a str],
        Option<&'a str>,
    );

    #[tokio::test]
    async fn asks_for_less_until_git_answers() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let commit = Some("c1\u{1F}c1\u{1F}\u{1F}Dev\u{1F}t\u{1F}s");
        let (fork, base) = (Some("fork\n"), Some("base\n"));
        let cases: &[Case] = &[
            (
                &[fork, base, commit],
                None,
                &["HEAD origin/main --not fork~5"],
                Some("base"),
            ),
            (
                &[fork, base, commit],
                Some(3.0),
                &["HEAD origin/main --not fork~3"],
                Some("base"),
            ),
            (
                &[fork, base, commit],
                Some(0.0),
                &["HEAD origin/main"],
                Some("base"),
            ),
            (
                &[None, fork, base, commit],
                None,
                &["HEAD main --not fork~5"],
                Some("base"),
            ),
            // The branch here counts with a fork point of its own.
            (
                &[Some("other"), None, fork, base, commit],
                None,
                &["HEAD main --not fork~5"],
                Some("base"),
            ),
            // A base with a fork point and no commit of its own is no base.
            (&[fork, None, None, commit], None, &["HEAD"], None),
            (
                &[fork, base, None, commit],
                None,
                &["HEAD origin/main --not fork~5", "HEAD origin/main"],
                Some("base"),
            ),
            (
                &[fork, base, None, None, commit],
                None,
                &["HEAD origin/main --not fork~5", "HEAD origin/main", "HEAD"],
                Some("base"),
            ),
        ];
        for (answers, context, ranges, base_hash) in cases {
            let fake = fake_git();
            for answer in [Some("tip\ntask\n")].iter().chain(*answers) {
                let refused = || Err(ExecError::Other("fatal: bad revision".to_owned()));
                fake.answer(answer.map_or_else(refused, printed));
            }
            let input = GitCommitGraphInput {
                base_context_count: context.map(Number::new),
                ..input(folder)
            };
            let graph = fake.git.get_commit_graph(&input).await;
            assert_eq!(graph.commits.len(), 1);
            assert_eq!(graph.base_hash.as_deref(), *base_hash);
            assert_eq!(graph.merge_base_hash.as_deref(), base_hash.map(|_| "fork"));
            assert_eq!(graph.tip_hash.as_deref(), Some("tip"));
            assert_eq!(graph.current_branch.as_deref(), Some("task"));
            let start = format!("git log --topo-order --max-count=201 --format={COMMIT_FORMAT} ");
            let lines = fake.lines();
            let asked: Vec<&str> = lines
                .iter()
                .filter_map(|line| line.strip_prefix(&start))
                .collect();
            assert_eq!(asked, *ranges);
        }
    }

    #[tokio::test]
    async fn keeps_what_it_knows_when_log_never_works() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let fake = fake_git();
        for answer in ["tip\ntask", "fork", "base"] {
            fake.answer(printed(answer));
        }
        let graph = fake.git.get_commit_graph(&input(folder)).await;
        assert_eq!(graph.tip_hash.as_deref(), Some("tip"));
        assert_eq!(graph.current_branch.as_deref(), Some("task"));
        assert!(
            graph.commits.is_empty()
                && graph.base_hash.is_none()
                && graph.merge_base_hash.is_none()
        );

        let missing = fake.git.get_commit_graph(&input("/no/such")).await;
        assert!(
            missing.tip_hash.is_none() && missing.current_branch.is_none() && !missing.truncated
        );
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn cuts_a_long_history_short() {
        let repository = Repository::new();
        let fork = repository.commit_file("base");
        repository.git(&["checkout", "-q", "-b", "task"]);
        for subject in ["one", "two", "three"] {
            repository.commit_file(subject);
        }
        let git = real_git();
        for (limit, subjects, truncated) in [
            (2.0, vec!["three", "two"], true),
            (4.0, vec!["three", "two", "one", "base"], false),
            // Git gives none for a count of 0, and all for -1.
            (-1.0, vec![], true),
            (-2.0, vec!["three", "two"], true),
        ] {
            let input = GitCommitGraphInput {
                max_commits: Some(Number::new(limit)),
                ..input(&repository.path())
            };
            let graph = git.get_commit_graph(&input).await;
            let found: Vec<&str> = graph
                .commits
                .iter()
                .map(|commit| commit.subject.as_str())
                .collect();
            assert_eq!((found, graph.truncated), (subjects, truncated));
            assert_eq!(graph.merge_base_hash.as_ref(), Some(&fork));
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn keeps_letters_of_any_alphabet() {
        let repository = Repository::new();
        repository.git(&["config", "user.name", "Zoë 山田"]);
        repository.commit_file("it's größer 日本");
        let graph = real_git()
            .get_commit_graph(&input(&repository.path()))
            .await;
        let commit = &graph.commits[0];
        assert_eq!(
            (commit.author_name.as_str(), commit.subject.as_str()),
            ("Zoë 山田", "it's größer 日本")
        );
    }
}

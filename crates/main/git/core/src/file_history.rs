//! `file-history.ts`: the commits that changed one file, also under an older name.

use kangentic_shared_types::Number;
use kangentic_shared_types::{GitFileHistoryCommit, GitFileHistoryInput, GitFileHistoryResult};

use crate::commit_graph::log_records;
use crate::git::Git;

const FILE_HISTORY_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%aI%x1f%s";
const DEFAULT_MAX_COMMITS: f64 = 100.0;

/// `parseFileHistoryLog(stdout)`
#[must_use]
pub fn parse_file_history_log(stdout: &str) -> Vec<GitFileHistoryCommit> {
    log_records(stdout)
        .map(
            |[hash, short_hash, author_name, author_timestamp, subject]| GitFileHistoryCommit {
                hash: hash.to_owned(),
                short_hash: short_hash.to_owned(),
                author_name: author_name.to_owned(),
                author_timestamp: author_timestamp.to_owned(),
                subject: subject.to_owned(),
            },
        )
        .collect()
}

impl Git {
    /// `getFileHistory(input)`. No commits when git cannot tell.
    pub async fn get_file_history(&self, input: &GitFileHistoryInput) -> GitFileHistoryResult {
        let folder = input.worktree_path.as_ref().unwrap_or(&input.project_path);
        let max_commits = input
            .max_commits
            .unwrap_or(Number::new(DEFAULT_MAX_COMMITS));
        let max_count = format!("--max-count={max_commits}");
        let format = format!("--format={FILE_HISTORY_FORMAT}");
        let read = async {
            let client = self.git_at(folder).await.ok()?;
            let args = [
                "log",
                "--follow",
                &max_count,
                &format,
                "--",
                &input.file_path,
            ];
            client.raw(&args).await.ok()
        };
        GitFileHistoryResult {
            commits: parse_file_history_log(&read.await.unwrap_or_default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Repository, real_git};
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_what_log_prints() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "file-history") {
            case.assert_returns(&parse_file_history_log(&case.argument::<String>(0)));
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn follows_a_real_file_through_a_rename() {
        let repository = Repository::new();
        repository.write("old.txt", b"one\ntwo\nthree\n");
        repository.commit("add it");
        repository.commit_file("something else");
        repository.git(&["mv", "old.txt", "new.txt"]);
        repository.commit("rename it");
        let git = real_git();
        let subjects = async |file: &str, max_commits: Option<f64>| -> Vec<String> {
            let input = GitFileHistoryInput {
                worktree_path: Some(repository.path()),
                project_path: "/no/such/project".to_owned(),
                file_path: file.to_owned(),
                max_commits: max_commits.map(Number::new),
            };
            let history = git.get_file_history(&input).await;
            history
                .commits
                .into_iter()
                .map(|commit| commit.subject)
                .collect()
        };
        assert_eq!(subjects("new.txt", None).await, ["rename it", "add it"]);
        assert_eq!(subjects("new.txt", Some(1.0)).await, ["rename it"]);
        assert!(subjects("none.txt", None).await.is_empty());
        // Git fails where there is no repository.
        std::fs::remove_dir_all(repository.at(".git")).unwrap();
        assert!(subjects("new.txt", None).await.is_empty());
    }
}

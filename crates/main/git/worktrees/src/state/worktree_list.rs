//! `worktree-list.ts`: every worktree of every project, and how far each is from what it is based on.
//!
//! A project on another computer is listed there, and its paths are the ones over there. What is here is only
//! an empty stand-in, so it goes in a field of its own (`.claude/rules/mcp-tool-host-values.md`).

use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_db_repositories::{ProjectRepository, RepositoryError};
use kangentic_git_core::process::git_client::GitClient;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Project, ProjectRemote, ProjectWorktrees, ValueLocation, WorktreeRecord,
};

use crate::state::worktree_porcelain::parse_worktree_porcelain;
use crate::worktrees::Worktrees;

/// `WORKTREE_READ_CONCURRENCY`: how many worktrees of a project are read at once.
pub const WORKTREE_READ_CONCURRENCY: usize = 4;

/// The part of `AgentPaths` (`src/main/remote/host-paths.ts`) this needs: how a project's paths are named where
/// its agents work.
pub trait AgentPaths: Send + Sync {
    /// `location`
    fn location(&self) -> ValueLocation;
    /// `shellFolder`: the project's folder on this computer.
    fn shell_folder(&self) -> &str;
    /// `projectFolder`: its folder where the agents work.
    fn project_folder(&self) -> &str;
    /// `isHostPath(candidate)`
    fn is_host_path(&self, candidate: &str) -> bool;
    /// `fromAgent(agentPath)`
    fn local_of_agent(&self, agent_path: &str) -> String;
}

/// `agentPathsForProject({ path, remote })`
pub type AgentPathsForProject<'a> =
    &'a (dyn Fn(&str, Option<&ProjectRemote>) -> Box<dyn AgentPaths> + Send + Sync);

/// `WorktreeBaseRefInput`: which worktree a base is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeBaseRefInput {
    /// The project's id.
    pub project_id: String,
    /// Its folder on this computer.
    pub project_path: String,
    /// The worktree's folder on this computer.
    pub worktree_path: String,
    /// What is checked out there.
    pub branch: Option<String>,
    /// The project's own folder.
    pub is_main_checkout: bool,
}

/// `resolveBaseRef(input)`: the branch a worktree is based on. One that cannot tell answers `None`.
pub type ResolveBaseRef<'a> = &'a (dyn Fn(&WorktreeBaseRefInput) -> Option<String> + Send + Sync);

struct ParsedWorktree {
    path: String,
    branch: Option<String>,
    is_main_checkout: bool,
}

struct MappedWorktree {
    parsed: ParsedWorktree,
    /// Where git runs for it. `None` when that is nowhere under the project.
    git_directory: Option<String>,
    local_path: Option<String>,
}

/// The projects to list: this one, or each a person can pick.
///
/// # Errors
/// When the database cannot be read.
pub fn projects_to_list(
    repository: &ProjectRepository<'_>,
    project_id: Option<&str>,
) -> Result<Vec<Project>, RepositoryError> {
    match project_id.filter(|id| !id.is_empty()) {
        Some(id) => Ok(repository.get_by_id(id)?.into_iter().collect()),
        None => repository.list(),
    }
}

/// `isHostMainCheckout(entryPath, index, entries, paths)`: git lists it first, unless one has the very name.
fn mark_main_checkout_of_host(parsed: &mut [ParsedWorktree], project_folder: &str) {
    let is_named = parsed.iter().any(|entry| entry.path == project_folder);
    for (index, entry) in parsed.iter_mut().enumerate() {
        entry.is_main_checkout = if is_named {
            entry.path == project_folder
        } else {
            index == 0
        };
    }
}

/// `mapToThisComputer(parsed, project, paths)`
fn map_to_this_computer(
    parsed: Vec<ParsedWorktree>,
    project: &Project,
    paths: Box<dyn AgentPaths>,
    paths_for: AgentPathsForProject<'_>,
) -> Vec<MappedWorktree> {
    let Some(remote) = project.remote.as_ref().and_then(Option::as_ref) else {
        let here = |parsed: ParsedWorktree| MappedWorktree {
            git_directory: Some(parsed.path.clone()),
            local_path: None,
            parsed,
        };
        return parsed.into_iter().map(here).collect();
    };
    // Git over there resolves links, so it can spell the project's folder in another way than the project does.
    let main = parsed.iter().find(|entry| entry.is_main_checkout);
    let paths = match main {
        Some(main) if main.path != remote.path => {
            let as_git_says = ProjectRemote {
                path: main.path.clone(),
                ..remote.clone()
            };
            paths_for(&project.path, Some(&as_git_says))
        }
        _ => paths,
    };
    let map = |parsed: ParsedWorktree| {
        let local_path = paths
            .is_host_path(&parsed.path)
            .then(|| paths.local_of_agent(&parsed.path));
        MappedWorktree {
            git_directory: local_path.clone(),
            local_path,
            parsed,
        }
    };
    parsed.into_iter().map(map).collect()
}

/// `countLeftRight(git, ref)`: how many commits it is behind, and ahead.
async fn count_left_right(git: &GitClient, reference: &str) -> Option<(f64, f64)> {
    let range = format!("{reference}...HEAD");
    let counts = git
        .raw(&["rev-list", "--left-right", "--count", &range])
        .await
        .ok()?;
    let mut counts = counts.split(js::is_space).filter(|count| !count.is_empty());
    let behind = js::parse_int(counts.next()?)?;
    let ahead = js::parse_int(counts.next()?)?;
    Some((behind, ahead))
}

impl Worktrees {
    /// `enumerateWorktrees(options)`, for the projects of [`projects_to_list`].
    pub async fn enumerate_worktrees(
        &self,
        projects: &[Project],
        paths_for: AgentPathsForProject<'_>,
        resolve_base_ref: Option<ResolveBaseRef<'_>>,
    ) -> Vec<ProjectWorktrees> {
        let mut results = Vec::new();
        for project in projects {
            let paths = paths_for(
                &project.path,
                project.remote.as_ref().and_then(Option::as_ref),
            );
            let location = paths.location();
            let shell_folder = paths.shell_folder().to_owned();
            let mut listed = ProjectWorktrees {
                project_id: project.id.clone(),
                project_name: project.name.clone(),
                project_path: paths.project_folder().to_owned(),
                location,
                shell_folder: (location == ValueLocation::Host).then(|| shell_folder.clone()),
                worktrees: Vec::new(),
                error: None,
            };
            if self.exists(&project.path).await {
                match self.parse_worktree_list(&project.path, &*paths).await {
                    Ok(parsed) => {
                        let mapped = map_to_this_computer(parsed, project, paths, paths_for);
                        let records =
                            map_with_concurrency(mapped, WORKTREE_READ_CONCURRENCY, |entry, _| {
                                let base = WorktreeBaseRefInput {
                                    project_id: project.id.clone(),
                                    project_path: shell_folder.clone(),
                                    worktree_path: entry.git_directory.clone().unwrap_or_default(),
                                    branch: entry.parsed.branch.clone(),
                                    is_main_checkout: entry.parsed.is_main_checkout,
                                };
                                let record =
                                    self.build_record(entry, location, base, resolve_base_ref);
                                async move { Ok::<_, std::convert::Infallible>(record.await) }
                            })
                            .await;
                        listed.worktrees = match records {
                            Ok(records) => records,
                            Err(never) => match never {},
                        };
                    }
                    Err(error) => listed.error = Some(error),
                }
            }
            results.push(listed);
        }
        results
    }

    /// `parseWorktreeList(projectPath, paths)`. Only another computer that cannot answer is an error.
    async fn parse_worktree_list(
        &self,
        project_path: &str,
        paths: &dyn AgentPaths,
    ) -> Result<Vec<ParsedWorktree>, String> {
        let is_on_host = paths.location() == ValueLocation::Host;
        let output = match self
            .raw(project_path, &["worktree", "list", "--porcelain"])
            .await
        {
            Ok(output) => output,
            Err(error) if is_on_host => {
                return Err(format!(
                    "The host could not list this project's worktrees: {error}"
                ));
            }
            Err(_) => return Ok(Vec::new()),
        };
        let platform = self.platform();
        let parse = |entry: crate::state::worktree_porcelain::PorcelainWorktree| ParsedWorktree {
            is_main_checkout: is_same_path(&entry.path, project_path, platform),
            path: entry.path,
            branch: entry.branch,
        };
        let mut parsed: Vec<_> = parse_worktree_porcelain(&output)
            .into_iter()
            .map(parse)
            .collect();
        if is_on_host {
            mark_main_checkout_of_host(&mut parsed, paths.project_folder());
        }
        Ok(parsed)
    }

    /// `buildRecord(entry, projectId, paths, resolveBaseRef)`. What cannot be read stays at its default.
    async fn build_record(
        &self,
        entry: MappedWorktree,
        location: ValueLocation,
        base: WorktreeBaseRefInput,
        resolve_base_ref: Option<ResolveBaseRef<'_>>,
    ) -> WorktreeRecord {
        let mut record = WorktreeRecord {
            path: entry.parsed.path,
            location,
            local_path: entry.local_path.filter(|path| !path.is_empty()),
            branch: entry.parsed.branch,
            base_ref: None,
            dirty: false,
            commits_ahead: None,
            commits_behind: None,
            last_commit_ts: None,
            is_main_checkout: entry.parsed.is_main_checkout,
        };
        let Some(git_directory) = entry.git_directory else {
            return record;
        };
        let Ok(git) = self.git().git_at(&git_directory).await else {
            return record;
        };
        record.dirty = git
            .status()
            .await
            .is_ok_and(|status| !status.files.is_empty());
        let last_commit = git
            .raw(&["log", "-1", "--format=%cI"])
            .await
            .unwrap_or_default();
        record.last_commit_ts =
            Some(js::trim(&last_commit).to_owned()).filter(|time| !time.is_empty());

        let base_branch = resolve_base_ref
            .and_then(|resolve| resolve(&base))
            .filter(|branch| !branch.is_empty());
        let mut counts = None;
        if let Some(base_branch) = base_branch {
            for candidate in [format!("origin/{base_branch}"), base_branch.clone()] {
                counts = count_left_right(&git, &candidate).await;
                if counts.is_some() {
                    record.base_ref = Some(base_branch);
                    break;
                }
            }
        }
        if counts.is_none() {
            let upstream = git.raw(&["rev-parse", "--abbrev-ref", "@{upstream}"]).await;
            let upstream = upstream.unwrap_or_default();
            let upstream = js::trim(&upstream);
            if !upstream.is_empty() {
                counts = count_left_right(&git, upstream).await;
            }
        }
        if let Some((behind, ahead)) = counts {
            record.commits_behind = Some(behind.into());
            record.commits_ahead = Some(ahead.into());
        }
        record
    }
}

/// The cases of `tests/unit/git-worktree-list.test.ts`, and the ones of `remote-host-git.test.ts` that are this
/// file's.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeWorktrees, Said, ScriptedRemote, fake_worktrees_at_host};
    use kangentic_database::{SystemStamps, global_in_memory};
    use kangentic_db_repositories::{DevPortListeners, FailureLog, ProjectRoots, SoftAccess};
    use std::sync::{Arc, Mutex};

    struct Here(String);

    impl AgentPaths for Here {
        fn location(&self) -> ValueLocation {
            ValueLocation::Local
        }
        fn shell_folder(&self) -> &str {
            &self.0
        }
        fn project_folder(&self) -> &str {
            &self.0
        }
        fn is_host_path(&self, _candidate: &str) -> bool {
            false
        }
        fn local_of_agent(&self, agent_path: &str) -> String {
            agent_path.to_owned()
        }
    }

    struct There {
        shell: String,
        host: String,
    }

    impl AgentPaths for There {
        fn location(&self) -> ValueLocation {
            ValueLocation::Host
        }
        fn shell_folder(&self) -> &str {
            &self.shell
        }
        fn project_folder(&self) -> &str {
            &self.host
        }
        fn is_host_path(&self, candidate: &str) -> bool {
            candidate.starts_with(&self.host)
        }
        fn local_of_agent(&self, agent_path: &str) -> String {
            agent_path.replacen(&self.host, &self.shell, 1)
        }
    }

    fn paths_for(path: &str, remote: Option<&ProjectRemote>) -> Box<dyn AgentPaths> {
        match remote {
            None => Box::new(Here(path.to_owned())),
            Some(remote) => Box::new(There {
                shell: path.to_owned(),
                host: remote.path.clone(),
            }),
        }
    }

    struct Fixture {
        fake: FakeWorktrees,
        remote: Arc<ScriptedRemote>,
        project: Project,
    }

    impl Fixture {
        /// A project with a worktree, whose git answers `rev-list` and `rev-parse` as told. `on_host` is its
        /// folder on another computer.
        fn new(
            on_host: Option<&str>,
            listed: &'static [&'static str],
            answer: impl Fn(&str) -> Said + Send + Sync + 'static,
        ) -> Self {
            let folder = Arc::new(Mutex::new(String::new()));
            let known = Arc::clone(&folder);
            let remote = ScriptedRemote::playing(move |line| {
                if line.contains("worktree list") {
                    let folder = known.lock().unwrap().clone();
                    let entry = |(index, path): (usize, &&str)| {
                        let path = path.replace("HERE", &folder);
                        format!(
                            "worktree {path}\nHEAD {}\nbranch refs/heads/branch-{index}\n\n",
                            "1".repeat(40)
                        )
                    };
                    return Said::Prints(listed.iter().enumerate().map(entry).collect());
                }
                if line.contains("log -1") {
                    return Said::Prints("2026-09-01T00:00:00Z\n".to_owned());
                }
                if line.contains("status") {
                    return Said::Prints(String::new());
                }
                answer(line)
            });
            let fake = fake_worktrees_at_host(&remote);
            let path = fake.host_folder("repo");
            fake.host_folder("repo/task");
            path.clone_into(&mut folder.lock().unwrap());
            let mut project = serde_json::json!({
                "id": "p1", "name": "Project", "path": path, "github_url": null, "default_agent": "claude",
                "default_model": null, "default_effort": null, "group_id": null, "position": 0,
                "last_opened": "", "created_at": ""
            });
            if let Some(path) = on_host {
                project["remote"] = serde_json::json!({ "hostId": "h1", "path": path });
            }
            Self {
                fake,
                remote,
                project: serde_json::from_value(project).unwrap(),
            }
        }

        async fn list(&self, resolve: Option<ResolveBaseRef<'_>>) -> ProjectWorktrees {
            let projects = std::slice::from_ref(&self.project);
            let mut listed = self
                .fake
                .worktrees
                .enumerate_worktrees(projects, &paths_for, resolve)
                .await;
            assert_eq!(listed.len(), 1);
            listed.remove(0)
        }

        /// What the counts of the second worktree are measured against, and the counts.
        async fn counts(
            &self,
            resolve: Option<ResolveBaseRef<'_>>,
        ) -> (Option<String>, Option<f64>, Option<f64>) {
            let record = self.list(resolve).await.worktrees.remove(1);
            let number =
                |count: Option<kangentic_shared_types::Number>| count.map(|count| count.get());
            (
                record.base_ref,
                number(record.commits_behind),
                number(record.commits_ahead),
            )
        }
    }

    const LISTED: &[&str] = &["HERE", "HERE/task"];

    /// Counts for one ref, and `origin/task` as the upstream.
    fn counting(known: &'static str) -> impl Fn(&str) -> Said + Send + Sync {
        move |line| {
            if line.ends_with("@{upstream}") {
                Said::Prints("origin/task\n".to_owned())
            } else if line.ends_with(&format!(" {known}...HEAD")) {
                Said::Prints("7\t2\n".to_owned())
            } else {
                Said::Refuses
            }
        }
    }

    fn develop(_input: &WorktreeBaseRefInput) -> Option<String> {
        Some("develop".to_owned())
    }

    #[tokio::test]
    async fn counts_from_the_base_on_origin_then_the_local_one_then_the_upstream() {
        let base = Some("develop".to_owned());
        let on_origin = Fixture::new(None, LISTED, counting("origin/develop"));
        assert_eq!(
            on_origin.counts(Some(&develop)).await,
            (base.clone(), Some(7.0), Some(2.0))
        );
        assert!(
            on_origin
                .remote
                .asked()
                .iter()
                .all(|line| !line.contains("upstream"))
        );

        let local = Fixture::new(None, LISTED, counting("develop"));
        assert_eq!(
            local.counts(Some(&develop)).await,
            (base, Some(7.0), Some(2.0))
        );
        let asked = local.remote.asked();
        let first = |name: &str| asked.iter().position(|line| line.ends_with(name)).unwrap();
        assert!(first(" origin/develop...HEAD") < first(" develop...HEAD"));

        let upstream = Fixture::new(None, LISTED, counting("origin/task"));
        let from_upstream = (None, Some(7.0), Some(2.0));
        assert_eq!(upstream.counts(Some(&develop)).await, from_upstream);
        assert_eq!(upstream.counts(Some(&|_| None)).await, from_upstream);
        assert_eq!(upstream.counts(None).await, from_upstream);

        let nothing = Fixture::new(None, LISTED, |_| Said::Refuses);
        assert_eq!(nothing.counts(Some(&develop)).await, (None, None, None));
    }

    #[tokio::test]
    async fn knows_the_main_checkout_however_its_path_is_spelled() {
        let mut fixture = Fixture::new(None, LISTED, counting("develop"));
        fixture.project.path.push_str("/./");
        let listed = fixture.list(None).await;
        let flags: Vec<bool> = listed
            .worktrees
            .iter()
            .map(|record| record.is_main_checkout)
            .collect();
        assert_eq!(flags, [true, false]);
        assert_eq!(
            (listed.location, listed.shell_folder),
            (ValueLocation::Local, None)
        );
    }

    #[tokio::test]
    async fn a_worktree_whose_folder_is_gone_keeps_its_branch_and_costs_the_others_nothing() {
        let fixture = Fixture::new(None, &["HERE", "HERE/gone"], counting("origin/develop"));
        let asked = Mutex::new(Vec::new());
        let resolve = |input: &WorktreeBaseRefInput| {
            asked.lock().unwrap().push(input.clone());
            develop(input)
        };
        let listed = fixture.list(Some(&resolve)).await;
        let [main, gone] = listed.worktrees.as_slice() else {
            panic!("{listed:?}");
        };
        assert_eq!(main.last_commit_ts.as_deref(), Some("2026-09-01T00:00:00Z"));
        assert_eq!(main.base_ref.as_deref(), Some("develop"));
        let bare = serde_json::json!({
            "path": gone.path, "location": "local", "branch": "branch-1", "baseRef": null, "dirty": false,
            "commitsAhead": null, "commitsBehind": null, "lastCommitTs": null, "isMainCheckout": false
        });
        assert_eq!(serde_json::to_value(gone).unwrap(), bare);
        let path = fixture.project.path.clone();
        let only = WorktreeBaseRefInput {
            project_id: "p1".to_owned(),
            project_path: path.clone(),
            worktree_path: path,
            branch: Some("branch-0".to_owned()),
            is_main_checkout: true,
        };
        assert_eq!(*asked.lock().unwrap(), [only]);
    }

    #[tokio::test]
    async fn a_project_whose_folder_is_gone_or_that_has_no_git_lists_nothing() {
        let mut fixture = Fixture::new(None, LISTED, |_| Said::Refuses);
        fixture.project.path.push_str("-gone");
        assert!(fixture.list(None).await.worktrees.is_empty());
        assert!(
            fixture
                .fake
                .worktrees
                .enumerate_worktrees(&[], &paths_for, None)
                .await
                .is_empty()
        );

        let remote = ScriptedRemote::playing(|_| Said::Down("no answer"));
        let fake = fake_worktrees_at_host(&remote);
        fixture.project.path = fake.host_folder("repo");
        fixture.fake = fake;
        let listed = fixture.list(None).await;
        assert_eq!((listed.worktrees.len(), listed.error), (0, None));

        fixture.project.remote = Some(Some(ProjectRemote {
            host_id: "h1".to_owned(),
            path: "/srv/repo".to_owned(),
        }));
        let error = fixture.list(None).await.error.unwrap();
        assert_eq!(
            error,
            "The host could not list this project's worktrees: no answer"
        );
    }

    #[test]
    fn the_main_checkout_of_a_host_is_the_one_named_so_or_the_first() {
        let flags = |paths: &[&str]| -> Vec<bool> {
            let entry = |path: &&str| ParsedWorktree {
                path: (*path).to_owned(),
                branch: None,
                is_main_checkout: false,
            };
            let mut parsed: Vec<_> = paths.iter().map(entry).collect();
            mark_main_checkout_of_host(&mut parsed, "/srv/repo");
            parsed.iter().map(|entry| entry.is_main_checkout).collect()
        };
        assert_eq!(flags(&["/srv/repo/task", "/srv/repo"]), [false, true]);
        assert_eq!(flags(&["/data/repo", "/data/repo/task"]), [true, false]);
    }

    #[tokio::test]
    async fn a_checkout_with_a_changed_file_is_dirty() {
        let repository = crate::test_support::Repository::new();
        repository.commit_file("first");
        let fake = crate::test_support::fake_worktrees(crate::test_support::FaultyDisk::default());
        let mut project = Fixture::new(None, LISTED, |_| Said::Refuses).project;
        project.path = repository.path();
        let is_dirty = async || {
            let projects = std::slice::from_ref(&project);
            let listed = fake
                .worktrees
                .enumerate_worktrees(projects, &paths_for, None)
                .await;
            listed[0].worktrees[0].dirty
        };
        assert!(!is_dirty().await);
        repository.write("new.txt", "x");
        assert!(is_dirty().await);
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn counts_a_real_branch_from_its_upstream() {
        let origin = crate::test_support::Repository::new();
        origin.commit_file("base");
        let clone = origin.clone_here();
        for name in ["one", "two"] {
            clone.commit_file(name);
        }
        origin.commit_file("theirs");
        clone.git(&["fetch", "-q"]);
        let fake = crate::test_support::fake_worktrees(crate::test_support::FaultyDisk::default());
        let mut project = Fixture::new(None, LISTED, |_| Said::Refuses).project;
        project.path = clone.path();
        let counts = async || {
            let projects = std::slice::from_ref(&project);
            let listing = fake
                .worktrees
                .enumerate_worktrees(projects, &paths_for, None);
            let record = listing.await.remove(0).worktrees.remove(0);
            [record.commits_ahead, record.commits_behind]
                .map(|count| count.map(|count| count.get()))
        };
        assert_eq!(counts().await, [Some(2.0), Some(1.0)]);
        clone.git(&["branch", "--unset-upstream"]);
        assert_eq!(counts().await, [None, None]);
    }

    #[tokio::test]
    async fn a_project_on_a_host_is_listed_by_the_paths_over_there() {
        // Git says `/data/repo` where the project says `/srv/repo`, and one worktree is elsewhere.
        let listed: &[&str] = &["/data/repo", "/data/repo/task", "/other/tree"];
        let fixture = Fixture::new(Some("/srv/repo"), listed, counting("origin/develop"));
        let listed = fixture.list(Some(&develop)).await;
        let shell = fixture.project.path.clone();
        assert_eq!(
            (listed.project_path.as_str(), listed.shell_folder),
            ("/srv/repo", Some(shell.clone()))
        );
        let summary: Vec<_> = listed
            .worktrees
            .iter()
            .map(|record| {
                assert_eq!(record.location, ValueLocation::Host);
                let is_counted = record.commits_behind.is_some();
                (
                    record.path.as_str(),
                    record.local_path.clone(),
                    record.is_main_checkout,
                    is_counted,
                )
            })
            .collect();
        let expected = [
            ("/data/repo", Some(shell.clone()), true, true),
            (
                "/data/repo/task",
                Some(format!("{shell}/task")),
                false,
                true,
            ),
            ("/other/tree", None, false, false),
        ];
        assert_eq!(summary, expected);
    }

    #[tokio::test]
    async fn a_host_that_spells_the_folder_as_the_project_does_keeps_its_paths() {
        let listed: &[&str] = &["/srv/repo", "/srv/repo/task"];
        let fixture = Fixture::new(Some("/srv/repo"), listed, counting("origin/develop"));
        let listed = fixture.list(None).await;
        let shell = fixture.project.path.clone();
        let local: Vec<_> = listed
            .worktrees
            .iter()
            .map(|record| record.local_path.clone().unwrap())
            .collect();
        assert_eq!(local, [shell.clone(), format!("{shell}/task")]);
    }

    #[test]
    fn lists_one_project_or_all() {
        struct Nobody;
        impl FailureLog for Nobody {
            fn report(&self, _: &(dyn std::error::Error + 'static), _: &'static str) {}
            fn degraded(&self, _: &(dyn std::error::Error + 'static), _: SoftAccess) {}
        }
        impl ProjectRoots for Nobody {
            fn remember(&self, _: &[&str]) {}
        }
        let database = global_in_memory(&SystemStamps).unwrap();
        let rows = "INSERT INTO projects (id, name, path, position, last_opened, created_at)
            VALUES ('one', 'One', '/one', 0, '', ''), ('two', 'Two', '/two', 1, '', '')";
        database.execute_batch(rows).unwrap();
        let listeners = DevPortListeners::default();
        let repository =
            ProjectRepository::new(&database, &SystemStamps, &listeners, &Nobody, &Nobody);
        let ids = |project_id| {
            let projects = projects_to_list(&repository, project_id).unwrap();
            let ids = projects.into_iter().map(|project| project.id);
            ids.collect::<Vec<_>>()
        };
        assert_eq!(ids(None), ["one", "two"]);
        assert_eq!(ids(Some("")), ["one", "two"]);
        assert_eq!(ids(Some("two")), ["two"]);
        assert!(ids(Some("gone")).is_empty());
    }
}

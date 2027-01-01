//! `base-ref.ts`: what a task's base names, a branch, a tag or a commit, and where to cut from it.

use std::sync::LazyLock;
use std::time::Duration;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions};
use kangentic_shared_domain::js;
use kangentic_shared_types::Is;
use kangentic_shared_types::{
    GitResolveRefFailure, GitResolveRefResult, GitResolveRefResultOkKind,
};
use tokio_util::sync::CancellationToken;

use crate::git::Git;
use crate::history::ref_reader::RefReader;
use crate::process::git_spawn::GitSpawnOptions;

const TAG_FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// `TAG_REF_PREFIX`
pub const TAG_REF_PREFIX: &str = "refs/tags/";

/// `BaseRef`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseRef {
    /// A branch, here or on origin or both.
    Branch {
        /// Its commit here.
        local_sha: Option<String>,
        /// Its commit on origin, as last fetched.
        remote_sha: Option<String>,
    },
    /// A tag.
    Tag {
        /// `refs/tags/` and its name.
        reference: String,
        /// The commit it leads to.
        sha: String,
    },
    /// A commit.
    Commit {
        /// Its whole id.
        sha: String,
    },
    /// None of them.
    Unresolved,
}

impl BaseRef {
    /// `isFixedBase(baseRef)`: whether it never moves.
    #[must_use]
    pub const fn is_fixed(&self) -> bool {
        matches!(self, Self::Tag { .. } | Self::Commit { .. })
    }

    /// `fixedBaseStartPoint(baseRef)`. `None` for one that is not fixed.
    #[must_use]
    pub fn fixed_start_point(&self) -> Option<&str> {
        match self {
            Self::Tag { reference, .. } => Some(reference),
            Self::Commit { sha } => Some(sha),
            Self::Branch { .. } | Self::Unresolved => None,
        }
    }
}

/// Which form of a branch to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchForm {
    /// The branch here.
    Local,
    /// The one on origin.
    Remote,
}

/// What a caller of [`Git::preferred_branch_start_point`] knows already. The outer `None` is "not looked yet".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownTips {
    /// The commit of the branch here.
    pub local_sha: Option<Option<String>>,
    /// The commit of the branch on origin.
    pub remote_sha: Option<Option<String>>,
}

/// `isOptionShapedRef(value)`: git would read it as an option.
#[must_use]
pub fn is_option_shaped_ref(value: &str) -> bool {
    value.starts_with('-')
}

fn is_plausible_ref_name(name: &str) -> bool {
    if name.is_empty() || is_option_shaped_ref(name) || matches!(name, "HEAD" | "@") {
        return false;
    }
    let refused = |character: char| {
        js::is_space(character)
            || matches!(
                character,
                '\0'..='\u{1F}' | '\u{7F}' | '~' | '^' | ':' | '?' | '*' | '[' | '\\'
            )
    };
    !(name.contains(refused)
        || ["..", "@{", "//"].iter().any(|part| name.contains(part))
        || name.starts_with('/')
        || [".lock", "/", "."].iter().any(|end| name.ends_with(end)))
}

static SHA_SHAPE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f]{4,64}$", "i"));

/// `classifyBaseRefWith(peel, base)`. `peel` gives the commit a ref leads to.
pub async fn classify_base_ref_with<Peeled>(peel: impl Fn(String) -> Peeled, base: &str) -> BaseRef
where
    Peeled: Future<Output = Option<String>>,
{
    let name = js::trim(base);
    if !is_plausible_ref_name(name) {
        return BaseRef::Unresolved;
    }
    let (local_sha, remote_sha) = tokio::join!(
        peel(format!("refs/heads/{name}")),
        peel(format!("refs/remotes/origin/{name}")),
    );
    if local_sha.is_some() || remote_sha.is_some() {
        return BaseRef::Branch {
            local_sha,
            remote_sha,
        };
    }
    let reference = format!("{TAG_REF_PREFIX}{name}");
    if let Some(sha) = peel(reference.clone()).await {
        return BaseRef::Tag { reference, sha };
    }
    if SHA_SHAPE.is_match(name) {
        let commit = peel(name.to_owned()).await;
        let is_its_start = |sha: &String| sha.to_lowercase().starts_with(&name.to_lowercase());
        if let Some(sha) = commit.filter(is_its_start) {
            return BaseRef::Commit { sha };
        }
    }
    BaseRef::Unresolved
}

/// `chooseBranchForm(localSha, remoteSha, isAncestor)`: origin, unless the branch here is ahead of it.
/// `is_ancestor` is asked about an ancestor and a descendant.
pub async fn choose_branch_form<Asked>(
    local_sha: Option<&str>,
    remote_sha: Option<&str>,
    is_ancestor: impl FnOnce(String, String) -> Asked,
) -> Option<BranchForm>
where
    Asked: Future<Output = bool>,
{
    match (local_sha, remote_sha) {
        (None, None) => None,
        (Some(_), None) => Some(BranchForm::Local),
        (None, Some(_)) => Some(BranchForm::Remote),
        (Some(local), Some(remote)) if local == remote => Some(BranchForm::Remote),
        (Some(local), Some(remote)) => {
            if is_ancestor(remote.to_owned(), local.to_owned()).await {
                Some(BranchForm::Local)
            } else {
                Some(BranchForm::Remote)
            }
        }
    }
}

impl Git {
    /// `execFileAsync('git', args, { cwd, windowsHide: true })`. Always on this computer, as the original.
    pub(crate) async fn exec_git(&self, cwd: &str, args: &[&str]) -> Result<String, ExecError> {
        let args: Vec<String> = args.iter().map(|argument| (*argument).to_owned()).collect();
        let options = ExecOptions {
            cwd: Some(cwd.to_owned()),
            windows_hide: true,
            ..ExecOptions::default()
        };
        let run = self.parts().off_main.exec_file_async("git", &args, options);
        Ok(run.await?.stdout)
    }

    /// `peelToCommit(projectPath, ref)`
    pub async fn peel_to_commit(&self, project_path: &str, reference: &str) -> Option<String> {
        if reference.is_empty() || is_option_shaped_ref(reference) {
            return None;
        }
        let commit = format!("{reference}^{{commit}}");
        let args = ["rev-parse", "--verify", "--quiet", &commit];
        let output = self.exec_git(project_path, &args).await.ok()?;
        Some(js::trim(&output).to_owned()).filter(|sha| !sha.is_empty())
    }

    /// `classifyBaseRef(projectPath, base)`
    pub async fn classify_base_ref(&self, project_path: &str, base: &str) -> BaseRef {
        self.ref_reader(project_path).classify_base_ref(base).await
    }

    pub(crate) async fn branch_form(
        &self,
        project_path: &str,
        local_sha: Option<&str>,
        remote_sha: Option<&str>,
    ) -> Option<BranchForm> {
        let is_ancestor = |ancestor: String, descendant: String| async move {
            let args = ["merge-base", "--is-ancestor", &ancestor, &descendant];
            self.exec_git(project_path, &args).await.is_ok()
        };
        choose_branch_form(local_sha, remote_sha, is_ancestor).await
    }

    /// [`RefReader::preferred_branch_start_point`], for a caller that asks nothing else.
    pub async fn preferred_branch_start_point(
        &self,
        project_path: &str,
        name: &str,
        known: KnownTips,
    ) -> Option<String> {
        let refs = self.ref_reader(project_path);
        refs.preferred_branch_start_point(name, known).await
    }

    /// `fetchTagFromOrigin(projectPath, name, { signal })`: whether the tag is here now.
    pub async fn fetch_tag_from_origin(
        &self,
        project_path: &str,
        name: &str,
        signal: Option<&CancellationToken>,
    ) -> bool {
        if !is_plausible_ref_name(name) {
            return false;
        }
        let tag_ref = format!("{TAG_REF_PREFIX}{name}");
        let refspec = format!("{tag_ref}:{tag_ref}");
        let args = ["fetch", "--no-auto-gc", "--no-tags", "origin", &refspec];
        let options = GitSpawnOptions {
            signal: signal.cloned(),
            ..GitSpawnOptions::within(TAG_FETCH_TIMEOUT)
        };
        self.run_fetch(project_path, &args, options).await.is_ok()
            && self.peel_to_commit(project_path, &tag_ref).await.is_some()
    }

    /// `resolveRefForDisplay(projectPath, ref, { fetchTag })`
    pub async fn resolve_ref_for_display(
        &self,
        project_path: &str,
        reference: &str,
        fetch_tag: bool,
    ) -> GitResolveRefResult {
        let name = js::trim(reference);
        if name.is_empty() {
            return failed(
                GitResolveRefFailure::Empty,
                "Type a branch, tag or commit.".to_owned(),
            );
        }
        if is_option_shaped_ref(name) {
            let error = format!("'{name}' starts with a dash, so git would read it as an option.");
            return failed(GitResolveRefFailure::OptionShaped, error);
        }
        let mut classified = self.classify_base_ref(project_path, name).await;
        if classified == BaseRef::Unresolved
            && fetch_tag
            && self.fetch_tag_from_origin(project_path, name, None).await
        {
            classified = self.classify_base_ref(project_path, name).await;
        }
        let resolved = match classified {
            BaseRef::Branch {
                local_sha,
                remote_sha,
            } => {
                let form = self
                    .branch_form(project_path, local_sha.as_deref(), remote_sha.as_deref())
                    .await;
                let sha = match form {
                    Some(BranchForm::Local) => local_sha,
                    _ => remote_sha,
                };
                sha.map(|sha| (GitResolveRefResultOkKind::Branch, sha))
            }
            BaseRef::Tag { sha, .. } => Some((GitResolveRefResultOkKind::Tag, sha)),
            BaseRef::Commit { sha } => Some((GitResolveRefResultOkKind::Commit, sha)),
            BaseRef::Unresolved => None,
        };
        if let Some((kind, sha)) = resolved {
            return GitResolveRefResult::Ok { ok: Is, kind, sha };
        }
        let commit = format!("{name}^{{commit}}");
        match self
            .exec_git(project_path, &["rev-parse", "--verify", &commit])
            .await
        {
            Ok(_) => failed(
                GitResolveRefFailure::NotABase,
                format!("'{name}' is not a branch, tag or commit SHA."),
            ),
            Err(error) => failed(GitResolveRefFailure::Git, what_git_said(&error)),
        }
    }
}

/// The revisions that say what a branch of this name is: here, on origin, and by the name origin's goes by.
#[must_use]
pub fn revisions_of_base(name: &str) -> [String; 3] {
    ["refs/heads/", "refs/remotes/origin/", "origin/"]
        .map(|start| format!("{start}{name}^{{commit}}"))
}

impl RefReader<'_> {
    /// `classifyBaseRef(projectPath, base)`
    pub async fn classify_base_ref(&self, base: &str) -> BaseRef {
        let name = js::trim(base);
        if is_plausible_ref_name(name) {
            self.read_ahead(revisions_of_base(name).to_vec()).await;
        }
        let peel = |reference: String| async move { self.peel(&reference).await };
        classify_base_ref_with(peel, base).await
    }

    /// `preferredBranchStartPoint(projectPath, name, known)`. The branch here goes by its full ref, so a tag of
    /// the same name is never taken for it.
    pub async fn preferred_branch_start_point(
        &self,
        name: &str,
        known: KnownTips,
    ) -> Option<String> {
        let local_ref = format!("refs/heads/{name}");
        let remote_ref = format!("refs/remotes/origin/{name}");
        let unknown = [
            (known.local_sha.is_none(), local_ref.as_str()),
            (known.remote_sha.is_none(), remote_ref.as_str()),
        ];
        let unknown: Vec<&str> = unknown
            .into_iter()
            .filter_map(|(is_unknown, reference)| is_unknown.then_some(reference))
            .collect();
        self.read_commits(&unknown).await;
        let tip = async |known: Option<Option<String>>, reference: &str| match known {
            Some(known) => known,
            None => self.peel(reference).await,
        };
        let local_sha = tip(known.local_sha, &local_ref).await;
        let remote_sha = tip(known.remote_sha, &remote_ref).await;
        let form = self
            .git()
            .branch_form(
                self.repository(),
                local_sha.as_deref(),
                remote_sha.as_deref(),
            )
            .await?;
        Some(match form {
            BranchForm::Local => local_ref,
            BranchForm::Remote => format!("origin/{name}"),
        })
    }
}

fn failed(reason: GitResolveRefFailure, error: String) -> GitResolveRefResult {
    GitResolveRefResult::Failed {
        ok: Is,
        reason,
        error,
    }
}

fn what_git_said(error: &ExecError) -> String {
    let stderr = match error {
        ExecError::Failed(failure) => js::trim(&failure.stderr),
        _ => "",
    };
    if stderr.is_empty() {
        error.to_string()
    } else {
        stderr.to_owned()
    }
}

/// The cases of `tests/unit/base-ref.test.ts`, and recordings with a `peel` that knows a few refs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Repository, fake_git, real_git};
    use kangentic_port_fixtures::load;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn classifies_a_base_by_what_its_refs_lead_to() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "classify-base-ref") {
            let base: String = case.argument(0);
            let known: BTreeMap<String, String> = case.argument(1);
            let peel = |reference: String| {
                let sha = known.get(&reference).cloned();
                async move { sha }
            };
            case.assert_returns(&match classify_base_ref_with(peel, &base).await {
                BaseRef::Branch {
                    local_sha,
                    remote_sha,
                } => json!({ "kind": "branch", "localSha": local_sha, "remoteSha": remote_sha }),
                BaseRef::Tag { reference, sha } => {
                    json!({ "kind": "tag", "ref": reference, "sha": sha })
                }
                BaseRef::Commit { sha } => json!({ "kind": "commit", "sha": sha }),
                BaseRef::Unresolved => json!({ "kind": "unresolved" }),
            });
        }
    }

    fn resolved(kind: GitResolveRefResultOkKind, sha: &str) -> GitResolveRefResult {
        GitResolveRefResult::Ok {
            ok: Is,
            kind,
            sha: sha.to_owned(),
        }
    }

    fn reason(result: GitResolveRefResult) -> (GitResolveRefFailure, String) {
        match result {
            GitResolveRefResult::Failed { reason, error, .. } => (reason, error),
            GitResolveRefResult::Ok { .. } => panic!("it resolved: {result:?}"),
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn reads_a_typed_base() {
        let repository = Repository::new();
        let first = repository.commit_file("first");
        repository.git(&["tag", "-a", "v1.0.0", "-m", "release"]);
        repository.git(&["tag", "release"]);
        let second = repository.commit_file("second");
        repository.git(&["branch", "release"]);
        let (git, folder) = (real_git(), repository.path());

        let tag = git.classify_base_ref(&folder, "v1.0.0").await;
        assert_eq!(tag.fixed_start_point(), Some("refs/tags/v1.0.0"));
        let release = git.classify_base_ref(&folder, "release").await;
        assert!(!release.is_fixed() && matches!(release, BaseRef::Branch { .. }));
        let missing = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            git.classify_base_ref(&folder, missing).await,
            BaseRef::Unresolved
        );

        let show =
            async |reference: &str| git.resolve_ref_for_display(&folder, reference, false).await;
        assert_eq!(
            show(" v1.0.0 ").await,
            resolved(GitResolveRefResultOkKind::Tag, &first)
        );
        assert_eq!(
            show(&first[..7]).await,
            resolved(GitResolveRefResultOkKind::Commit, &first)
        );
        assert_eq!(
            show("main").await,
            resolved(GitResolveRefResultOkKind::Branch, &second)
        );
        assert_eq!(reason(show("  ").await).1, "Type a branch, tag or commit.");
        assert_eq!(
            reason(show("--output=pwned").await).1,
            "'--output=pwned' starts with a dash, so git would read it as an option."
        );
        assert!(!std::path::Path::new(&repository.at("pwned")).exists());
        for expression in ["main~1", "HEAD"] {
            assert_eq!(
                reason(show(expression).await),
                (
                    GitResolveRefFailure::NotABase,
                    format!("'{expression}' is not a branch, tag or commit SHA.")
                )
            );
        }
        let (why, said) = reason(show("v9.9.9").await);
        assert_eq!(why, GitResolveRefFailure::Git);
        assert!(said.starts_with("fatal:"), "{said}");

        for (reference, is_here) in [
            ("release", true),
            (&*second, true),
            ("v9.9.9", false),
            ("--output=pwned", false),
            ("", false),
        ] {
            let resolves = git.ref_resolves_locally(&folder, reference).await;
            assert_eq!(resolves, is_here, "{reference}");
        }
        assert!(!std::path::Path::new(&repository.at("pwned")).exists());
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn shows_the_commit_of_origin_until_the_branch_here_is_ahead() {
        let origin = Repository::new();
        origin.commit_file("first");
        let clone = origin.clone_here();
        let newest = origin.commit_file("second");
        clone.git(&["fetch", "-q"]);
        let (git, folder) = (real_git(), clone.path());
        let show = async || git.resolve_ref_for_display(&folder, "main", false).await;
        let branch = |sha: &str| resolved(GitResolveRefResultOkKind::Branch, sha);
        assert_eq!(show().await, branch(&newest));
        clone.git(&["merge", "-q", "--ff-only", "origin/main"]);
        let ahead = clone.commit_file("third");
        assert_eq!(show().await, branch(&ahead));
    }

    #[tokio::test]
    async fn says_why_git_did_not_run_when_git_said_nothing() {
        let fake = fake_git();
        fake.answer(Err(ExecError::Other("spawn git ENOENT".to_owned())));
        let git = fake.git.clone();
        let showing =
            tokio::spawn(async move { git.resolve_ref_for_display("/p", "v9.9.9", false).await });
        // Git starts for no question, whether it holds one name or all of them.
        let mut ended = 0;
        while !showing.is_finished() {
            tokio::task::yield_now().await;
            if let Some(git) = fake.processes.started().get(ended) {
                ended += 1;
                git.exits(128);
            }
        }
        let expected = (GitResolveRefFailure::Git, "spawn git ENOENT".to_owned());
        assert_eq!(reason(showing.await.unwrap()), expected);
        assert_eq!(fake.lines(), ["git rev-parse --verify v9.9.9^{commit}"]);
    }

    #[tokio::test]
    async fn has_no_tag_when_the_fetch_is_called_off() {
        let fake = fake_git();
        let signal = CancellationToken::new();
        signal.cancel();
        let fetched = fake.git.fetch_tag_from_origin("/p", "v1", Some(&signal));
        assert!(!fetched.await);
        assert!(fake.processes.started().is_empty() && fake.lines().is_empty());
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn takes_origin_unless_the_branch_here_is_ahead() {
        let origin = Repository::new();
        origin.commit_file("init");
        let clone = origin.clone_here();
        let (git, folder) = (real_git(), clone.path());
        let start = async |name: &str| {
            git.preferred_branch_start_point(&folder, name, KnownTips::default())
                .await
        };
        assert_eq!(start("main").await.as_deref(), Some("origin/main"));
        clone.git(&["branch", "local-only"]);
        clone.git(&["update-ref", "refs/remotes/origin/remote-only", "HEAD"]);
        assert_eq!(
            start("local-only").await.as_deref(),
            Some("refs/heads/local-only")
        );
        assert_eq!(
            start("remote-only").await.as_deref(),
            Some("origin/remote-only")
        );
        assert_eq!(start("nowhere").await, None);

        let ahead = clone.commit_file("merged but not pushed");
        assert_eq!(start("main").await.as_deref(), Some("refs/heads/main"));
        assert_eq!(
            git.resolve_ref_for_display(&folder, "main", false).await,
            resolved(GitResolveRefResultOkKind::Branch, &ahead)
        );
        let known = KnownTips {
            local_sha: Some(None),
            remote_sha: None,
        };
        let told = git
            .preferred_branch_start_point(&folder, "main", known)
            .await;
        assert_eq!(told.as_deref(), Some("origin/main"));

        origin.commit_file("teammate pushed");
        clone.git(&["fetch", "-q", "origin"]);
        assert_eq!(start("main").await.as_deref(), Some("origin/main"));
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn fetches_a_tag_only_when_asked_and_never_a_pattern() {
        let origin = Repository::new();
        origin.commit_file("init");
        let clone = origin.clone_here();
        let tagged = origin.commit_file("release commit");
        origin.git(&["tag", "v7.0.0"]);
        origin.git(&["tag", "v8.0.0"]);
        let (git, folder) = (real_git(), clone.path());
        for pattern in ["*", "v*"] {
            assert!(!git.fetch_tag_from_origin(&folder, pattern, None).await);
        }
        let passive = git.resolve_ref_for_display(&folder, "v7.0.0", false).await;
        assert_eq!(reason(passive).0, GitResolveRefFailure::Git);
        assert_eq!(clone.git(&["tag", "--list"]), "");
        assert_eq!(
            git.resolve_ref_for_display(&folder, "v7.0.0", true).await,
            resolved(GitResolveRefResultOkKind::Tag, &tagged)
        );
        assert_eq!(clone.git(&["tag", "--list"]), "v7.0.0\n");
    }
}

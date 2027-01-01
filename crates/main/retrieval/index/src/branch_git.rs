//! The branch the index reads, and what git says of it (`branch-git.ts`).

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::process::{ChildEvent, NodeError, SpawnOptions};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions};
use kangentic_shared_domain::js;
use serde_json::Value;

use crate::store::RetrievalStore;
use crate::store::connection::IndexError;

const MAX_OUTPUT_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchHead {
    /// The branch in the short form, such as `origin/main`.
    pub reference: String,
    pub sha: String,
}

/// The head the index was read at, and the version of the reader that read it.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedBranchHead {
    pub head: BranchHead,
    pub version: f64,
}

/// None for a head that was never written, or that cannot be read.
#[must_use]
pub fn read_indexed_head(store: &RetrievalStore<'_>, meta_key: &str) -> Option<IndexedBranchHead> {
    let written = store.meta(meta_key).ok()??;
    let written: Value = serde_json::from_str(&written).ok()?;
    let text = |name: &str| Some(written.get(name)?.as_str()?.to_owned());
    Some(IndexedBranchHead {
        head: BranchHead {
            reference: text("ref")?,
            sha: text("sha")?,
        },
        version: written.get("version")?.as_f64()?,
    })
}

/// # Errors
/// When the database refuses the write.
pub fn write_indexed_head(
    store: &RetrievalStore<'_>,
    meta_key: &str,
    head: &BranchHead,
    version: u32,
) -> Result<(), IndexError> {
    let written = serde_json::json!({ "ref": head.reference, "sha": head.sha, "version": version });
    store.set_meta(meta_key, &written.to_string())
}

/// A file of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: String,
    /// The id of its content.
    pub blob: String,
    pub size: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum BranchGitError {
    #[error(transparent)]
    Run(#[from] ExecError),
    #[error(transparent)]
    Start(#[from] NodeError),
    #[error("git cat-file exited with {}", code.map_or_else(|| "null".to_owned(), |code| code.to_string()))]
    CatFile { code: Option<i64> },
}

/// git, in the folder of a project.
#[derive(Clone)]
pub struct BranchGit {
    off_main: Arc<OffMain>,
}

impl BranchGit {
    #[must_use]
    pub const fn new(off_main: Arc<OffMain>) -> Self {
        Self { off_main }
    }

    /// `runGit`
    ///
    /// # Errors
    /// When git cannot start, or ends with another code than 0.
    pub async fn run(&self, project_path: &str, args: &[&str]) -> Result<String, ExecError> {
        let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        let options = ExecOptions {
            cwd: Some(project_path.to_owned()),
            windows_hide: true,
            max_buffer: Some(MAX_OUTPUT_BYTES),
            ..ExecOptions::default()
        };
        Ok(self
            .off_main
            .exec_file_async("git", &args, options)
            .await?
            .stdout)
    }

    /// The base branch on origin, or here, or else the default of origin, or else what is checked out. None where
    /// nothing is committed.
    pub async fn read_branch_head(
        &self,
        project_path: &str,
        base_branch: &str,
    ) -> Option<BranchHead> {
        let on_origin = format!("refs/remotes/origin/{base_branch}");
        let here = format!("refs/heads/{base_branch}");
        let wanted = [
            on_origin.as_str(),
            here.as_str(),
            "refs/remotes/origin/HEAD",
        ];
        let mut args = vec![
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(symref)",
        ];
        args.extend(wanted);
        let mut listed = parse_ref_list(&self.run(project_path, &args).await.ok()?);
        for refname in wanted {
            if let Some(found) = listed.remove(refname) {
                let named = if found.symref.is_empty() {
                    refname
                } else {
                    &found.symref
                };
                return Some(BranchHead {
                    reference: short_ref_name(named).to_owned(),
                    sha: found.sha,
                });
            }
        }
        let head = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
        let sha = self.run(project_path, &head).await.ok()?;
        let sha = js::trim(&sha);
        if sha.is_empty() {
            return None;
        }
        let branch = self
            .run(project_path, &["symbolic-ref", "--short", "-q", "HEAD"])
            .await
            .unwrap_or_default();
        let branch = js::trim(&branch);
        Some(BranchHead {
            reference: if branch.is_empty() { "HEAD" } else { branch }.to_owned(),
            sha: sha.to_owned(),
        })
    }

    /// Every file of a commit.
    ///
    /// # Errors
    /// When git does not know the commit.
    pub async fn list_tree(
        &self,
        project_path: &str,
        commit: &str,
    ) -> Result<Vec<TreeEntry>, ExecError> {
        let args = ["ls-tree", "-r", "-l", "--full-tree", "-z", commit];
        Ok(parse_tree(&self.run(project_path, &args).await?))
    }

    /// The content of each blob. One that is not there is left out.
    ///
    /// # Errors
    /// When git cannot start, or fails.
    pub async fn read_blobs(
        &self,
        project_path: &str,
        blobs: &[String],
    ) -> Result<IndexMap<String, Vec<u8>>, BranchGitError> {
        if blobs.is_empty() {
            return Ok(IndexMap::new());
        }
        let options = SpawnOptions {
            cwd: Some(project_path.to_owned()),
            windows_hide: true,
            ..SpawnOptions::default()
        };
        // Only the worker reads blobs, so it starts git itself.
        let args = ["cat-file", "--batch"].map(str::to_owned);
        let mut child = self.off_main.processes().spawn("git", &args, &options);
        child
            .handle
            .write_stdin(format!("{}\n", blobs.join("\n")).as_bytes());
        child.handle.end_stdin();
        let mut output = Vec::new();
        let mut code = None;
        while let Some(event) = child.events.recv().await {
            match event {
                ChildEvent::Stdout(chunk) => output.extend_from_slice(&chunk),
                ChildEvent::Failed(error) => return Err(error.into()),
                ChildEvent::Close(status) => {
                    code = status.code;
                    break;
                }
                ChildEvent::Spawned
                | ChildEvent::Stderr(_)
                | ChildEvent::StdinFailed(_)
                | ChildEvent::Exit(_) => {}
            }
        }
        if code != Some(0) {
            return Err(BranchGitError::CatFile { code });
        }
        Ok(parse_batch(&output))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedRef {
    pub sha: String,
    /// The ref it stands for, or nothing.
    pub symref: String,
}

/// Reads the lines of `git for-each-ref`, by the exact name of the ref.
#[must_use]
pub fn parse_ref_list(stdout: &str) -> HashMap<String, ListedRef> {
    let mut refs = HashMap::new();
    for line in stdout.split('\n') {
        let mut parts = js::trim(line).split('\t');
        let (refname, sha) = (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        );
        if !refname.is_empty() && !sha.is_empty() {
            let listed = ListedRef {
                sha: sha.to_owned(),
                symref: parts.next().unwrap_or_default().to_owned(),
            };
            refs.insert(refname.to_owned(), listed);
        }
    }
    refs
}

fn short_ref_name(refname: &str) -> &str {
    let name = refname.strip_prefix("refs/remotes/").unwrap_or(refname);
    name.strip_prefix("refs/heads/").unwrap_or(name)
}

/// Reads `git ls-tree -r -l -z`. Nothing in it is quoted, so a path can hold a tab or a line break.
#[must_use]
pub fn parse_tree(stdout: &str) -> Vec<TreeEntry> {
    stdout
        .split('\0')
        .filter_map(|record| {
            let (facts, path) = record.split_once('\t')?;
            let mut facts = facts.split_whitespace().skip(1);
            let (kind, blob) = (facts.next()?, facts.next()?);
            (kind == "blob").then(|| TreeEntry {
                path: path.to_owned(),
                blob: blob.to_owned(),
                size: facts.next().and_then(|size| size.parse().ok()).unwrap_or(0),
            })
        })
        .collect()
}

/// Reads `git cat-file --batch`: a header, as many bytes as it says, a line break.
#[must_use]
pub fn parse_batch(output: &[u8]) -> IndexMap<String, Vec<u8>> {
    let mut contents = IndexMap::new();
    let mut rest = output;
    while let Some(newline) = rest.iter().position(|&byte| byte == b'\n') {
        let header = String::from_utf8_lossy(&rest[..newline]).into_owned();
        rest = &rest[newline + 1..];
        let parts: Vec<&str> = header.split(' ').collect();
        if parts.get(1) == Some(&"missing") || parts.len() < 3 {
            continue;
        }
        let Ok(size) = parts[2].parse::<usize>() else {
            break;
        };
        let content = &rest[..size.min(rest.len())];
        contents.insert(parts[0].to_owned(), content.to_vec());
        rest = rest.get(size + 1..).unwrap_or_default();
    }
    contents
}

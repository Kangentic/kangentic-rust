//! `git-object-reader.ts`: one file as git has it, byte for byte, without reading one that is too big.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::process::{ChildEvent, CliStopMode, SpawnOptions};
use kangentic_shared_domain::js;

use crate::error::{GitError, PlainError};
use crate::git::Git;

/// `GitObjectRead`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitObjectRead {
    /// The whole file.
    Blob {
        /// Its id.
        object_id: String,
        /// What is in it.
        bytes: Vec<u8>,
    },
    /// The caller has it already.
    Unchanged {
        /// Its id.
        object_id: String,
    },
    /// It is over the limit.
    TooLarge {
        /// Its id.
        object_id: String,
        /// How big it is.
        size: u64,
    },
    /// Git has no such file.
    Missing,
}

/// `GitObjectReadOptions`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitObjectReadOptions {
    /// The id of what the caller has.
    pub known_object_id: Option<String>,
    /// The biggest file to read.
    pub max_bytes: u64,
}

/// `GitObjectHeader`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitObjectHeader {
    /// What git is about to write.
    Object {
        /// Its id.
        object_id: String,
        /// `blob` for a file.
        kind: String,
        /// How big it is.
        size: u64,
    },
    /// Git has none.
    Missing,
}

/// `STDERR_KEPT_BYTES`, which the original counts in UTF-16 units.
const STDERR_KEPT: usize = 2048;

/// `Number.MAX_SAFE_INTEGER`
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

static HEADER: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^([0-9a-f]{40}|[0-9a-f]{64}) ([a-z]+) (\d+)$", ""));

/// `parseObjectHeader(line)`
#[must_use]
pub fn parse_object_header(line: &str) -> Option<GitObjectHeader> {
    if line.ends_with(" missing") || line.ends_with(" ambiguous") {
        return Some(GitObjectHeader::Missing);
    }
    let header = HEADER.captures(line)?;
    let size = header
        .get(3)?
        .as_str()
        .parse()
        .ok()
        .filter(|size| *size <= MAX_SAFE_INTEGER)?;
    Some(GitObjectHeader::Object {
        object_id: header.get(1)?.as_str().to_owned(),
        kind: header.get(2)?.as_str().to_owned(),
        size,
    })
}

/// How far the answer is.
enum Reading {
    Header(Vec<u8>),
    Content {
        object_id: String,
        size: usize,
        bytes: Vec<u8>,
    },
}

/// A finished read, and whether git is still at work on it.
struct Finished {
    read: GitObjectRead,
    stop_git: bool,
}

impl Reading {
    fn take(
        &mut self,
        data: &[u8],
        options: &GitObjectReadOptions,
    ) -> Result<Option<Finished>, PlainError> {
        let stopped = |read| {
            Ok(Some(Finished {
                read,
                stop_git: true,
            }))
        };
        if let Self::Header(received) = self {
            received.extend_from_slice(data);
            let Some(newline) = received.iter().position(|byte| *byte == b'\n') else {
                return Ok(None);
            };
            let rest = received.split_off(newline + 1);
            let line = String::from_utf8_lossy(&received[..newline]);
            let Some(header) = parse_object_header(&line) else {
                return Err(PlainError::new(
                    "git cat-file wrote a header this reader does not recognise",
                ));
            };
            let GitObjectHeader::Object {
                object_id,
                kind,
                size,
            } = header
            else {
                return stopped(GitObjectRead::Missing);
            };
            if kind != "blob" {
                return stopped(GitObjectRead::Missing);
            }
            if options.known_object_id.as_ref() == Some(&object_id) {
                return stopped(GitObjectRead::Unchanged { object_id });
            }
            let Some(length) = usize::try_from(size)
                .ok()
                .filter(|_| size <= options.max_bytes)
            else {
                return stopped(GitObjectRead::TooLarge { object_id, size });
            };
            *self = Self::Content {
                object_id,
                size: length,
                bytes: Vec::with_capacity(length),
            };
            return self.take(&rest, options);
        }
        if let Self::Content {
            object_id,
            size,
            bytes,
        } = self
        {
            let missing = *size - bytes.len();
            bytes.extend_from_slice(&data[..missing.min(data.len())]);
            if bytes.len() == *size {
                return Ok(Some(Finished {
                    read: GitObjectRead::Blob {
                        object_id: std::mem::take(object_id),
                        bytes: std::mem::take(bytes),
                    },
                    stop_git: false,
                }));
            }
        }
        Ok(None)
    }
}

impl Git {
    /// `readGitObject(gitDirectory, objectName, options)`: `HEAD:a.png`, or an id. The name goes in on stdin,
    /// so none is ever taken for an option.
    pub async fn read_git_object(
        &self,
        git_directory: &str,
        object_name: &str,
        options: &GitObjectReadOptions,
    ) -> Result<GitObjectRead, GitError> {
        if object_name.contains(['\r', '\n']) {
            return Ok(GitObjectRead::Missing);
        }
        if let Some(remote) = self.remote_git_runner_for(git_directory) {
            return remote.read_object(object_name, options).await;
        }
        let args = ["cat-file", "--batch"].map(str::to_owned);
        let spawn_options = SpawnOptions {
            cwd: Some(git_directory.to_owned()),
            env: (self.parts().environment)(),
            ..SpawnOptions::default()
        };
        let mut run = self
            .parts()
            .off_main
            .spawn_off_main("git", &args, &spawn_options);
        run.child
            .handle
            .write_stdin(format!("{object_name}\n").as_bytes());
        run.child.handle.end_stdin();

        let mut reading = Reading::Header(Vec::new());
        let (mut stderr, mut stderr_units) = (String::new(), 0);
        let failure = loop {
            match run.child.events.recv().await {
                Some(ChildEvent::Stdout(data)) => match reading.take(&data, options) {
                    Ok(None) => {}
                    Ok(Some(finished)) => {
                        if finished.stop_git {
                            run.stopper.stop(CliStopMode::Process);
                        }
                        return Ok(finished.read);
                    }
                    Err(error) => break error,
                },
                Some(ChildEvent::Stderr(data)) => {
                    // Kept: the original decodes each chunk alone, so a character cut in two is lost.
                    let text = String::from_utf8_lossy(&data);
                    stderr.push_str(js::first_units(&text, STDERR_KEPT - stderr_units));
                    // Half an emoji at the cut is not kept here, and still counts.
                    stderr_units = STDERR_KEPT.min(stderr_units + js::length(&text));
                }
                Some(ChildEvent::Failed(error)) => {
                    break PlainError::new(format!(
                        "git cat-file could not start: {}",
                        error.message
                    ));
                }
                Some(ChildEvent::Close(status)) => break ended_early(status.code, &stderr),
                Some(ChildEvent::Spawned | ChildEvent::StdinFailed(_) | ChildEvent::Exit(_)) => {}
                None => break ended_early(None, &stderr),
            }
        };
        run.stopper.stop(CliStopMode::Process);
        Err(failure.into())
    }
}

fn ended_early(code: Option<i64>, stderr: &str) -> PlainError {
    let code = code.map_or_else(|| "null".to_owned(), |code| code.to_string());
    let detail = match js::trim(stderr) {
        "" => String::new(),
        detail => format!(": {detail}"),
    };
    PlainError::new(format!(
        "git cat-file exited with {code} before it answered{detail}"
    ))
}

/// The cases of `tests/unit/git-object-reader-stream.test.ts`, and a real git.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Asked, FakeChild, Repository, fake_git, real_git};
    use kangentic_agent_common::process::{NodeError, Signal};
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::sync::Arc;

    const ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn reads_headers() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "object-header") {
            let answer = match parse_object_header(&case.argument::<String>(0)) {
                None => Value::Null,
                Some(GitObjectHeader::Missing) => json!({ "kind": "missing" }),
                Some(GitObjectHeader::Object {
                    object_id,
                    kind,
                    size,
                }) => {
                    json!({ "kind": "object", "objectId": object_id, "type": kind, "size": size })
                }
            };
            case.assert_returns(&answer);
        }
    }

    fn up_to(max_bytes: u64) -> GitObjectReadOptions {
        GitObjectReadOptions {
            known_object_id: None,
            max_bytes,
        }
    }

    /// Reads `HEAD:a.png` from a git that a test plays.
    async fn read(
        hosted: bool,
        options: GitObjectReadOptions,
        play: impl FnOnce(&FakeChild),
    ) -> (Result<GitObjectRead, GitError>, Arc<FakeChild>) {
        let fake = fake_git();
        fake.host_children(hosted);
        let git = fake.git.clone();
        let reading = tokio::spawn(async move {
            git.read_git_object("/repository", "HEAD:a.png", &options)
                .await
        });
        tokio::task::yield_now().await;
        let child = fake.processes.last();
        assert_eq!(fake.processes.lines(), ["git cat-file --batch"]);
        assert_eq!(child.options.cwd.as_deref(), Some("/repository"));
        play(&child);
        (reading.await.unwrap(), child)
    }

    fn stops(child: &FakeChild) -> Vec<Asked> {
        let asked = child.asked();
        assert_eq!(
            asked[..2],
            [Asked::Write("HEAD:a.png\n".to_owned()), Asked::EndStdin]
        );
        asked[2..].to_vec()
    }

    #[tokio::test]
    async fn reads_a_file_that_comes_in_pieces_and_lets_git_finish() {
        let blob = |bytes: &str| GitObjectRead::Blob {
            object_id: ID.to_owned(),
            bytes: bytes.as_bytes().to_vec(),
        };
        let (result, child) = read(false, up_to(100), |child| {
            child.prints(&ID[..7]);
            child.prints(&format!("{} blob 5", &ID[7..]));
            for piece in ["\nab", "cd", "e\n"] {
                child.prints(piece);
            }
        })
        .await;
        assert_eq!((result.unwrap(), stops(&child)), (blob("abcde"), vec![]));
        let (result, child) = read(false, up_to(100), |child| {
            child.prints(&format!("{ID} blob 0\n\n"));
            child.exits(0);
        })
        .await;
        assert_eq!((result.unwrap(), stops(&child)), (blob(""), vec![]));
        // Exactly as big as is allowed.
        let (result, child) = read(false, up_to(5), |child| {
            child.prints(&format!("{ID} blob 5\nabcde\n"));
        })
        .await;
        assert_eq!((result.unwrap(), stops(&child)), (blob("abcde"), vec![]));
    }

    /// The original ends on half an emoji there, which Rust text cannot hold.
    #[tokio::test]
    async fn keeps_nothing_after_an_emoji_that_the_limit_cuts() {
        let kept = "a".repeat(STDERR_KEPT - 1);
        let (result, _) = read(true, up_to(100), |child| {
            child.complains(&format!("{kept}\u{1F600}"));
            child.complains("more");
            child.exits(128);
        })
        .await;
        let message = format!("git cat-file exited with 128 before it answered: {kept}");
        assert_eq!(result.unwrap_err().to_string(), message);
    }

    #[tokio::test]
    async fn stops_git_when_the_header_is_the_answer() {
        let known = GitObjectReadOptions {
            known_object_id: Some(ID.to_owned()),
            max_bytes: 100,
        };
        let object_id = ID.to_owned();
        for (options, header, answer) in [
            (
                known,
                format!("{ID} blob 5\n"),
                GitObjectRead::Unchanged {
                    object_id: object_id.clone(),
                },
            ),
            (
                up_to(4),
                format!("{ID} blob 5\n"),
                GitObjectRead::TooLarge { object_id, size: 5 },
            ),
            (
                up_to(100),
                "HEAD:a.png missing\n".to_owned(),
                GitObjectRead::Missing,
            ),
            (
                up_to(100),
                format!("{ID} tree 40\n"),
                GitObjectRead::Missing,
            ),
        ] {
            for (hosted, stop) in [
                (true, Asked::StopTree(CliStopMode::Process)),
                (false, Asked::Kill(Signal::Terminate)),
            ] {
                let (result, child) =
                    read(hosted, options.clone(), |child| child.prints(&header)).await;
                assert_eq!(
                    (result.unwrap(), stops(&child)),
                    (answer.clone(), vec![stop])
                );
            }
        }
    }

    #[tokio::test]
    async fn says_why_there_is_no_answer() {
        type Play = fn(&FakeChild);
        let plays: [(Play, &str); 4] = [
            (
                |child| child.prints("this is not a header\n"),
                "git cat-file wrote a header this reader does not recognise",
            ),
            (
                |child| {
                    child.tell(ChildEvent::Failed(NodeError {
                        message: "spawn git ENOENT".to_owned(),
                        code: Some("ENOENT".to_owned()),
                    }));
                },
                "git cat-file could not start: spawn git ENOENT",
            ),
            (
                |child| {
                    child.complains("fatal: not a git repository\n");
                    child.exits(128);
                },
                "git cat-file exited with 128 before it answered: fatal: not a git repository",
            ),
            (
                |child| child.tell(ChildEvent::Close(Default::default())),
                "git cat-file exited with null before it answered",
            ),
        ];
        for (play, message) in plays {
            let (result, child) = read(true, up_to(100), play).await;
            assert_eq!(result.unwrap_err().to_string(), message);
            assert_eq!(stops(&child), [Asked::StopTree(CliStopMode::Process)]);
        }
    }

    // runs-here: it starts only git, in a repository of its own, and the stop is for that git.
    #[tokio::test]
    async fn reads_from_a_real_repository() {
        let repository = Repository::new();
        let bytes: Vec<u8> = (0..200_000_u32).map(|index| (index % 251) as u8).collect();
        repository.write("a b.bin", &bytes);
        repository.commit("one");
        let git = real_git();
        let folder = repository.path();
        let id = repository.git(&["rev-parse", "HEAD:a b.bin"]);
        let object_id = id.trim().to_owned();
        let read = git
            .read_git_object(&folder, "HEAD:a b.bin", &up_to(300_000))
            .await;
        assert_eq!(
            read.unwrap(),
            GitObjectRead::Blob {
                object_id: object_id.clone(),
                bytes
            }
        );
        let too_large = git
            .read_git_object(&folder, "HEAD:a b.bin", &up_to(10))
            .await;
        assert_eq!(
            too_large.unwrap(),
            GitObjectRead::TooLarge {
                object_id,
                size: 200_000
            }
        );
        for name in ["HEAD:none", "HEAD:", "HEAD:a\nHEAD:b"] {
            let read = git.read_git_object(&folder, name, &up_to(10)).await;
            assert_eq!(read.unwrap(), GitObjectRead::Missing);
        }
    }
}

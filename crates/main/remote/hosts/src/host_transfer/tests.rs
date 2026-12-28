use super::*;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::disk::MemoryDisk;
use crate::testing::{FakeAccess, FakeHost, Reply, byte_at, outcome_of, sum};

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Transfer {
    Read {
        path: String,
        max: u64,
        within: Option<String>,
    },
    Range {
        path: String,
        offset: u64,
        length: u64,
        within: Option<String>,
    },
    Sizes {
        paths: Vec<String>,
    },
    Copy {
        from: String,
        to: String,
        size: u64,
        within: Option<String>,
    },
    Write {
        path: String,
        size: u64,
        within: Option<String>,
        stop_after: Option<usize>,
        refusal: Option<String>,
    },
}

fn summed(bytes: &[u8]) -> String {
    format!("{}:{}", bytes.len(), sum(bytes))
}

async fn run(transfer: &Transfer, access: &FakeAccess, is_stopped: &AtomicBool) -> Result<Value> {
    match transfer {
        Transfer::Read { path, max, within } => {
            let read = read_host_bytes(access, path, *max, within.as_deref()).await?;
            Ok(match read {
                HostFileRead::Bytes(bytes) => json!({ "kind": "bytes", "bytes": summed(&bytes) }),
                HostFileRead::TooLarge(size) => json!({ "kind": "too-large", "size": size }),
                HostFileRead::Missing => json!({ "kind": "missing" }),
            })
        }
        Transfer::Range {
            path,
            offset,
            length,
            within,
        } => {
            let read = read_host_range(access, path, *offset, *length, within.as_deref()).await?;
            Ok(read.map_or_else(
                || json!({ "kind": "missing" }),
                |read| json!({ "kind": "bytes", "size": read.size, "bytes": summed(&read.bytes) }),
            ))
        }
        Transfer::Sizes { paths } => Ok(json!(host_file_sizes(access, paths).await?)),
        Transfer::Copy {
            from,
            to,
            size,
            within,
        } => Ok(json!(
            copy_host_file(access, from, to, *size, within.as_deref()).await?
        )),
        Transfer::Write {
            path,
            size,
            within,
            refusal,
            ..
        } => {
            let bytes: Vec<u8> = (0..*size).map(byte_at).collect();
            let stop = || {
                is_stopped.load(Ordering::Relaxed).then(|| match refusal {
                    Some(words) => HostError::refusal(words),
                    None => HostError::named("AbortError", "This operation was aborted"),
                })
            };
            write_host_bytes(access, path, &bytes, Some(&stop), within.as_deref()).await?;
            Ok(Value::Null)
        }
    }
}

#[tokio::test]
async fn moves_bytes_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-transfer") {
        let transfer: Transfer = case.argument(0);
        let stop_after = match &transfer {
            Transfer::Write { stop_after, .. } => *stop_after,
            _ => None,
        };
        let is_stopped = Arc::new(AtomicBool::new(stop_after == Some(0)));
        let mut host = FakeHost::new(case.argument::<Vec<Reply>>(1));
        let stop = is_stopped.clone();
        host.on_asked = Some(Box::new(move |count| {
            if Some(count) == stop_after {
                stop.store(true, Ordering::Relaxed);
            }
        }));
        let access = FakeAccess(Arc::new(host));
        let mut result = outcome_of(&run(&transfer, &access, &is_stopped).await);
        result.insert("asked".to_owned(), json!(access.0.asked()));
        case.assert_returns(&result);
    }
}

#[test]
fn its_scripts_are_the_originals() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-transfer-scripts") {
        case.assert_returns(&[READ_SCRIPT, SIZES_SCRIPT, COPY_SCRIPT, WRITE_SCRIPT]);
    }
}

#[test]
fn a_transfer_has_a_name_of_its_own() {
    let (one, other) = (transfer_id(), transfer_id());
    assert_ne!(one, other);
    assert!(
        one.bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    );
}

// From `tests/unit/remote-host-transfer.test.ts`, where the file is on this computer's disk.

const DROPPED: &str = "/drops/movie.bin";
const SIZE: u64 = CHUNK_BYTES * 2 + 1000;

fn dropped() -> (Arc<dyn Disk>, Vec<u8>) {
    let bytes: Vec<u8> = (0..SIZE).map(|index| byte_at(index) % 128).collect();
    let text = String::from_utf8(bytes.clone()).unwrap();
    let files = BTreeMap::from([(DROPPED.to_owned(), text)]);
    (Arc::new(MemoryDisk::new(&files)), bytes)
}

fn fake(replies: Vec<Reply>) -> FakeAccess {
    FakeAccess(Arc::new(FakeHost::new(replies)))
}

fn steps(access: &FakeAccess) -> Vec<String> {
    lock(&access.0.requests)
        .iter()
        .map(|request| request.args[5].clone())
        .collect()
}

#[tokio::test]
async fn sends_a_file_of_this_computer_and_says_how_far_it_is() {
    let (disk, bytes) = dropped();
    let access = fake(vec![Reply::default()]);
    let told = Mutex::new(Vec::new());
    let on_progress = |sent, total| lock(&told).push((sent, total));
    let size = write_host_file_from(
        &access,
        "/home/dev/x",
        disk,
        DROPPED,
        None,
        None,
        Some(&on_progress),
    )
    .await;
    assert_eq!(size, Ok(SIZE));
    assert_eq!(
        *lock(&told),
        [(CHUNK_BYTES, SIZE), (CHUNK_BYTES * 2, SIZE), (SIZE, SIZE)]
    );
    assert_eq!(steps(&access), ["first", "more", "more", "finish"]);
    let requests = lock(&access.0.requests);
    let sent = requests.iter().filter_map(|request| request.stdin.as_ref());
    assert_eq!(
        sent.flat_map(|stdin| STANDARD.decode(stdin).unwrap())
            .collect::<Vec<_>>(),
        bytes
    );
}

#[tokio::test]
async fn a_cancel_is_told_in_its_own_words_and_drops_what_the_host_holds() {
    for (reason, name, message) in [
        (
            HostError::refusal("Upload canceled."),
            "RefusalError",
            "Upload canceled.",
        ),
        (
            HostError::new("other"),
            HOST_TRANSFER_ERROR_NAME,
            "Copying /home/dev/x ran out of time.",
        ),
    ] {
        let (disk, _) = dropped();
        let access = fake(vec![Reply::default()]);
        let is_canceled = AtomicBool::new(false);
        let on_progress = |_, _| is_canceled.store(true, Ordering::Relaxed);
        let stop = || is_canceled.load(Ordering::Relaxed).then(|| reason.clone());
        let sent = write_host_file_from(
            &access,
            "/home/dev/x",
            disk,
            DROPPED,
            Some(&stop),
            None,
            Some(&on_progress),
        );
        let error = sent.await.unwrap_err();
        assert_eq!((error.name(), error.message()), (name, message));
        assert_eq!(steps(&access), ["first", "abort"]);
    }
}

/// A file that says it is longer than it is, as one does that is cut short while it is sent.
struct Shrinking;

impl DiskFile for Shrinking {
    fn size(&mut self) -> std::io::Result<u64> {
        Ok(10)
    }

    fn read_at(&mut self, _offset: u64, _length: u64) -> std::io::Result<Vec<u8>> {
        Ok(vec![0; 4])
    }
}

#[tokio::test]
async fn a_file_that_shrinks_on_the_way_is_not_kept() {
    let access = fake(vec![Reply::default()]);
    let source = Source::File {
        file: Some(Box::new(Shrinking)),
        path: DROPPED,
    };
    let error = write_host_chunks(&access, "/home/dev/x", 10, source, None, None, None)
        .await
        .unwrap_err();
    assert_eq!(
        error.message(),
        "/drops/movie.bin changed while it was being sent."
    );
    assert_eq!(steps(&access), ["abort"]);
}

#[tokio::test]
async fn a_file_that_is_not_there_asks_nothing_of_the_host() {
    let (disk, _) = dropped();
    let access = fake(vec![Reply::default()]);
    let error = write_host_file_from(&access, "/home/dev/x", disk, "/gone", None, None, None)
        .await
        .unwrap_err();
    assert_eq!(
        error.message(),
        "ENOENT: no such file or directory, open '/gone'"
    );
    assert!(access.0.asked().is_empty());
}

//! `src/main/remote/host-transfer.ts`: files to, from and on a host, through `sh` scripts that hold on to
//! the user's home folder. Each script answers in lines that start with `KG:`.

use std::sync::{Arc, Mutex};

use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use base64::engine::{DecodePaddingMode, Engine};
use futures_util::future::try_join_all;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, PathPresence, RemoveFilesResult,
};
use kangentic_remote_link::{Later, connection::system_clock};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::Number;

use crate::disk::{Disk, DiskFile};
use crate::error::{ErrorKind, HostError, Result};
use crate::host_paths::{AgentPaths, RemoteProjectLookup};
use crate::remote_host_service::RemoteHostService;
use crate::{blocking, lock};

/// Three bytes make four of base64, so this many fit in one message to the host.
const CHUNK_BYTES: u64 = 144 * 1024;
const CHUNK_TIMEOUT_MS: f64 = 30_000.0;
const LINE_PREFIX: &str = "KG:";

pub const HOST_NOT_AVAILABLE: &str = "this project's host is not available";
pub const HOST_TRANSFER_ERROR_NAME: &str = "HostTransferError";

/// Runs commands on one host.
pub trait HostCommandAccess: Send + Sync {
    fn run_command(&self, request: HostCommandRequest) -> Later<Result<HostCommandResult>>;
}

/// One host, for code that does not know the service.
pub trait HostAccess: HostCommandAccess {
    fn host_id(&self) -> &str;
    fn path_presence(&self, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>>;
    fn remove_files(&self, paths: Vec<String>) -> Later<Result<RemoveFilesResult>>;
    fn listening_ports(&self) -> Later<Result<Vec<u16>>>;
}

/// `hostAccessOf(service, hostId)`
pub struct ServiceAccess {
    pub service: RemoteHostService,
    pub host_id: String,
}

impl HostCommandAccess for ServiceAccess {
    fn run_command(&self, request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        self.service.run_command(&self.host_id, request)
    }
}

impl HostAccess for ServiceAccess {
    fn host_id(&self) -> &str {
        &self.host_id
    }

    fn path_presence(&self, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        self.service.path_presence(&self.host_id, paths)
    }

    fn remove_files(&self, paths: Vec<String>) -> Later<Result<RemoveFilesResult>> {
        self.service.remove_files(&self.host_id, paths, None)
    }

    fn listening_ports(&self) -> Later<Result<Vec<u16>>> {
        self.service.listening_ports(&self.host_id)
    }
}

/// `None` for a host that is not set up.
pub type HostAccessLookup = Arc<dyn Fn(&str) -> Option<Arc<dyn HostAccess>> + Send + Sync>;

/// Which project is on which host, and the way to each. The original keeps both lookups in module variables.
#[derive(Clone)]
pub struct ProjectHosts {
    pub platform: Platform,
    pub remote_of_project: RemoteProjectLookup,
    pub access: HostAccessLookup,
}

impl ProjectHosts {
    /// `agentPathsForProjectPath(projectPath)`
    #[must_use]
    pub fn paths_of(&self, project_path: &str) -> AgentPaths {
        let remote = (self.remote_of_project)(project_path);
        AgentPaths::for_project(project_path, remote.as_ref(), self.platform)
    }
}

#[cfg(test)]
impl ProjectHosts {
    /// One project on a host, as `fixtures/host-access.ts` has it. `None` is a host that is not set up.
    pub fn for_tests(access: Option<crate::testing::FakeAccess>) -> Self {
        Self {
            platform: Platform::Linux,
            remote_of_project: Arc::new(|path| {
                (path == "/data/shells/lab").then(|| kangentic_shared_types::ProjectRemote {
                    host_id: "host-1".to_owned(),
                    path: "/home/dev/lab".to_owned(),
                })
            }),
            access: Arc::new(move |_| {
                let access = access.clone()?;
                Some(Arc::new(access) as Arc<dyn HostAccess>)
            }),
        }
    }
}

/// An `AbortSignal`, looked at between two chunks. Its reason, once it is aborted.
pub type StopCheck<'a> = &'a (dyn Fn() -> Option<HostError> + Send + Sync);

/// How much was sent, and of how much.
pub type OnProgress<'a> = &'a (dyn Fn(u64, u64) + Send + Sync);

fn transfer_error(message: impl Into<String>) -> HostError {
    HostError::named(HOST_TRANSFER_ERROR_NAME, message)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostFileRead {
    Bytes(Vec<u8>),
    TooLarge(u64),
    Missing,
}

macro_rules! home_check {
    () => {
        r#"home=$(cd "$HOME" 2>/dev/null && pwd -P) || { echo KG:error:no-home; exit 3; }
inside_home() {
  real=$(cd "$1/" 2>/dev/null && pwd -P) || return 1
  case "$real/" in "$home"/*) return 0 ;; *) return 1 ;; esac
}"#
    };
}

macro_rules! guard {
    () => {
        concat!(
            "case \"$1\" in /*) ;; *) echo KG:refused; exit 0 ;; esac\n",
            home_check!()
        )
    };
}

macro_rules! within_check {
    () => {
        r#"inside_within() {
  [ -n "$within" ] && [ -d "$within/" ] || return 0
  top=$(cd "$within/" 2>/dev/null && pwd -P) || return 1
  tail=${within#"${within%/*/*}"/}
  case "$top" in */"$tail") ;; *) return 1 ;; esac
  real=$(cd "$1/" 2>/dev/null && pwd -P) || return 1
  case "$real/" in "$top"/*) return 0 ;; *) return 1 ;; esac
}"#
    };
}

macro_rules! make_parent {
    () => {
        r#"parent=${target%/*}
held=
{ [ -n "$within" ] && [ -d "$within/" ]; } && held=1
probe=$parent
while [ -n "$probe" ] && [ ! -d "$probe/" ]; do probe=${probe%/*}; done
inside_home "$probe" || { echo KG:refused; exit 0; }
[ -z "$held" ] || inside_within "$probe" || { echo KG:refused; exit 0; }
{ [ -L "$target" ] || [ -d "$target" ]; } && { echo KG:refused; exit 0; }
mkdir -p "$parent" || { echo KG:error:no-folder; exit 3; }
inside_home "$parent" || { echo KG:refused; exit 0; }
inside_within "$parent" || { echo KG:refused; exit 0; }"#
    };
}

const READ_SCRIPT: &str = concat!(
    guard!(),
    "\n",
    within_check!(),
    r#"
file=$1; offset=$2; length=$3; max=$4; within=$5
case "$offset$length$max" in ''|*[!0-9]*) echo KG:error:bad-number; exit 3 ;; esac
parent=${file%/*}
[ -d "$parent/" ] || { echo KG:missing; exit 0; }
inside_home "$parent" || { echo KG:refused; exit 0; }
inside_within "$parent" || { echo KG:refused; exit 0; }
[ -L "$file" ] && { echo KG:refused; exit 0; }
[ -f "$file" ] || { echo KG:missing; exit 0; }
size=$(wc -c <"$file" | tr -d ' ')
echo "KG:size:$size"
if [ "$size" -gt "$max" ]; then echo KG:toobig; exit 0; fi
echo "KG:out:$(tail -c +$((offset + 1)) "$file" | head -c "$length" | base64 | tr -d '\n')""#
);

const WRITE_SCRIPT: &str = concat!(
    guard!(),
    "\n",
    within_check!(),
    r#"
target=$1; id=$2; step=$3; size=$4; within=$5
case "$id" in ''|*[!0-9a-z]*) echo KG:error:bad-id; exit 3 ;; esac
case "$size" in ''|*[!0-9]*) echo KG:error:bad-number; exit 3 ;; esac
case "$target/" in */../*|*/./*) echo KG:refused; exit 0 ;; esac
"#,
    make_parent!(),
    r#"
staging="$target.$id.tmp"
case "$step" in
  first) rm -f "$staging"; base64 -d >"$staging" || { rm -f "$staging"; echo KG:error:write; exit 3; } ;;
  more) base64 -d >>"$staging" || { rm -f "$staging"; echo KG:error:write; exit 3; } ;;
  finish)
    written=$(wc -c <"$staging" | tr -d ' ')
    if [ "$written" != "$size" ]; then rm -f "$staging"; echo KG:error:short; exit 3; fi
    mv -f "$staging" "$target" || { rm -f "$staging"; echo KG:error:rename; exit 3; }
    ;;
  abort) rm -f "$staging" ;;
  *) echo KG:error:bad-step; exit 3 ;;
esac
echo KG:ok"#
);

const SIZES_SCRIPT: &str = concat!(
    home_check!(),
    r#"
position=0
for file; do
  position=$((position + 1))
  case "$file" in /*) ;; *) echo "KG:size:$position:-"; continue ;; esac
  if [ -f "$file" ] && [ ! -L "$file" ] && inside_home "${file%/*}"; then echo "KG:size:$position:$(wc -c <"$file" | tr -d ' ')"; else echo "KG:size:$position:-"; fi
done"#
);

const COPY_SCRIPT: &str = concat!(
    guard!(),
    "\n",
    within_check!(),
    r#"
source=$1; target=$2; id=$3; within=$4
case "$target" in /*) ;; *) echo KG:refused; exit 0 ;; esac
case "$id" in ''|*[!0-9a-z]*) echo KG:error:bad-id; exit 3 ;; esac
case "$target/" in */../*|*/./*) echo KG:refused; exit 0 ;; esac
sparent=${source%/*}
[ -d "$sparent/" ] || { echo KG:missing; exit 0; }
inside_home "$sparent" || { echo KG:refused; exit 0; }
[ -L "$source" ] && { echo KG:refused; exit 0; }
[ -f "$source" ] || { echo KG:missing; exit 0; }
"#,
    make_parent!(),
    r#"
staging="$target.$id.tmp"
cp -P "$source" "$staging" || { rm -f "$staging"; echo KG:error:copy; exit 3; }
mv -f "$staging" "$target" || { rm -f "$staging"; echo KG:error:rename; exit 3; }
echo "KG:size:$(wc -c <"$target" | tr -d ' ')"
echo KG:ok"#
);

/// A command with nothing but what every run has.
pub(crate) fn command(file: &str, args: &[&str], timeout_ms: f64) -> HostCommandRequest {
    HostCommandRequest {
        file: file.to_owned(),
        args: args.iter().map(|&arg| arg.to_owned()).collect(),
        cwd: None,
        env: None,
        stdin: None,
        stdin_close_after_reply_id: None,
        timeout_ms: Number::new(timeout_ms),
    }
}

fn script_request(script: &str, args: &[&str]) -> HostCommandRequest {
    let args = [&["-c", script, "kangentic-transfer"], args].concat();
    command("sh", &args, CHUNK_TIMEOUT_MS)
}

/// The script's lines without their prefix. `what` finishes the sentence "The host could not".
async fn ask(access: &dyn HostCommandAccess, request: HostCommandRequest, what: &str) -> Result<Vec<String>> {
    let result = access.run_command(request).await.map_err(|error| {
        transfer_error(format!("The host could not be reached to {what}: {error}")).with_cause(error)
    })?;
    if let Some(error) = result.error.filter(|error| !error.is_empty()) {
        return Err(transfer_error(format!("The host could not {what}: {error}")));
    }
    if result.timed_out {
        return Err(transfer_error(format!("The host took too long to {what}.")));
    }
    let lines: Vec<String> = result
        .stdout
        .split('\n')
        .filter_map(|line| trim(line).strip_prefix(LINE_PREFIX))
        .map(str::to_owned)
        .collect();
    if let Some(failure) = lines.iter().find_map(|line| line.strip_prefix("error:")) {
        return Err(transfer_error(format!("The host could not {what}: {failure}.")));
    }
    if result.code != Some(0) {
        let said = trim(&result.stderr);
        if !said.is_empty() {
            return Err(transfer_error(said));
        }
        let code = result
            .code
            .map_or_else(|| "null".to_owned(), |code| code.to_string());
        return Err(transfer_error(format!(
            "The host could not {what}: its shell exited with {code}."
        )));
    }
    Ok(lines)
}

fn says(lines: &[String], word: &str) -> bool {
    lines.iter().any(|line| line == word)
}

fn refuse_if_refused(lines: &[String], host_path: &str, within: Option<&str>) -> Result<()> {
    if !says(lines, "refused") {
        return Ok(());
    }
    Err(transfer_error(match within.filter(|within| !within.is_empty()) {
        Some(within) => format!(
            "The host refused {host_path}: it is not a plain file inside {within}, so Kangentic did not touch it."
        ),
        None => format!(
            "{host_path} is not a plain file beneath this host's home folder, so Kangentic did not touch it. Copy it into your working folder and use that path."
        ),
    }))
}

fn line_value<'a>(lines: &'a [String], key: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
}

/// `/^\d+$/`. A number past `u64` is no size a file has.
fn size_of(text: &str) -> Option<u64> {
    let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().unwrap_or(u64::MAX))
}

fn size_line(lines: &[String], host_path: &str) -> Result<u64> {
    line_value(lines, "size")
        .and_then(size_of)
        .ok_or_else(|| transfer_error(format!("The host did not say how large {host_path} is.")))
}

fn changed_while_read(host_path: &str) -> HostError {
    transfer_error(format!("{host_path} changed while it was being read."))
}

fn sent_too_little(host_path: &str) -> HostError {
    transfer_error(format!("The host sent less of {host_path} than it said it held."))
}

/// `Buffer.from(text, 'base64')`, which passes over what is no base64 and ends at the first `=`.
fn from_base64(text: &str) -> Vec<u8> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::RequireNone),
    );
    let mut characters: Vec<u8> = text
        .bytes()
        .take_while(|byte| *byte != b'=')
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'+' | b'/' => Some(byte),
            _ => byte.is_ascii_alphanumeric().then_some(byte),
        })
        .collect();
    if characters.len() % 4 == 1 {
        // Six bits, which make no byte.
        characters.pop();
    }
    LENIENT.decode(characters).unwrap_or_default()
}

fn sent_bytes(lines: &[String]) -> Vec<u8> {
    from_base64(line_value(lines, "out").unwrap_or_default())
}

fn read_request(
    host_path: &str,
    offset: u64,
    length: u64,
    max: &str,
    within: Option<&str>,
) -> HostCommandRequest {
    let (offset, length) = (offset.to_string(), length.to_string());
    let mut args = vec![host_path, &offset, &length, max];
    args.extend(within);
    script_request(READ_SCRIPT, &args)
}

/// A whole file of at most `max_bytes`. With `within`, only one inside that folder.
pub async fn read_host_bytes(
    access: &dyn HostCommandAccess,
    host_path: &str,
    max_bytes: u64,
    within: Option<&str>,
) -> Result<HostFileRead> {
    let what = format!("read {host_path}");
    let max = max_bytes.to_string();
    let mut bytes: Vec<u8> = Vec::new();
    let mut expected = None;
    loop {
        let received = bytes.len() as u64;
        let request = read_request(host_path, received, CHUNK_BYTES, &max, within);
        let lines = ask(access, request, &what).await?;
        refuse_if_refused(&lines, host_path, within)?;
        if says(&lines, "missing") {
            return Ok(HostFileRead::Missing);
        }
        let size = size_line(&lines, host_path)?;
        if says(&lines, "toobig") {
            return Ok(HostFileRead::TooLarge(size));
        }
        if expected.is_some_and(|expected| size != expected) {
            return Err(changed_while_read(host_path));
        }
        expected = Some(size);
        let chunk = sent_bytes(&lines);
        bytes.extend_from_slice(&chunk);
        let received = bytes.len() as u64;
        if received == size {
            return Ok(HostFileRead::Bytes(bytes));
        }
        if received > size || chunk.is_empty() {
            return Err(sent_too_little(host_path));
        }
    }
}

/// The size of each file, or `None` for one that is not a plain file beneath the home folder.
pub async fn host_file_sizes(
    access: &dyn HostCommandAccess,
    host_paths: &[String],
) -> Result<Vec<Option<u64>>> {
    if host_paths.is_empty() {
        return Ok(Vec::new());
    }
    let paths: Vec<&str> = host_paths.iter().map(String::as_str).collect();
    let request = script_request(SIZES_SCRIPT, &paths);
    let lines = ask(access, request, "check which files it holds").await?;
    let sizes: Vec<_> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("size:"))
        .map(|answer| answer.split(':').nth(1).and_then(size_of))
        .collect();
    if sizes.len() != host_paths.len() {
        return Err(transfer_error(
            "The host answered about a different number of files than it was asked about.",
        ));
    }
    Ok(sizes)
}

/// `Number.MAX_SAFE_INTEGER`
const NO_SIZE_LIMIT: &str = "9007199254740991";
const RANGE_CONCURRENCY: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRange {
    /// The whole file's.
    pub size: u64,
    pub bytes: Vec<u8>,
}

/// A part of a file, or `None` when it is not there. A part past the end is shorter.
pub async fn read_host_range(
    access: &dyn HostCommandAccess,
    host_path: &str,
    offset: u64,
    length: u64,
    within: Option<&str>,
) -> Result<Option<HostRange>> {
    let what = &format!("read {host_path}");
    let ask_chunk = async |offset: u64, length: u64| -> Result<Option<HostRange>> {
        let request = read_request(host_path, offset, length, NO_SIZE_LIMIT, within);
        let lines = ask(access, request, what).await?;
        refuse_if_refused(&lines, host_path, within)?;
        if says(&lines, "missing") {
            return Ok(None);
        }
        let size = size_line(&lines, host_path)?;
        let bytes = sent_bytes(&lines);
        Ok(Some(HostRange { size, bytes }))
    };
    let Some(mut read) = ask_chunk(offset, length.min(CHUNK_BYTES)).await? else {
        return Ok(None);
    };
    let end = offset.saturating_add(length).min(read.size);
    let rest = offset + read.bytes.len() as u64;
    if offset >= read.size || end <= rest {
        return Ok(Some(read));
    }
    let starts: Vec<u64> = (rest..end)
        .step_by(usize::try_from(CHUNK_BYTES).unwrap_or(usize::MAX))
        .collect();
    let chunks = Mutex::new(vec![Vec::new(); starts.len()]);
    let next = Mutex::new(starts.iter().enumerate());
    let take = || lock(&next).next();
    let work = async || -> Result<()> {
        while let Some((index, &start)) = take() {
            let chunk = ask_chunk(start, CHUNK_BYTES.min(end - start)).await?;
            let chunk = chunk.filter(|chunk| chunk.size == read.size);
            lock(&chunks)[index] = chunk.ok_or_else(|| changed_while_read(host_path))?.bytes;
        }
        Ok(())
    };
    try_join_all((0..RANGE_CONCURRENCY.min(starts.len())).map(|_| work())).await?;
    let chunks = chunks.into_inner().unwrap_or_default();
    read.bytes.extend(chunks.into_iter().flatten());
    if read.bytes.len() as u64 != end - offset {
        return Err(sent_too_little(host_path));
    }
    Ok(Some(read))
}

const HOST_COPY_BYTES_PER_SECOND: f64 = 20.0 * 1024.0 * 1024.0;

/// Copies a file on the host, and gives the copy's size. `size_hint` is for how long it may take.
pub async fn copy_host_file(
    access: &dyn HostCommandAccess,
    source_path: &str,
    target_path: &str,
    size_hint: u64,
    within: Option<&str>,
) -> Result<u64> {
    let what = format!("copy {source_path}");
    let args = [
        source_path,
        target_path,
        &transfer_id(),
        within.unwrap_or_default(),
    ];
    let mut request = script_request(COPY_SCRIPT, &args);
    let copying_ms = (size_hint as f64 / HOST_COPY_BYTES_PER_SECOND * 1000.0).ceil();
    request.timeout_ms = Number::new(CHUNK_TIMEOUT_MS + copying_ms);
    let lines = ask(access, request, &what).await?;
    refuse_if_refused(&lines, source_path, within)?;
    if says(&lines, "missing") {
        return Err(transfer_error(format!("{source_path} is not on the host.")));
    }
    let size = line_value(&lines, "size")
        .and_then(size_of)
        .filter(|_| says(&lines, "ok"));
    size.ok_or_else(|| transfer_error(format!("The host did not finish when asked to {what}.")))
}

/// Names the file a transfer writes to until it is whole: the time and six more digits, all in base 36.
fn transfer_id() -> String {
    let digits = |mut number: u64, at_least: usize| {
        let mut digits = Vec::new();
        while number > 0 || digits.len() < at_least {
            digits.push(char::from_digit((number % 36) as u32, 36).unwrap_or('0'));
            number /= 36;
        }
        digits.into_iter().rev().collect::<String>()
    };
    let random = uuid::Uuid::new_v4().as_u64_pair().0 % 36_u64.pow(6);
    format!("{}{}", digits(system_clock()(), 1), digits(random, 6))
}

enum Source<'a> {
    Bytes(&'a [u8]),
    File {
        /// `None` while a read is under way.
        file: Option<Box<dyn DiskFile>>,
        path: &'a str,
    },
}

impl Source<'_> {
    async fn chunk(&mut self, offset: u64, length: u64) -> Result<Vec<u8>> {
        match self {
            Source::Bytes(bytes) => {
                let bounds = usize::try_from(offset)
                    .ok()
                    .zip(usize::try_from(offset + length).ok());
                let chunk = bounds.and_then(|(start, end)| bytes.get(start..end));
                Ok(chunk.unwrap_or_default().to_vec())
            }
            Source::File { file, path } => {
                let Some(mut open) = file.take() else {
                    return Err(transfer_error(format!("{path} is not open.")));
                };
                let (open, read) = blocking(move || {
                    let read = open.read_at(offset, length);
                    (open, read)
                })
                .await;
                *file = Some(open);
                let chunk = read.map_err(|error| HostError::file(&error, "read", path))?;
                if chunk.len() as u64 != length {
                    return Err(transfer_error(format!("{path} changed while it was being sent.")));
                }
                Ok(chunk)
            }
        }
    }
}

/// Writes a file on the host. It takes the place of an older one only once it is whole.
pub async fn write_host_bytes(
    access: &dyn HostCommandAccess,
    host_path: &str,
    bytes: &[u8],
    stop: Option<StopCheck<'_>>,
    within: Option<&str>,
) -> Result<()> {
    let total = bytes.len() as u64;
    write_host_chunks(access, host_path, total, Source::Bytes(bytes), stop, within, None).await
}

/// Sends a file of this computer in chunks, so it is never whole in memory. Gives its size.
pub async fn write_host_file_from(
    access: &dyn HostCommandAccess,
    host_path: &str,
    disk: Arc<dyn Disk>,
    local_path: &str,
    stop: Option<StopCheck<'_>>,
    within: Option<&str>,
    on_progress: Option<OnProgress<'_>>,
) -> Result<u64> {
    let path = local_path.to_owned();
    let opened = blocking(move || {
        let mut file = disk.open_to_read(&path)?;
        file.size().map(|size| (file, size))
    });
    let (file, size) = opened
        .await
        .map_err(|error| HostError::file(&error, "open", local_path))?;
    let source = Source::File {
        file: Some(file),
        path: local_path,
    };
    write_host_chunks(access, host_path, size, source, stop, within, on_progress).await?;
    Ok(size)
}

async fn write_host_chunks(
    access: &dyn HostCommandAccess,
    host_path: &str,
    total: u64,
    source: Source<'_>,
    stop: Option<StopCheck<'_>>,
    within: Option<&str>,
    on_progress: Option<OnProgress<'_>>,
) -> Result<()> {
    let check_stop = || match stop.and_then(|stop| stop()) {
        None => Ok(()),
        Some(reason) if reason.kind == ErrorKind::Refusal => Err(reason),
        Some(_) => Err(transfer_error(format!("Copying {host_path} ran out of time."))),
    };
    check_stop()?;
    let (id, size) = (transfer_id(), total.to_string());
    let request = |step: &str| {
        let mut args = vec![host_path, &id, step, &size];
        args.extend(within);
        script_request(WRITE_SCRIPT, &args)
    };
    let mut source = source;
    let sending = async {
        let what = format!("write {host_path}");
        let mut sent = 0;
        // An empty file is one empty chunk.
        while sent == 0 || sent < total {
            check_stop()?;
            let chunk = source.chunk(sent, CHUNK_BYTES.min(total - sent)).await?;
            let mut request = request(if sent == 0 { "first" } else { "more" });
            request.stdin = Some(STANDARD.encode(&chunk));
            let lines = ask(access, request, &what).await?;
            refuse_if_refused(&lines, host_path, within)?;
            sent += chunk.len() as u64;
            if let Some(on_progress) = on_progress {
                on_progress(sent, total);
            }
            if total == 0 {
                break;
            }
        }
        let lines = ask(access, request("finish"), &what).await?;
        refuse_if_refused(&lines, host_path, within)
    };
    let outcome = sending.await;
    if outcome.is_err() {
        // The host clears the part it holds. When that fails too, the first error is the one to tell.
        let _ = access.run_command(request("abort")).await;
    }
    outcome
}

/// Variables for a command, in this order.
pub(crate) type HostVariables = IndexMap<String, String>;

#[cfg(test)]
mod tests;

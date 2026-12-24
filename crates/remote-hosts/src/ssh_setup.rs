//! `src/main/remote/ssh-setup.ts`: the steps that add a host. Which host an address means, the key the host
//! shows, and in [`keys`] the key this app signs in with.
//!
//! Every step runs the user's own `ssh` or `ssh-keygen`, whose words an error carries.

use std::fmt;
use std::io;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use base64::Engine;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD_NO_PAD};
use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_remote_link::Later;
use kangentic_remote_link::link::ssh_run::{CollectRunLimits, SshRunResult, collect_run};
use kangentic_remote_link::process::{ProgramEnv, ProgramInput, ProgramStart, ProgramStarter};
use kangentic_shared_domain::js::{is_space, trim};
use kangentic_shared_types::SshClientStatus;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::blocking;
use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::ssh_client::{assert_safe_destination, native_path_from_ssh};

pub mod keys;

/// The most each of a program's two outputs may print.
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// `0o700`: only its owner may read or run it.
pub(crate) const OWNER_ONLY_PROGRAM: u32 = 0o700;
/// `0o600`: only its owner may read it.
const OWNER_ONLY_FILE: u32 = 0o600;

/// One run of `ssh`, `ssh-keygen` or `icacls`. It gets no input.
#[derive(Clone, PartialEq, Eq)]
pub struct ProgramRun {
    pub program: String,
    pub args: Vec<String>,
    /// Its whole environment, which is the only place a password is in.
    pub env: Environment,
    pub timeout: Duration,
}

impl fmt::Debug for ProgramRun {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = formatter.debug_struct("ProgramRun");
        let shown = shown.field("program", &self.program).field("args", &self.args);
        shown.finish_non_exhaustive()
    }
}

/// Runs a program to its end. A failing exit code is an answer: it fails only when the program did not start.
/// The code is `None` for a program that was stopped.
pub type RunProgram = Arc<dyn Fn(ProgramRun) -> Later<Result<SshRunResult>> + Send + Sync>;

/// `runProgram`, the real [`RunProgram`]
#[must_use]
pub fn run_program(programs: Arc<dyn ProgramStarter>) -> RunProgram {
    Arc::new(move |run| {
        let started = programs.start(ProgramStart {
            program: run.program,
            args: run.args,
            folder: None,
            env: run.env,
            input: ProgramInput::Written,
            reads_output: true,
            leads_group: false,
        });
        Box::pin(async move {
            let program = started?;
            // On Windows `ssh` does not end before its input does.
            if let Some(input) = &program.input {
                input.end();
            }
            let limits = CollectRunLimits {
                timeout: (!run.timeout.is_zero()).then_some(run.timeout),
                max_output_bytes: Some(MAX_OUTPUT_BYTES),
            };
            let run = collect_run(program, limits).await?;
            Ok(SshRunResult {
                code: run.code.filter(|_| run.stopped.is_none()),
                stdout: run.stdout,
                stderr: run.stderr,
            })
        })
    })
}

/// The login name of whoever runs this app.
pub type UserName = Arc<dyn Fn() -> Result<String> + Send + Sync>;

/// `os.userInfo().username`, the real [`UserName`]
#[must_use]
pub fn system_user_name() -> UserName {
    Arc::new(|| whoami::username().map_err(|error| HostError::new(error.to_string())))
}

/// The steps, with what they need of this computer.
#[derive(Clone)]
pub struct SshSetup {
    pub ssh_path: String,
    pub ssh_keygen_path: String,
    /// Options for every `ssh`, before the step's own.
    pub ssh_options: Vec<String>,
    pub run: RunProgram,
    pub disk: Arc<dyn Disk>,
    /// `process.env`
    pub environment: ProgramEnv,
    pub user_name: UserName,
    /// Where this app keeps its settings, and the keys of each host.
    pub config_directory: String,
    pub temporary_directory: String,
    pub home_directory: String,
    pub platform: Platform,
}

/// A program this app writes for `ssh` to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramFile {
    pub file_name: &'static str,
    pub content: String,
}

/// A name nothing has yet, for a folder that lives as long as one step.
pub(crate) fn scratch_folder(platform: Platform, temporary_directory: &str, purpose: &str) -> String {
    let random = uuid::Uuid::new_v4().simple().to_string();
    let name = format!("kangentic-{purpose}-{}", &random[..12]);
    platform.join(&[temporary_directory, &name])
}

/// The words of a program that said no: what it printed, or else these.
pub(crate) fn words_or(printed: &str, otherwise: &str) -> String {
    match trim(printed) {
        "" => otherwise.to_owned(),
        words => words.to_owned(),
    }
}

/// `text.split(/\r?\n/)`
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let (line, after) = match text.split_once('\n') {
            Some((line, after)) => (line.strip_suffix('\r').unwrap_or(line), Some(after)),
            None => (text, None),
        };
        rest = after;
        Some(line)
    })
}

/// The host an address means, as `ssh -G` tells it with the user's own config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTarget {
    pub hostname: String,
    pub port: u32,
    pub user: Option<String>,
    /// The first file `ssh` looks for the host's key in.
    pub user_known_hosts_file: String,
}

/// # Errors
/// When the text names no host.
pub fn parse_ssh_config_dump(text: &str, home_directory: &str, platform: Platform) -> Result<ResolvedTarget> {
    let value = |name: &str| {
        let entries = lines(text).filter_map(|line| line.split_once(' '));
        let mut values = entries.filter(|(key, _)| !key.is_empty() && *key == name);
        values.next().map(|(_, value)| trim(value))
    };
    let Some(hostname) = value("hostname").filter(|hostname| !hostname.is_empty()) else {
        return Err(HostError::refusal(
            "ssh did not say which host that address means.",
        ));
    };
    let files = value("userknownhostsfile").unwrap_or("~/.ssh/known_hosts");
    let first_file = files.split(is_space).next().unwrap_or_default();
    let port = value("port").and_then(|port| port.parse().ok());
    Ok(ResolvedTarget {
        hostname: hostname.to_owned(),
        port: port.filter(|port| *port != 0).unwrap_or(22),
        user: value("user").map(str::to_owned),
        user_known_hosts_file: native_path_from_ssh(
            &expand_home(first_file, home_directory, platform),
            platform,
        ),
    })
}

fn expand_home(file_path: &str, home_directory: &str, platform: Platform) -> String {
    if file_path == "~" {
        return home_directory.to_owned();
    }
    match file_path
        .strip_prefix("~/")
        .or_else(|| file_path.strip_prefix(r"~\"))
    {
        Some(rest) => platform.join(&[home_directory, rest]),
        None => file_path.to_owned(),
    }
}

/// How `known_hosts` names a host: with its port when that is not 22.
#[must_use]
pub fn known_hosts_token(hostname: &str, port: u32) -> String {
    if port == 22 {
        hostname.to_owned()
    } else {
        format!("[{hostname}]:{port}")
    }
}

/// The key a host showed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyProbe {
    pub hostname: String,
    pub port: u32,
    pub key_type: String,
    pub fingerprint: String,
    /// The line that trusts it.
    pub known_hosts_line: String,
}

/// `Buffer.from(text, 'base64')`: either alphabet, up to the first `=`, passing over anything else.
pub(crate) fn decode_base64(text: &str) -> Vec<u8> {
    const FORGIVING: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let digit = |character| match character {
        '-' => Some('+'),
        '_' => Some('/'),
        '+' | '/' | 'A'..='Z' | 'a'..='z' | '0'..='9' => Some(character),
        _ => None,
    };
    let mut digits: String = text
        .chars()
        .take_while(|character| *character != '=')
        .filter_map(digit)
        .collect();
    if digits.len() % 4 == 1 {
        digits.pop();
    }
    FORGIVING.decode(digits).unwrap_or_default()
}

/// A key's fingerprint, as `ssh-keygen -l` prints it.
#[must_use]
pub fn fingerprint_of(base64_key: &str) -> String {
    let digest = Sha256::digest(decode_base64(base64_key));
    format!("SHA256:{}", STANDARD_NO_PAD.encode(digest))
}

/// The lines that hold a key, each split into its words.
fn known_hosts_entries(text: &str) -> impl Iterator<Item = Vec<&str>> {
    lines(text)
        .map(|line| {
            trim(line)
                .split(is_space)
                .filter(|word| !word.is_empty())
                .collect()
        })
        .filter(|words: &Vec<&str>| words.len() >= 3 && !words[0].starts_with(['#', '@']))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownHostsEntry {
    pub host_field: String,
    pub key_type: String,
    pub base64: String,
}

/// The last line for this host. Without one it is the last line of all: behind a jump host that is the key of
/// the host at the end.
#[must_use]
pub fn pick_known_hosts_entry(text: &str, token: &str) -> Option<KnownHostsEntry> {
    let entries: Vec<_> = known_hosts_entries(text).collect();
    let matched = entries
        .iter()
        .rfind(|words| words[0].split(',').any(|name| name == token));
    let chosen = matched.or(entries.last())?;
    Some(KnownHostsEntry {
        host_field: matched.map_or(chosen[0], |_| token).to_owned(),
        key_type: chosen[1].to_owned(),
        base64: chosen[2].to_owned(),
    })
}

impl SshSetup {
    /// A look at the disk, which blocks. `call` and `path` are what Node names in the error.
    pub(crate) async fn on_disk<T: Send + 'static>(
        &self,
        call: &str,
        path: &str,
        work: impl FnOnce(&dyn Disk, &str) -> io::Result<T> + Send + 'static,
    ) -> Result<T> {
        let (disk, asked) = (self.disk.clone(), path.to_owned());
        let done = blocking(move || work(&*disk, &asked)).await;
        done.map_err(|error| HostError::file(&error, call, path))
    }

    /// `fs.rm(path, { force: true })`
    async fn remove_file(&self, path: &str) -> Result<()> {
        let remove = |disk: &dyn Disk, path: &str| match disk.remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        };
        self.on_disk("unlink", path, remove).await
    }

    /// Runs the program with this app's environment and the variables on top.
    async fn run(
        &self,
        program: &str,
        args: Vec<String>,
        variables: &[(&str, &str)],
        timeout_ms: u64,
    ) -> Result<SshRunResult> {
        let variables = variables.iter().map(|(name, value)| (*name, Some(*value)));
        let run = ProgramRun {
            program: program.to_owned(),
            args,
            env: child_process_env_over(&(self.environment)(), variables),
            timeout: Duration::from_millis(timeout_ms),
        };
        (self.run)(run).await
    }

    /// Runs `ssh` with the options every run of it has, then these.
    pub(crate) async fn ssh(
        &self,
        args: &[&str],
        variables: &[(&str, &str)],
        timeout_ms: u64,
    ) -> Result<SshRunResult> {
        let own = args.iter().map(|argument| (*argument).to_owned());
        let args = self.ssh_options.iter().cloned().chain(own).collect();
        self.run(&self.ssh_path, args, variables, timeout_ms).await
    }

    async fn keygen(&self, args: &[&str], timeout_ms: u64) -> Result<SshRunResult> {
        let args = args.iter().map(|argument| (*argument).to_owned()).collect();
        self.run(&self.ssh_keygen_path, args, &[], timeout_ms).await
    }

    /// Whether there is an `ssh` to run, and which.
    pub async fn detect_ssh_client(&self) -> SshClientStatus {
        // Without the options, which the original leaves out here too.
        match self.run(&self.ssh_path, vec!["-V".to_owned()], &[], 10_000).await {
            Ok(result) => {
                let printed = if result.stderr.is_empty() {
                    &result.stdout
                } else {
                    &result.stderr
                };
                let version = lines(trim(printed)).next().filter(|line| !line.is_empty());
                SshClientStatus {
                    found: true,
                    version: version.map(str::to_owned),
                    error: None,
                }
            }
            Err(error) => SshClientStatus {
                found: false,
                version: None,
                error: Some(error.message().to_owned()),
            },
        }
    }

    /// # Errors
    /// When the address is no address, or `ssh` cannot read it.
    pub async fn resolve_target(&self, destination: &str) -> Result<ResolvedTarget> {
        assert_safe_destination(destination)?;
        let result = self.ssh(&["-G", destination], &[], 15_000).await?;
        if result.code != Some(0) {
            let words = words_or(&result.stderr, "ssh could not read that address.");
            return Err(HostError::refusal(words));
        }
        parse_ssh_config_dump(&result.stdout, &self.home_directory, self.platform)
    }

    /// Asks a host for its key, with a connection that signs in with nothing. The user's own files stay as
    /// they are.
    ///
    /// # Errors
    /// When the host could not be reached.
    pub async fn probe_host_key(&self, destination: &str) -> Result<HostKeyProbe> {
        let target = self.resolve_target(destination).await?;
        self.probe_key_of(destination, &target).await
    }

    async fn probe_key_of(&self, destination: &str, target: &ResolvedTarget) -> Result<HostKeyProbe> {
        let scratch = scratch_folder(self.platform, &self.temporary_directory, "probe");
        let make = |disk: &dyn Disk, path: &str| disk.create_private_directories(path);
        self.on_disk("mkdir", &scratch, make).await?;
        let probed = self.probe_into(destination, target, &scratch).await;
        // What is left behind is an empty folder, or a key every client of the host is shown.
        let _ = self
            .on_disk("rm", &scratch, |disk, path| disk.remove_tree(path))
            .await;
        probed
    }

    async fn probe_into(
        &self,
        destination: &str,
        target: &ResolvedTarget,
        scratch: &str,
    ) -> Result<HostKeyProbe> {
        let known = self.platform.join(&[scratch, "known_hosts"]);
        // `ssh` splits the value of this option at a space.
        let known_option = if known.contains(is_space) {
            format!("\"{known}\"")
        } else {
            known.clone()
        };
        let args = [
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=no",
            "-o",
            &format!("UserKnownHostsFile={known_option}"),
            "-o",
            &format!("GlobalKnownHostsFile={known_option}"),
            "-o",
            "HashKnownHosts=no",
            "-o",
            "PreferredAuthentications=none",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "LogLevel=ERROR",
            destination,
            "exit",
        ];
        self.ssh(&args, &[], 30_000).await?;
        let read = self
            .on_disk("open", &known, |disk, path| disk.read_text(path))
            .await;
        let token = known_hosts_token(&target.hostname, target.port);
        let Some(entry) = pick_known_hosts_entry(&read.unwrap_or_default(), &token) else {
            let port = match target.port {
                22 => String::new(),
                port => format!(":{port}"),
            };
            return Err(HostError::refusal(format!(
                "Could not reach {}{port} to read its key. Check the address and that the host is on.",
                target.hostname
            )));
        };
        Ok(HostKeyProbe {
            hostname: target.hostname.clone(),
            port: target.port,
            fingerprint: fingerprint_of(&entry.base64),
            known_hosts_line: format!("{} {} {}", entry.host_field, entry.key_type, entry.base64),
            key_type: entry.key_type,
        })
    }

    /// Asks the host again, and trusts its key when it is still the one the user was shown.
    ///
    /// # Errors
    /// When the host shows another key, or the file of known hosts cannot be written.
    pub async fn trust_host_key(&self, destination: &str, shown_fingerprint: &str) -> Result<HostKeyProbe> {
        let (target, probe) = self
            .probe_shown_key(destination, shown_fingerprint, "trusted")
            .await?;
        self.record_known_hosts_line(&target, &probe.known_hosts_line)
            .await?;
        Ok(probe)
    }

    /// Trusts a host's new key in place of its old one.
    ///
    /// # Errors
    /// When the host shows another key than the user was shown, or the file cannot be changed.
    pub async fn replace_host_key(&self, destination: &str, shown_fingerprint: &str) -> Result<HostKeyProbe> {
        let (target, probe) = self
            .probe_shown_key(destination, shown_fingerprint, "changed")
            .await?;
        let recorded_host = probe.known_hosts_line.split(' ').next().unwrap_or_default();
        self.remove_recorded_key(&target, recorded_host).await?;
        self.record_known_hosts_line(&target, &probe.known_hosts_line)
            .await?;
        Ok(probe)
    }

    async fn probe_shown_key(
        &self,
        destination: &str,
        shown_fingerprint: &str,
        not_done: &str,
    ) -> Result<(ResolvedTarget, HostKeyProbe)> {
        let target = self.resolve_target(destination).await?;
        let probe = self.probe_key_of(destination, &target).await?;
        if probe.fingerprint != shown_fingerprint {
            return Err(HostError::refusal(format!(
                "The host presented a different key than the one you were shown, so nothing was {not_done}. Try again, and compare the fingerprint."
            )));
        }
        Ok((target, probe))
    }

    async fn record_known_hosts_line(&self, target: &ResolvedTarget, known_hosts_line: &str) -> Result<()> {
        let file = &target.user_known_hosts_file;
        let make = |disk: &dyn Disk, path: &str| disk.create_private_directories(path);
        self.on_disk("mkdir", &self.platform.dirname(file), make).await?;
        // A file that cannot be read counts as empty, as in the original. The line is only added to it.
        let read = self
            .on_disk("open", file, |disk, path| disk.read_text(path))
            .await;
        let existing = read.unwrap_or_default();
        if lines(&existing).any(|line| trim(line) == known_hosts_line) {
            return Ok(());
        }
        let has_open_line = !existing.is_empty() && !existing.ends_with('\n');
        let separator = if has_open_line { "\n" } else { "" };
        let added = format!("{separator}{known_hosts_line}\n");
        let add =
            move |disk: &dyn Disk, path: &str| disk.append_with_mode(path, added.as_bytes(), OWNER_ONLY_FILE);
        self.on_disk("open", file, add).await
    }

    /// # Errors
    /// When `ssh-keygen` cannot remove it. A key that was not there is fine.
    pub async fn forget_host_key(&self, destination: &str) -> Result<()> {
        let target = self.resolve_target(destination).await?;
        let recorded_host = known_hosts_token(&target.hostname, target.port);
        self.remove_recorded_key(&target, &recorded_host).await
    }

    async fn remove_recorded_key(&self, target: &ResolvedTarget, recorded_host: &str) -> Result<()> {
        static NOT_FOUND: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("not found", "i"));
        let args = ["-R", recorded_host, "-f", &target.user_known_hosts_file];
        let result = self.keygen(&args, 15_000).await?;
        if result.code != Some(0) && !NOT_FOUND.is_match(&format!("{}{}", result.stdout, result.stderr)) {
            let words = words_or(&result.stderr, "ssh-keygen could not remove the old key.");
            return Err(HostError::refusal(words));
        }
        Ok(())
    }

    /// The fingerprint of the key the user trusted before. `None` when there is none, or nothing could tell.
    pub async fn read_recorded_fingerprint(&self, destination: &str) -> Option<String> {
        let target = self.resolve_target(destination).await.ok()?;
        let token = known_hosts_token(&target.hostname, target.port);
        let args = ["-F", &token, "-f", &target.user_known_hosts_file];
        let result = self.keygen(&args, 15_000).await.ok()?;
        if result.code != Some(0) {
            return None;
        }
        let entry = known_hosts_entries(&result.stdout).next()?;
        Some(fingerprint_of(entry[2]))
    }
}

#[cfg(test)]
pub(crate) mod tests;

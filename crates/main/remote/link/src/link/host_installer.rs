//! Puts the helper on a host, or finds that it is there already.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_shared_domain::js::{SPACE, trim};
use regex::Regex;

use super::ssh_run::{SshInput, SshRunOptions, SshRunResult, SshRunner, posix_shell_command};
use crate::Later;
use crate::error::RemoteError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostArch {
    X64,
    Arm64,
}

impl HostArch {
    /// From what `uname -m` prints.
    fn of_machine(machine: &str) -> Option<Self> {
        match machine {
            "x86_64" | "amd64" => Some(Self::X64),
            "aarch64" | "arm64" => Some(Self::Arm64),
            _ => None,
        }
    }

    const fn shown(self) -> &'static str {
        match self {
            Self::X64 => "x86_64",
            Self::Arm64 => "arm64",
        }
    }
}

/// Gets the archive ready, such as by a download. It runs only when the archive is about to be sent.
pub type PrepareAsset = Arc<dyn Fn() -> Later<Result<(), RemoteError>> + Send + Sync>;

/// The helper for one kind of CPU, as an archive on this computer.
#[derive(Clone)]
pub struct HostAsset {
    pub version: String,
    /// In lowercase hex.
    pub sha256: String,
    pub arch: HostArch,
    pub file_path: PathBuf,
    pub prepare: Option<PrepareAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledHost {
    /// Where the helper is on the host.
    pub directory: String,
    /// What `ssh` runs to reach it.
    pub relay_command: String,
    /// False when it was there already.
    pub installed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostInstallErrorCode {
    UnsupportedOs,
    UnsupportedArch,
    UnsupportedLibc,
    Checksum,
    Failed,
}

impl HostInstallErrorCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedOs => "unsupported-os",
            Self::UnsupportedArch => "unsupported-arch",
            Self::UnsupportedLibc => "unsupported-libc",
            Self::Checksum => "checksum",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostInstallStep {
    Asset,
    Probe,
    Install,
}

impl HostInstallStep {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Probe => "probe",
            Self::Install => "install",
        }
    }
}

/// Why the helper cannot be on this host, in words for the person who added it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct HostInstallError {
    pub code: HostInstallErrorCode,
    pub message: String,
    pub step: HostInstallStep,
    /// How the `ssh` of that step ended. 1 to 254 is what its script exited with, 255 is ssh's own failure, and any
    /// other number is an `ssh` that died.
    pub exit_code: Option<i64>,
    /// The kind of CPU of a host for which no archive was there, when it is one the app has a program for.
    pub host_arch: Option<HostArch>,
}

impl HostInstallError {
    /// The `name` of the original's error.
    pub const NAME: &str = "HostInstallError";
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InstallHostError {
    #[error(transparent)]
    Refused(#[from] HostInstallError),
    /// `ssh` could not be started, or the archive could not be got ready.
    #[error(transparent)]
    Other(#[from] RemoteError),
}

/// The oldest glibc the helper runs on.
const MIN_GLIBC: (f64, f64) = (2.0, 28.0);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// What the install script ends with when the upload is damaged.
const CHECKSUM_EXIT_CODE: i64 = 65;
const PROBE_SCRIPT: &str =
    r#"uname -s; uname -m; echo "$HOME"; getconf GNU_LIBC_VERSION 2>/dev/null || echo none"#;

fn refuse(
    code: HostInstallErrorCode,
    step: HostInstallStep,
    exit_code: Option<i64>,
    message: impl Into<String>,
) -> HostInstallError {
    HostInstallError {
        code,
        message: message.into(),
        step,
        exit_code,
        host_arch: None,
    }
}

/// `/^[0-9A-Za-z][0-9A-Za-z._-]*$/`, so a version can stand in a script as it is.
fn is_plain_version(version: &str) -> bool {
    version.starts_with(|first: char| first.is_ascii_alphanumeric())
        && version
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "._-".contains(character))
}

/// `/^[0-9a-f]{64}$/`
fn is_sha256(checksum: &str) -> bool {
    checksum.len() == 64
        && checksum
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate(asset: &HostAsset) -> Result<(), HostInstallError> {
    let refuse = |message| {
        refuse(
            HostInstallErrorCode::Failed,
            HostInstallStep::Asset,
            None,
            message,
        )
    };
    if !is_plain_version(&asset.version) {
        let message = format!(
            "The host version \"{}\" is not a plain version string.",
            asset.version
        );
        return Err(refuse(message));
    }
    if !is_sha256(&asset.sha256) {
        let message = "The host asset checksum is not a SHA-256 in lowercase hex.";
        return Err(refuse(message.to_owned()));
    }
    Ok(())
}

fn is_new_enough_glibc(text: &str) -> bool {
    static GLIBC: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(&format!(r"glibc{SPACE}+([0-9]+)\.([0-9]+)")).ok());
    let found = GLIBC.as_ref().and_then(|pattern| pattern.captures(text));
    let number = |index: usize| found.as_ref()?.get(index)?.as_str().parse::<f64>().ok();
    match (number(1), number(2)) {
        (Some(major), Some(minor)) => {
            major > MIN_GLIBC.0 || (major == MIN_GLIBC.0 && minor >= MIN_GLIBC.1)
        }
        _ => false,
    }
}

/// Unpacks the upload beside the version folder, and moves it into place only once it is whole and verified.
fn install_script(version: &str, sha256: &str) -> Result<String, RemoteError> {
    let version = format!(r#"version="{version}""#);
    let expected = format!(r#"expected="{sha256}""#);
    let lines = [
        "set -e",
        "umask 077",
        r#"base="$HOME/.kangentic/host""#,
        r#"mkdir -p "$base""#,
        &version,
        &expected,
        r#"upload="$base/$version.upload""#,
        r#"cleanup() { rm -f "$upload"; rm -rf "$base/$version.partial"; }"#,
        "trap cleanup EXIT",
        r#"cat > "$upload""#,
        r#"actual=$(sha256sum "$upload" | cut -d" " -f1)"#,
        r#"if [ "$actual" != "$expected" ]; then echo "checksum mismatch: expected $expected, got $actual" >&2; exit 65; fi"#,
        r#"rm -rf "$base/$version.partial""#,
        r#"mkdir -p "$base/$version.partial""#,
        r#"tar -xzf "$upload" -C "$base/$version.partial""#,
        r#"rm -f "$upload""#,
        r#"chmod 755 "$base/$version.partial/node/bin/node""#,
        r#"find "$base/$version.partial/app" -type f "(" -name "*.node" -o -name spawn-helper ")" -exec chmod 755 {} +"#,
        r#"test -x "$base/$version.partial/node/bin/node""#,
        r#"test -f "$base/$version.partial/app/host.js""#,
        r#"echo "$expected" > "$base/$version.partial/.sha256""#,
        r#"touch "$base/$version.partial/.complete""#,
        r#"rm -rf "$base/$version""#,
        r#"mv "$base/$version.partial" "$base/$version""#,
    ];
    posix_shell_command(&lines.join("; "))
}

/// What a failed command printed, or how `ssh` ended when it printed nothing.
fn why(run: &SshRunResult) -> String {
    match (trim(&run.stderr), run.code) {
        ("", Some(code)) => format!("ssh exited with {code}"),
        ("", None) => "ssh exited with null".to_owned(),
        (said, _) => said.to_owned(),
    }
}

struct ProbedHost<'a> {
    asset: &'a HostAsset,
    home: String,
}

/// Look at the host, and pick the asset that runs there.
async fn probe<'a>(
    run: &SshRunner,
    assets: &'a [HostAsset],
) -> Result<ProbedHost<'a>, InstallHostError> {
    let probed = run(posix_shell_command(PROBE_SCRIPT)?, SshRunOptions::default()).await?;
    if probed.code != Some(0) {
        let message = format!("Could not read the host's details: {}", why(&probed));
        let failed = HostInstallErrorCode::Failed;
        return Err(refuse(failed, HostInstallStep::Probe, probed.code, message).into());
    }
    let refuse =
        |code, message: String| Err(refuse(code, HostInstallStep::Probe, None, message).into());
    let mut lines = probed.stdout.split('\n').map(trim);
    let mut line = || lines.next().unwrap_or_default();
    let (system, machine, home, libc) = (line(), line(), line(), line());
    if system != "Linux" {
        let system = if system.is_empty() {
            "an unknown system"
        } else {
            system
        };
        let message = format!(
            "Kangentic can run agents only on a Linux host. This one reports {system} {machine}."
        );
        return refuse(HostInstallErrorCode::UnsupportedOs, message);
    }
    let arch = HostArch::of_machine(machine);
    let Some(asset) = assets.iter().find(|asset| Some(asset.arch) == arch) else {
        let carried: Vec<&str> = assets.iter().map(|asset| asset.arch.shown()).collect();
        let carried = if carried.is_empty() {
            "no CPU".to_owned()
        } else {
            carried.join(" and ")
        };
        let message =
            format!("This host is {machine}, and this build carries the helper for {carried}.");
        return Err(HostInstallError {
            code: HostInstallErrorCode::UnsupportedArch,
            message,
            step: HostInstallStep::Probe,
            exit_code: None,
            host_arch: arch,
        }
        .into());
    };
    if !is_new_enough_glibc(libc) {
        let libc = match libc {
            "" | "none" => "no glibc (Alpine and other musl hosts are not supported)",
            libc => libc,
        };
        let message = format!(
            "Kangentic's helper needs glibc {}.{} or newer. This host reports {libc}.",
            MIN_GLIBC.0, MIN_GLIBC.1
        );
        return refuse(HostInstallErrorCode::UnsupportedLibc, message);
    }
    if !home.starts_with('/') {
        let message = format!("The host's home directory \"{home}\" is not an absolute path.");
        return refuse(HostInstallErrorCode::Failed, message);
    }
    Ok(ProbedHost {
        asset,
        home: home.to_owned(),
    })
}

/// Put the helper on the host. `assets` holds one per kind of CPU, and the host's own picks.
///
/// # Errors
/// When the host cannot run the helper, or a step of the install failed.
pub async fn install_host(
    run: &SshRunner,
    assets: &[HostAsset],
) -> Result<InstalledHost, InstallHostError> {
    for asset in assets {
        validate(asset)?;
    }
    let ProbedHost { asset, home } = probe(run, assets).await?;
    let version = &asset.version;
    // The home folder is named through $HOME, because its own text could hold a quote.
    let folder = format!(r#""$HOME/.kangentic/host/{version}""#);
    let relay_command = posix_shell_command(&format!(
        r#"touch -c {folder}/.complete 2>/dev/null; exec "$HOME/.kangentic/host/{version}/node/bin/node" "$HOME/.kangentic/host/{version}/app/host.js" relay --dir "$HOME/.kangentic/host/run""#
    ))?;
    let installed = |installed| InstalledHost {
        directory: format!("{home}/.kangentic/host/{version}"),
        relay_command: relay_command.clone(),
        installed,
    };
    let look = posix_shell_command(&format!(
        "test -f {folder}/.complete && cat {folder}/.sha256 2>/dev/null; true"
    ))?;
    let present = run(look, SshRunOptions::default()).await?;
    if trim(&present.stdout) == asset.sha256 {
        return Ok(installed(false));
    }
    if let Some(prepare) = &asset.prepare {
        prepare().await?;
    }
    let options = SshRunOptions {
        stdin: SshInput::File(asset.file_path.clone()),
        timeout: Some(UPLOAD_TIMEOUT),
    };
    let upload = run(install_script(version, &asset.sha256)?, options).await?;
    let (code, message) = match upload.code {
        Some(0) => return Ok(installed(true)),
        Some(CHECKSUM_EXIT_CODE) => (
            HostInstallErrorCode::Checksum,
            trim(&upload.stderr).to_owned(),
        ),
        _ => (
            HostInstallErrorCode::Failed,
            format!("Installing the helper failed: {}", why(&upload)),
        ),
    };
    Err(refuse(code, HostInstallStep::Install, upload.code, message).into())
}

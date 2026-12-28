//! The computer's own id, hashed.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::time::Duration;

use kangentic_protocol::crypto::primitives::bytes_to_hex;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::js;
use crate::outside::{BoxError, Files, Platform};

const WINDOWS_MACHINE_GUID_KEY: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Cryptography";
const LINUX_MACHINE_ID_FILES: [&str; 2] = ["/var/lib/dbus/machine-id", "/etc/machine-id"];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MachineIdError {
    #[error("REG.exe printed no MachineGuid")]
    NoMachineGuid,
    #[error("ioreg printed no IOPlatformUUID")]
    NoPlatformUuid,
}

fn without(text: &str, dropped: impl Fn(char) -> bool) -> String {
    let kept: String = text
        .chars()
        .filter(|character| !dropped(*character))
        .collect();
    kept.to_lowercase()
}

/// The id in what `reg.exe` printed.
///
/// # Errors
/// When it printed none.
pub fn parse_windows_machine_guid(reg_output: &str) -> Result<String, MachineIdError> {
    let after_type = reg_output.split("REG_SZ").nth(1);
    let after_type = after_type.ok_or(MachineIdError::NoMachineGuid)?;
    Ok(without(after_type, js::is_space))
}

/// The id in what `ioreg` printed.
///
/// # Errors
/// When it printed none.
pub fn parse_mac_platform_uuid(ioreg_output: &str) -> Result<String, MachineIdError> {
    let after_key = ioreg_output.split("IOPlatformUUID").nth(1);
    let after_key = after_key.ok_or(MachineIdError::NoPlatformUuid)?;
    let line = after_key.split('\n').next().unwrap_or_default();
    Ok(without(line, |character| {
        character == '=' || character == '"' || js::is_space(character)
    }))
}

/// The first line `cat` of both files, then `hostname`, would print. `None` is a file that could not be
/// read.
#[must_use]
pub fn linux_machine_id_source(file_contents: &[Option<String>], host_name: &str) -> String {
    let mut printed: String = file_contents.iter().flatten().map(String::as_str).collect();
    if file_contents.contains(&None) {
        printed.push_str(host_name);
        printed.push('\n');
    }
    without(printed.split('\n').next().unwrap_or_default(), js::is_space)
}

/// What a program printed.
pub type ProgramOutput<'a> = Pin<Box<dyn Future<Output = Result<String, BoxError>> + Send + 'a>>;

/// What the lookup asks this computer.
pub trait MachineFacts: Send + Sync {
    /// Runs a program with no window, and gives what it printed.
    fn run<'a>(
        &'a self,
        program: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> ProgramOutput<'a>;

    /// `SystemRoot`, or `windir` when that is not set.
    fn system_root(&self) -> Option<String>;

    fn host_name(&self) -> String;
}

/// The computer's id as SHA-256, in hex.
///
/// # Errors
/// When the program fails, or prints no id.
pub async fn read_hashed_machine_id(
    platform: Platform,
    facts: &dyn MachineFacts,
    files: &dyn Files,
    timeout: Duration,
) -> Result<String, BoxError> {
    let raw_machine_id = match platform {
        Platform::Windows => {
            let system_root = facts.system_root().filter(|root| !root.is_empty());
            let reg_executable = system_root.map_or_else(
                || "reg.exe".to_owned(),
                |root| {
                    format!(
                        r"{}\System32\reg.exe",
                        root.replace('/', r"\").trim_end_matches('\\')
                    )
                },
            );
            let arguments = ["QUERY", WINDOWS_MACHINE_GUID_KEY, "/v", "MachineGuid"];
            parse_windows_machine_guid(&facts.run(&reg_executable, &arguments, timeout).await?)?
        }
        Platform::MacOs => {
            let arguments = ["-rd1", "-c", "IOPlatformExpertDevice"];
            parse_mac_platform_uuid(&facts.run("ioreg", &arguments, timeout).await?)?
        }
        Platform::Linux => {
            let contents = LINUX_MACHINE_ID_FILES.map(|file| {
                let bytes = files.read(Path::new(file)).ok()?;
                Some(String::from_utf8_lossy(&bytes).into_owned())
            });
            linux_machine_id_source(&contents, &facts.host_name())
        }
    };
    Ok(bytes_to_hex(&Sha256::digest(raw_machine_id)))
}

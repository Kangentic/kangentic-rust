//! The key this app signs in to a host with: made or copied into a folder of its own, put on the host with a
//! password that is used once, and taken off again.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::variable;
use kangentic_remote_link::link::ssh_run::posix_shell_command;
use kangentic_shared_domain::js::{is_space, trim};
use serde::Serialize;

use super::{
    OWNER_ONLY_FILE, OWNER_ONLY_PROGRAM, ProgramFile, SshSetup, decode_base64, scratch_folder, words_or,
};
use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::ssh_client::assert_safe_destination;

/// What the folder of a host's old keys has after its name while a new key is tried.
pub const KEYS_ASIDE_SUFFIX: &str = ".previous";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyPair {
    pub private_key_path: String,
    pub public_key: String,
}

/// Whether the line is one public key and nothing else, so that it can go into a shell command.
#[must_use]
pub fn is_valid_public_key(line: &str) -> bool {
    static PUBLIC_KEY: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(?:256|384|521)) [A-Za-z0-9+/]+={0,3}(?: [\w.@:+-]{1,64})?$",
            "",
        )
    });
    PUBLIC_KEY.is_match(trim(line))
}

/// The folder of a host's keys.
///
/// # Errors
/// When the id is no id, which could lead out of the folder.
pub fn host_key_directory(config_directory: &str, host_id: &str, platform: Platform) -> Result<String> {
    let is_id = |byte: u8| byte.is_ascii_hexdigit() || byte == b'-';
    if !(8..=64).contains(&host_id.len()) || !host_id.bytes().all(is_id) {
        return Err(HostError::new("That is not a valid host id."));
    }
    Ok(platform.join(&[config_directory, "ssh", host_id]))
}

/// Whether a key in OpenSSH's own format has a passphrase. Its text never says so: the cipher's name inside
/// does.
#[must_use]
pub fn is_encrypted_openssh_key(content: &str) -> bool {
    const MAGIC: &[u8] = b"openssh-key-v1\0";
    let body = content
        .split_once("-----BEGIN OPENSSH PRIVATE KEY-----")
        .and_then(|(_, rest)| rest.split_once("-----END OPENSSH PRIVATE KEY-----"));
    let Some((body, _)) = body else {
        return false;
    };
    let blob = decode_base64(&body.replace(is_space, ""));
    let Some((length, rest)) = blob.strip_prefix(MAGIC).and_then(<[u8]>::split_first_chunk) else {
        return false;
    };
    let length = usize::try_from(u32::from_be_bytes(*length)).unwrap_or(usize::MAX);
    &rest[..length.min(rest.len())] != b"none"
}

/// The program that answers `ssh` with the password, which is in its environment and not in the file.
#[must_use]
pub fn askpass_program(platform: Platform) -> ProgramFile {
    let (file_name, content) = if platform.is_windows() {
        (
            "askpass.cmd",
            "@echo off\r\npowershell.exe -NoProfile -NonInteractive -Command \"[Console]::Out.WriteLine($env:KANGENTIC_SSH_PASSWORD)\"\r\n",
        )
    } else {
        (
            "askpass.sh",
            "#!/bin/sh\nprintf '%s\\n' \"$KANGENTIC_SSH_PASSWORD\"\n",
        )
    };
    ProgramFile {
        file_name,
        content: content.to_owned(),
    }
}

/// The command that adds a public key on a host, once.
///
/// # Errors
/// When the line is no public key.
pub fn install_key_command(public_key: &str) -> Result<String> {
    if !is_valid_public_key(public_key) {
        return Err(HostError::refusal("That is not a public key Kangentic can add."));
    }
    let line = trim(public_key);
    let file = "~/.ssh/authorized_keys";
    let script = [
        "umask 077".to_owned(),
        "mkdir -p ~/.ssh".to_owned(),
        format!("touch {file}"),
        format!(
            "grep -qxF \"{line}\" {file} || {{ if [ -s {file} ] && [ -n \"$(tail -c 1 {file})\" ]; then echo >> {file}; fi; echo \"{line}\" >> {file}; }}"
        ),
    ];
    Ok(posix_shell_command(&script.join("; "))?)
}

/// The command that takes a public key off a host.
///
/// # Errors
/// When the line is no public key.
pub fn remove_key_command(public_key: &str) -> Result<String> {
    if !is_valid_public_key(public_key) {
        return Err(HostError::refusal(
            "That is not a public key Kangentic can remove.",
        ));
    }
    let line = trim(public_key);
    let script = format!(
        "f=~/.ssh/authorized_keys; if [ -f \"$f\" ]; then grep -vxF \"{line}\" \"$f\" > \"$f.kangentic.tmp\"; status=$?; if [ \"$status\" -le 1 ]; then cat \"$f.kangentic.tmp\" > \"$f\"; fi; rm -f \"$f.kangentic.tmp\"; fi"
    );
    Ok(posix_shell_command(&script)?)
}

impl SshSetup {
    /// Makes the folder of a host's keys and gives its path.
    async fn key_folder(&self, host_id: &str) -> Result<String> {
        let folder = host_key_directory(&self.config_directory, host_id, self.platform)?;
        let make = |disk: &dyn Disk, path: &str| disk.create_private_directories(path);
        self.on_disk("mkdir", &folder, make).await?;
        Ok(folder)
    }

    /// Makes a new key for a host, with no passphrase, in place of one made before.
    ///
    /// # Errors
    /// When `ssh-keygen` cannot make one.
    pub async fn create_host_key(&self, host_id: &str) -> Result<HostKeyPair> {
        let folder = self.key_folder(host_id).await?;
        let private_key_path = self.platform.join(&[&folder, "id_ed25519"]);
        let public_key_path = format!("{private_key_path}.pub");
        self.remove_file(&private_key_path).await?;
        self.remove_file(&public_key_path).await?;
        let args = [
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "kangentic",
            "-f",
            &private_key_path,
        ];
        let result = self.keygen(&args, 30_000).await?;
        if result.code != Some(0) {
            let words = words_or(&result.stderr, "ssh-keygen could not make a key.");
            return Err(HostError::refusal(words));
        }
        let read = |disk: &dyn Disk, path: &str| disk.read_text(path);
        let printed = self.on_disk("open", &public_key_path, read).await?;
        let public_key = trim(&printed).to_owned();
        if !is_valid_public_key(&public_key) {
            return Err(HostError::new(
                "ssh-keygen made a key Kangentic could not read back.",
            ));
        }
        Ok(HostKeyPair {
            private_key_path,
            public_key,
        })
    }

    async fn read_usable_private_key(&self, source_path: &str) -> Result<String> {
        static PRIVATE_KEY: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new("-----BEGIN [A-Z ]*PRIVATE KEY-----", ""));
        let read = |disk: &dyn Disk, path: &str| disk.read_text(path);
        let content = self
            .on_disk("open", source_path, read)
            .await?
            .replace("\r\n", "\n");
        if !PRIVATE_KEY.is_match(&content) {
            return Err(HostError::refusal("That file is not a private key."));
        }
        let says_encrypted = content.split('\n').take(4).any(|line| line.contains("ENCRYPTED"));
        if says_encrypted || is_encrypted_openssh_key(&content) {
            return Err(HostError::refusal(
                "That key has a passphrase, and Kangentic never asks for one. Add it to ssh-agent, or let Kangentic make its own key.",
            ));
        }
        Ok(content)
    }

    /// Whether this app can sign in with the key in a file.
    ///
    /// # Errors
    /// When it cannot, with the reason.
    pub async fn check_key_file(&self, source_path: &str) -> Result<()> {
        self.read_usable_private_key(source_path).await.map(|_| ())
    }

    /// Copies a key the user chose, and gives the path of the copy.
    ///
    /// # Errors
    /// When the file is no usable key, or its copy cannot be kept from other accounts.
    pub async fn import_host_key(&self, host_id: &str, source_path: &str) -> Result<String> {
        let folder = self.key_folder(host_id).await?;
        let target = self.platform.join(&[&folder, "id_imported"]);
        let mut content = self.read_usable_private_key(source_path).await?;
        self.remove_file(&target).await?;
        // The file is there and closed to others before the key goes in.
        let make = |disk: &dyn Disk, path: &str| disk.write_with_mode(path, b"", OWNER_ONLY_FILE);
        self.on_disk("open", &target, make).await?;
        if self.platform.is_windows() {
            self.restrict_to_owner_on_windows(&target).await?;
        }
        if !content.ends_with('\n') {
            content.push('\n');
        }
        let fill = move |disk: &dyn Disk, path: &str| disk.write(path, content.as_bytes());
        self.on_disk("open", &target, fill).await?;
        Ok(target)
    }

    /// `ssh` refuses a key another account can read, and a file on Windows takes its folder's rights.
    async fn restrict_to_owner_on_windows(&self, file_path: &str) -> Result<()> {
        let environment = (self.environment)();
        let set = |name| variable(&environment, name, self.platform).filter(|value| !value.is_empty());
        let icacls = set("SystemRoot").map_or_else(
            || "icacls".to_owned(),
            |root| Platform::Windows.join(&[root, "System32", "icacls.exe"]),
        );
        let user_name = (self.user_name)()?;
        let account = match set("USERDOMAIN") {
            Some(domain) => format!(r"{domain}\{user_name}"),
            None => user_name,
        };
        let args = [
            file_path,
            "/inheritance:r",
            "/grant:r",
            &format!("{account}:F"),
            "*S-1-5-18:F",
        ];
        let args = args.into_iter().map(str::to_owned).collect();
        let result = self.run(&icacls, args, &[], 30_000).await?;
        if result.code != Some(0) {
            let printed = words_or(&result.stdout, trim(&result.stderr));
            let words = words_or(&printed, "Could not restrict who can read the key file.");
            return Err(HostError::refusal(words));
        }
        Ok(())
    }

    /// Deletes the keys of a host, and the ones put aside.
    ///
    /// # Errors
    /// When the disk refuses.
    pub async fn delete_host_keys(&self, host_id: &str) -> Result<()> {
        let folder = host_key_directory(&self.config_directory, host_id, self.platform)?;
        let remove = |disk: &dyn Disk, path: &str| disk.remove_tree(path);
        self.on_disk("rm", &folder, remove).await?;
        let aside = format!("{folder}{KEYS_ASIDE_SUFFIX}");
        self.on_disk("rm", &aside, remove).await
    }

    /// Signs in with the password once, to add the key. The password goes to `ssh` in the environment of the
    /// program it asks, never as an argument and never in a file.
    ///
    /// # Errors
    /// When the address is no address or the line no key, or with the words of `ssh`.
    pub async fn install_public_key_with_password(
        &self,
        destination: &str,
        public_key: &str,
        password: &str,
    ) -> Result<()> {
        assert_safe_destination(destination)?;
        let command = install_key_command(public_key)?;
        let scratch = scratch_folder(self.platform, &self.temporary_directory, "askpass");
        let make = |disk: &dyn Disk, path: &str| disk.create_private_directories(path);
        self.on_disk("mkdir", &scratch, make).await?;
        let installed = self.install_from(&scratch, destination, &command, password).await;
        // What is left behind is a program with no password in it.
        let _ = self
            .on_disk("rm", &scratch, |disk, path| disk.remove_tree(path))
            .await;
        installed
    }

    async fn install_from(
        &self,
        scratch: &str,
        destination: &str,
        command: &str,
        password: &str,
    ) -> Result<()> {
        let program = askpass_program(self.platform);
        let askpass = self.platform.join(&[scratch, program.file_name]);
        let write = move |disk: &dyn Disk, path: &str| {
            disk.write_with_mode(path, program.content.as_bytes(), OWNER_ONLY_PROGRAM)
        };
        self.on_disk("open", &askpass, write).await?;
        let args = [
            "-o",
            "BatchMode=no",
            "-o",
            "PreferredAuthentications=password,keyboard-interactive",
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "NumberOfPasswordPrompts=1",
            "-o",
            "ConnectTimeout=15",
            destination,
            command,
        ];
        let environment = (self.environment)();
        let variables = [
            ("SSH_ASKPASS", askpass.as_str()),
            ("SSH_ASKPASS_REQUIRE", "force"),
            (
                "DISPLAY",
                variable(&environment, "DISPLAY", self.platform).unwrap_or("kangentic:0"),
            ),
            ("KANGENTIC_SSH_PASSWORD", password),
        ];
        let result = self.ssh(&args, &variables, 60_000).await?;
        let silent = match result.code {
            Some(0) => return Ok(()),
            None => "The ssh program did not finish within 60 seconds and was stopped.".to_owned(),
            Some(code) => format!("The ssh program exited with code {code} and printed no message."),
        };
        Err(HostError::refusal(words_or(&result.stderr, &silent)))
    }
}

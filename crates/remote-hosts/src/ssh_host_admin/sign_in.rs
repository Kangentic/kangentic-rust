//! How this app signs in to a host: set the first time, changed with a way back, and taken off again.

use std::time::Duration;

use super::{
    Disk, HostError, KEYS_ASIDE_SUFFIX, Result, SshHost, SshHostAdmin, SshSignIn, host_key_directory,
    is_not_a_directory, is_not_found, key_path_of, remove_key_command, ssh_args_for, trim, words_or,
};

const SIGN_IN_PROOF_TIMEOUT_MS: u64 = 30_000;
const TAKE_KEY_OFF_TIMEOUT_MS: u64 = 30_000;

/// A sign-in that was changed and not proven yet. The old keys lie aside until then.
pub(super) struct SignInChange {
    /// The host as it was.
    host: SshHost,
    destination: String,
    key_directory: String,
    aside: String,
    had_keys: bool,
    created_key: Option<String>,
}

impl SshHostAdmin {
    /// Sets a host's sign-in. `created_key` gets the path of a key made here as soon as there is one.
    pub(super) async fn apply_sign_in(
        &self,
        host_id: &str,
        destination: &str,
        sign_in: &SshSignIn,
        created_key: &mut Option<String>,
    ) -> Result<()> {
        let (rows, setup) = (&self.deps.rows, &self.deps.setup);
        match sign_in {
            SshSignIn::KeyFile { key_file_path } => {
                let copy = setup.import_host_key(host_id, key_file_path).await?;
                rows.set_key(host_id, Some(&copy), false)
            }
            SshSignIn::CreateKey { password } => {
                let pair = setup.create_host_key(host_id).await?;
                let private_key_path = created_key.insert(pair.private_key_path);
                setup
                    .install_public_key_with_password(destination, &pair.public_key, &password.0)
                    .await?;
                rows.set_key(host_id, Some(private_key_path), true)
            }
            SshSignIn::Config => rows.set_key(host_id, None, false),
        }
    }

    /// Puts the old keys aside and sets the new sign-in.
    pub(super) async fn begin_sign_in_change(
        &self,
        host: &SshHost,
        destination: &str,
        sign_in: &SshSignIn,
    ) -> Result<SignInChange> {
        let setup = &self.deps.setup;
        let key_directory = host_key_directory(&setup.config_directory, &host.id, setup.platform)?;
        let aside = format!("{key_directory}{KEYS_ASIDE_SUFFIX}");
        self.settle_interrupted_change(host, &key_directory, &aside)
            .await?;
        let had_keys = match (self.deps.rename_folder)(&key_directory, &aside).await {
            Ok(()) => true,
            Err(error) if error.code() == Some("ENOENT") => false,
            Err(error) => return Err(error),
        };
        let mut change = SignInChange {
            host: host.clone(),
            destination: destination.to_owned(),
            key_directory,
            aside,
            had_keys,
            created_key: None,
        };
        let applied = self
            .apply_sign_in(&host.id, destination, sign_in, &mut change.created_key)
            .await;
        match applied {
            Ok(()) => Ok(change),
            Err(error) => Err(self.with_rollback(error, &change, Some(&change.aside)).await),
        }
    }

    /// Finishes a change that a crash cut short: the keys the row names are the ones that count.
    async fn settle_interrupted_change(
        &self,
        host: &SshHost,
        key_directory: &str,
        aside: &str,
    ) -> Result<()> {
        if !self.is_there(aside).await? {
            return Ok(());
        }
        let has_its_key = match key_path_of(host) {
            Some(key_path) => self.is_there(key_path).await?,
            None => true,
        };
        if has_its_key {
            return self.remove_tree(aside).await;
        }
        self.remove_tree(key_directory).await?;
        (self.deps.rename_folder)(aside, key_directory).await
    }

    async fn is_there(&self, path: &str) -> Result<bool> {
        let look = |disk: &dyn Disk, path: &str| match disk.stat(path) {
            Ok(_) => Ok(true),
            Err(error) if is_not_found(&error) || is_not_a_directory(&error) => Ok(false),
            Err(error) => Err(error),
        };
        self.deps.setup.on_disk("access", path, look).await
    }

    async fn remove_tree(&self, path: &str) -> Result<()> {
        let remove = |disk: &dyn Disk, path: &str| disk.remove_tree(path);
        self.deps.setup.on_disk("rm", path, remove).await
    }

    /// `fs.rm(path, { recursive: true, force: true, maxRetries: 3, retryDelay: 200 })`
    async fn remove_tree_patiently(&self, path: &str) -> Result<()> {
        const HELD: [&str; 5] = ["EBUSY", "EMFILE", "ENFILE", "ENOTEMPTY", "EPERM"];
        for retry in 1..=3 {
            match self.remove_tree(path).await {
                Err(error) if error.code().is_some_and(|code| HELD.contains(&code)) => {
                    tokio::time::sleep(Duration::from_millis(200 * retry)).await;
                }
                removed => return removed,
            }
        }
        self.remove_tree(path).await
    }

    /// The new sign-in is proven, so the old key goes. A failure leaves files, and is logged.
    pub(super) async fn commit_sign_in_change(&self, change: &SignInChange) {
        let platform = self.deps.setup.platform;
        let made_here = key_path_of(&change.host).filter(|_| change.had_keys && change.host.key_created);
        if let Some(key_path) = made_here {
            let old_key = platform.join(&[&change.aside, platform.basename(key_path)]);
            self.take_key_off_host(&change.host.destination, &old_key, &change.host.name)
                .await;
        }
        if let Err(error) = self.remove_tree(&change.aside).await {
            (self.deps.log)(&format!(
                "[remote] could not delete the old keys of {}: {error}",
                change.host.name
            ));
        }
    }

    async fn roll_back(&self, change: &SignInChange) -> Result<()> {
        let host = &change.host;
        if let Some(created_key) = &change.created_key {
            self.take_key_off_host(&change.destination, created_key, &host.name)
                .await;
        }
        self.deps
            .rows
            .set_key(&host.id, host.key_path.as_deref(), host.key_created)?;
        // Kept bug: when a step below fails, the row names keys that are still aside. The next change settles it.
        self.remove_tree_patiently(&change.key_directory).await?;
        if change.had_keys {
            (self.deps.rename_folder)(&change.aside, &change.key_directory).await?;
        }
        Ok(())
    }

    /// Puts the old sign-in back, and gives the error to fail with: the one that is there, or, when the old
    /// key stays aside, one that says where.
    pub(super) async fn with_rollback(
        &self,
        error: HostError,
        change: &SignInChange,
        aside: Option<&str>,
    ) -> HostError {
        let Err(rollback_error) = self.roll_back(change).await else {
            return error;
        };
        self.deps.report(&rollback_error, "sign_in_rollback");
        let place = match aside {
            Some(aside) => format!(", so it is still at {aside}"),
            None => {
                format!(" (it is still in the folder beside the host's keys, named {KEYS_ASIDE_SUFFIX})")
            }
        };
        let words = format!("{error} The old key could not be put back{place}: {rollback_error}");
        HostError::new(words).with_cause(error)
    }

    /// Signs in to the address with the key the host's row names now.
    pub(super) async fn prove_sign_in(&self, host_id: &str, destination: &str) -> Result<()> {
        let host = self.deps.rows.get_by_id(host_id)?;
        let mut args = ssh_args_for(
            destination,
            host.as_ref().and_then(|host| host.key_path.as_deref()),
        )?;
        args.push("true".to_owned());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = self.deps.setup.ssh(&args, &[], SIGN_IN_PROOF_TIMEOUT_MS).await?;
        if result.code == Some(0) {
            return Ok(());
        }
        let printed = if result.stderr.is_empty() {
            &result.stdout
        } else {
            &result.stderr
        };
        let silent = format!("ssh to {destination} exited with {}.", code_text(result.code));
        Err(HostError::refusal(words_or(printed, &silent)))
    }

    /// Takes the key this app made off a host. When that fails the key stays there, and is logged.
    pub(super) async fn take_key_off_host(&self, destination: &str, key_path: &str, label: &str) {
        if let Err(error) = self.try_take_key_off(destination, key_path).await {
            (self.deps.log)(&format!("[remote] could not take the key off {label}: {error}"));
        }
    }

    async fn try_take_key_off(&self, destination: &str, key_path: &str) -> Result<()> {
        let setup = &self.deps.setup;
        let read = |disk: &dyn Disk, path: &str| disk.read_text(path);
        let public_key = setup.on_disk("open", &format!("{key_path}.pub"), read).await?;
        let mut args = ssh_args_for(destination, Some(key_path))?;
        args.push(remove_key_command(trim(&public_key))?);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        setup.ssh(&args, &[], TAKE_KEY_OFF_TIMEOUT_MS).await?;
        Ok(())
    }
}

/// `${code}`
pub(super) fn code_text(code: Option<i64>) -> String {
    code.map_or_else(|| "null".to_owned(), |code| code.to_string())
}

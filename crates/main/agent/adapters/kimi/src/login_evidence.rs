//! Whether Kimi could take a prompt, for the report of a session whose id never came.
//!
//! With no current model Kimi refuses a prompt and makes no session, so no id ever comes, and that is no fault of the
//! app. It takes the model from `--model`, else from `KIMI_MODEL_NAME`, else from `default_model`, and never picks one
//! from its list by itself. `probe_auth` is looser: for its hint any model in the list will do.
//!
//! `SignedOut` can drop a report, so it is said only when it is proven. Two setups that work still read so: a
//! `KIMI_MODEL_NAME` that is set in a distro or in a shell's profile alone, and a `KIMI_CODE_HOME` of such a profile
//! while an old `~/.kimi-code` is still there.

use std::io;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_agent_common::files::{EntryKind, is_not_found};
use kangentic_shared_domain::js;
use kangentic_shared_types::{SessionIdLoginEvidence, StoredCliTarget};

use super::config_toml::parse_kimi_code_config;
use super::home::KimiHome;
use crate::text::filled;

impl KimiHome {
    /// `kimiLoginEvidence(options)`: what Kimi's own folder says, read where the CLI runs. The files of a host are not
    /// here to read.
    #[must_use]
    pub fn login_evidence(
        &self,
        cli_path: Option<&str>,
        cli_target: Option<&StoredCliTarget>,
    ) -> SessionIdLoginEvidence {
        let place = cli_target.and_then(place_from_stored);
        // A distro that was stored without its homes has no place, and the home of this computer says nothing of it.
        let is_unplaced = cli_target.is_some() && place.is_none();
        if filled(cli_path).is_none() || is_unplaced || place.as_ref().is_some_and(CliPlace::is_ssh)
        {
            return SessionIdLoginEvidence::Unknown;
        }
        // What cannot be read proves nothing, and the report says so with this word.
        self.read_login(place.as_ref())
            .unwrap_or(SessionIdLoginEvidence::Unknown)
    }

    fn read_login(&self, place: Option<&CliPlace>) -> io::Result<SessionIdLoginEvidence> {
        let disk = &*self.machine.disk;
        // Each start makes the folder, so a Kimi without one has it somewhere else. A file in its place is asked for
        // here, because Windows calls a path below a file "not found".
        if disk.stat(&self.directory(place))?.kind != EntryKind::Directory {
            return Ok(SessionIdLoginEvidence::Unknown);
        }
        if self.has_credential(place)? {
            return Ok(SessionIdLoginEvidence::SignedIn);
        }
        if place.is_none() && self.machine.variable("KIMI_MODEL_NAME").is_some() {
            return Ok(SessionIdLoginEvidence::SignedIn);
        }
        let config = unless_missing(disk.read_text(&self.config_path(place)))?;
        let config = parse_kimi_code_config(&config.unwrap_or_default());
        let default_model = config.default_model.as_deref();
        Ok(
            if default_model.is_some_and(|model| !js::trim(model).is_empty()) {
                SessionIdLoginEvidence::SignedIn
            } else if config.models.is_empty() {
                SessionIdLoginEvidence::SignedOut
            } else {
                // The `--model` of a column may name one of them, and nobody tells it here.
                SessionIdLoginEvidence::Unknown
            },
        )
    }

    /// Whether `/login` left a credential. The login of an MCP server lies in a folder below and is none.
    pub(super) fn has_credential(&self, place: Option<&CliPlace>) -> io::Result<bool> {
        let disk = &*self.machine.disk;
        let folder = self.credentials_directory(place);
        // A file in its place proves nothing. It is asked for here, because Windows calls the list of a file "not found".
        let found = unless_missing(disk.stat(&folder))?;
        if found.is_some_and(|found| found.kind != EntryKind::Directory) {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let names = unless_missing(disk.names_in(&folder))?.unwrap_or_default();
        Ok(names.iter().any(|name| name.ends_with(".json")))
    }
}

/// What a read gave, or `None` when nothing is at its path.
fn unless_missing<Content>(read: io::Result<Content>) -> io::Result<Option<Content>> {
    match read {
        Err(error) if is_not_found(&error) => Ok(None),
        read => read.map(Some),
    }
}

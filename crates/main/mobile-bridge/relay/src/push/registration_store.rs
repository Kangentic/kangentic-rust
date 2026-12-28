//! The phones that asked for notifications, in `mobile-push-registrations.json`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;
use kangentic_protocol::crypto::push::PushCategory;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_protocol::wire::payloads::PushPlatform;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::report::{BridgeReport, BridgeReports, Failure};
use kangentic_analytics::js;
use kangentic_analytics::outside::Files;
use kangentic_analytics::words;

const REGISTRATIONS_FILENAME: &str = "mobile-push-registrations.json";
const REGISTRATIONS_WRITE_SOURCE: &str = "mobile_push_registrations";

/// What a phone gave for its notifications.
///
/// There is no `Debug`: the key opens them, and the token is the phone's address.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRegistration {
    pub expo_push_token: String,
    /// 32 bytes, as 64 lower-case hexadecimal digits.
    pub push_key_hex: String,
    pub platform: PushPlatform,
    pub registered_at: String,
    /// The kinds the phone wants. `None` is all of them, and an empty list is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<PushCategory>>,
    /// The phone can take a settled notification away.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepts_clears: Option<bool>,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRegistrationEntry {
    pub device_id: String,
    #[serde(flatten)]
    pub registration: PushRegistration,
}

/// A registration as the file has it. A field this version does not know is written back.
struct Stored {
    registration: PushRegistration,
    members: Map<String, Value>,
}

fn is_push_key(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
}

fn read_registration(value: &Value) -> Option<Stored> {
    let members = value.as_object()?;
    let text = |name| js::text_member(value, name).map(str::to_owned);
    let registration = PushRegistration {
        expo_push_token: text("expoPushToken")?,
        push_key_hex: text("pushKeyHex").filter(|key| is_push_key(key))?,
        platform: PushPlatform::from_wire(js::text_member(value, "platform")?)?,
        registered_at: text("registeredAt")?,
        accepts_clears: members
            .get("acceptsClears")
            .map(Value::as_bool)
            .map_or(Some(None), |accepts| accepts.map(Some))?,
        categories: match members.get("categories") {
            None => None,
            Some(names) => Some(
                names
                    .as_array()?
                    .iter()
                    .map(|name| PushCategory::from_wire(name.as_str()?))
                    .collect::<Option<_>>()?,
            ),
        },
    };
    Some(Stored {
        registration,
        members: members.clone(),
    })
}

words! {
    /// Why the file could not be read as registrations.
    PushRegistrationsLoadCause {
        Empty = "empty",
        NulFilled = "nul_filled",
        Truncated = "truncated",
        Invalid = "invalid",
    }
}

words! {
    PushRegistrationState {
        Registered = "registered",
        Absent = "absent",
        /// The file cannot be read just now.
        Unknown = "unknown",
    }
}

fn load_cause_of(raw: &str) -> PushRegistrationsLoadCause {
    let trimmed = js::trim(raw);
    let is_cut = |open, close| trimmed.starts_with(open) && !trimmed.ends_with(close);
    if trimmed.is_empty() {
        PushRegistrationsLoadCause::Empty
    } else if raw.contains('\0') {
        PushRegistrationsLoadCause::NulFilled
    } else if is_cut('{', '}') || is_cut('[', ']') {
        PushRegistrationsLoadCause::Truncated
    } else {
        PushRegistrationsLoadCause::Invalid
    }
}

/// The app's guarded writes of small files. They report a failure themselves and never return one.
pub trait GuardedWrites: Send + Sync {
    /// `safeWriteJson`: the folder, then a file beside it, then a rename.
    fn write_json(&self, path: &Path, value: &Value, source: &'static str);

    /// `reportSyncWriteFailure`, for a write that was not tried.
    fn report_failure(&self, error: &io::Error, source: &'static str, stage: &'static str);
}

#[derive(Default)]
struct State {
    /// `None` until the file was read.
    registrations: Option<IndexMap<String, Stored>>,
    /// Why the last read failed, when the file is there.
    unreadable: Option<io::Error>,
}

/// Reads the file once, and writes it at every change.
///
/// A file that is there and cannot be read is tried again at the next call. Until then nothing is written
/// over it.
pub struct PushRegistrationStore {
    path: PathBuf,
    files: Arc<dyn Files>,
    writes: Arc<dyn GuardedWrites>,
    reports: Arc<dyn BridgeReports>,
    state: Mutex<State>,
}

impl PushRegistrationStore {
    #[must_use]
    pub fn new(
        config_folder: &Path,
        files: Arc<dyn Files>,
        writes: Arc<dyn GuardedWrites>,
        reports: Arc<dyn BridgeReports>,
    ) -> Self {
        Self {
            path: config_folder.join(REGISTRATIONS_FILENAME),
            files,
            writes,
            reports,
            state: Mutex::default(),
        }
    }

    fn loaded(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.registrations.is_some() {
            return state;
        }
        state.unreadable = None;
        match self.files.read(&self.path) {
            Ok(bytes) => {
                state.registrations =
                    Some(self.read_registrations(&String::from_utf8_lossy(&bytes)));
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                state.registrations = Some(IndexMap::new());
            }
            Err(error) => {
                let failure = Failure::of(&error);
                self.reports
                    .report(BridgeReport::at("push_registrations_load", failure));
                tracing::warn!(%error, "the push registrations could not be read");
                state.unreadable = Some(error);
            }
        }
        state
    }

    fn read_registrations(&self, raw: &str) -> IndexMap<String, Stored> {
        match parse_json(raw) {
            Ok(Value::Object(entries)) => entries
                .iter()
                .filter_map(|(device_id, entry)| {
                    Some((device_id.clone(), read_registration(entry)?))
                })
                .collect(),
            Ok(_) => self.set_aside_corrupt_file(raw, None),
            Err(error) => self.set_aside_corrupt_file(
                raw,
                Some(Failure::named("SyntaxError", &error.to_string())),
            ),
        }
    }

    fn set_aside_corrupt_file(
        &self,
        raw: &str,
        parse_error: Option<Failure>,
    ) -> IndexMap<String, Stored> {
        let load_cause = load_cause_of(raw);
        let mut aside = self.path.clone().into_os_string();
        aside.push(".corrupt");
        if let Err(error) = self.files.rename(&self.path, Path::new(&aside)) {
            tracing::warn!(%error, "the corrupt push registrations could not be set aside");
        }
        let name = "PushRegistrationsCorruptError";
        let mut failure = Failure::named(name, "The push registrations file is corrupt");
        failure.cause = parse_error.map(Box::new);
        let mut report = BridgeReport::at("push_registrations_load", failure);
        report.tags.push(("load_cause", load_cause.to_string()));
        report.fingerprint = Some(
            ["handled-env", name, load_cause.as_str()]
                .map(str::to_owned)
                .into(),
        );
        self.reports.report(report);
        tracing::warn!(%load_cause, "the push registrations were corrupt, set aside and starting empty");
        IndexMap::new()
    }

    #[must_use]
    pub fn registration_state(&self, device_id: &str) -> PushRegistrationState {
        match &self.loaded().registrations {
            None => PushRegistrationState::Unknown,
            Some(registrations) if registrations.contains_key(device_id) => {
                PushRegistrationState::Registered
            }
            Some(_) => PushRegistrationState::Absent,
        }
    }

    fn save(&self, registrations: &IndexMap<String, Stored>) {
        let stored = registrations
            .iter()
            .map(|(device_id, stored)| (device_id.clone(), Value::Object(stored.members.clone())))
            .collect();
        self.writes.write_json(
            &self.path,
            &Value::Object(stored),
            REGISTRATIONS_WRITE_SOURCE,
        );
    }

    /// While the file cannot be read, the registration is lost and the failure is reported.
    pub fn upsert(&self, device_id: &str, registration: PushRegistration) {
        let mut state = self.loaded();
        let State {
            registrations,
            unreadable,
        } = &mut *state;
        let Some(registrations) = registrations else {
            if let Some(error) = unreadable {
                self.writes
                    .report_failure(error, REGISTRATIONS_WRITE_SOURCE, "read_before_write");
            }
            return;
        };
        let members = match serde_json::to_value(&registration) {
            Ok(Value::Object(members)) => members,
            _ => Map::new(),
        };
        let stored = Stored {
            registration,
            members,
        };
        registrations.insert(device_id.to_owned(), stored);
        self.save(registrations);
    }
}

/// What the notifier needs of the registrations.
pub trait Registrations: Send + Sync {
    fn list(&self) -> Vec<PushRegistrationEntry>;
    fn remove(&self, device_id: &str);
}

impl Registrations for PushRegistrationStore {
    fn list(&self) -> Vec<PushRegistrationEntry> {
        let state = self.loaded();
        let registrations = state.registrations.iter().flatten();
        registrations
            .map(|(device_id, stored)| PushRegistrationEntry {
                // The original spreads the entry over the key, so a `deviceId` inside the entry wins.
                device_id: match stored.members.get("deviceId") {
                    Some(Value::String(inner)) => inner.clone(),
                    _ => device_id.clone(),
                },
                registration: stored.registration.clone(),
            })
            .collect()
    }

    fn remove(&self, device_id: &str) {
        let mut state = self.loaded();
        let Some(registrations) = &mut state.registrations else {
            return;
        };
        if registrations.shift_remove(device_id).is_some() {
            self.save(registrations);
        }
    }
}

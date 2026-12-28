//! The list of paired phones, in `mobile-bridge-roster.json`.
//!
//! The list says who is paired, not the relay. Each entry is signed with this computer's key and checked
//! when it is read, so an entry somebody changed drops out.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use kangentic_analytics::outside::{Clock, Files};
use kangentic_boards_shared::outside::SecretFiles;
use kangentic_mobile_bridge_relay::pairing::service::EnrolledDevice;
use kangentic_mobile_bridge_relay::push::registration_store::GuardedWrites;
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports, Failure, system_code};
use kangentic_protocol::capabilities::levels::MobileAccessLevel;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::CryptoError;
use kangentic_protocol::crypto::primitives::{
    ED25519_KEY_LENGTH, ED25519_SIGNATURE_LENGTH, bytes_to_hex, ed25519_sign, ed25519_verify,
    exact_length, hex_to_bytes,
};
use kangentic_protocol::roster::entry::{RosterDevice, RosterDeviceEntry};
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js::to_iso_string;
use serde_json::{Map, Value, json};

use crate::identity::BridgeIdentity;

const ROSTER_FILENAME: &str = "mobile-bridge-roster.json";
/// One notice for each time the file is out of reach, whichever step failed.
const ROSTER_WRITE_SOURCE: &str = "mobile_bridge_roster";

/// What only the desktop knows about a phone.
///
/// It is kept beside the signed entry, under a signature of its own. An older app reads the same file, and an
/// entry it could not check would be dropped, which unpairs the phone. As it is, an older app drops these
/// fields, and the phone then has full control, as it had there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceAccess {
    pub access_level: MobileAccessLevel,
    /// The tool that pairs a phone in development added it.
    pub added_by_dev_rig: bool,
}

/// An entry without the fields: from before there were levels, or written by an older app.
const LEGACY_ACCESS: DeviceAccess = DeviceAccess {
    access_level: MobileAccessLevel::Full,
    added_by_dev_rig: false,
};

/// Fields somebody changed. A level is never made wider by this, because Custom is left alone at a launch.
const TAMPERED_ACCESS: DeviceAccess = DeviceAccess {
    access_level: MobileAccessLevel::Custom,
    added_by_dev_rig: false,
};

/// Keeps this signature from passing as one of an entry.
const ACCESS_SIGNATURE_DOMAIN: &str = "kangentic-roster-access-v1";
const DEV_RIG_MARK: &str = "dev-rig";

/// A paired phone whose signature was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedRosterDevice {
    pub entry: RosterDeviceEntry,
    pub access: DeviceAccess,
}

impl PairedRosterDevice {
    #[must_use]
    pub const fn device(&self) -> &RosterDevice {
        &self.entry.device
    }

    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.entry.device.device_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDeviceRoster {
    pub master_signing_public_key: [u8; ED25519_KEY_LENGTH],
    pub devices: Vec<PairedRosterDevice>,
}

impl PairedDeviceRoster {
    /// `findRosterDevice`
    #[must_use]
    pub fn find(&self, device_id: &str) -> Option<&PairedRosterDevice> {
        self.devices
            .iter()
            .find(|device| device.device_id() == device_id)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RosterError {
    #[error(transparent)]
    Refused(#[from] RefusalError),
    #[error(transparent)]
    Keys(#[from] CryptoError),
}

/// `AddDeviceInput`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddDevice {
    pub device_id: String,
    pub static_public_key: [u8; 32],
    pub display_name: String,
    pub capabilities: Vec<CapabilityVerb>,
    pub expires_at: Option<String>,
    /// `None` is full control, what a pairing gives.
    pub access_level: Option<MobileAccessLevel>,
    pub added_by_dev_rig: bool,
}

impl From<EnrolledDevice> for AddDevice {
    fn from(device: EnrolledDevice) -> Self {
        Self {
            device_id: device.device_id,
            static_public_key: device.static_public_key,
            display_name: device.display_name,
            capabilities: device.capabilities,
            expires_at: device.expires_at,
            access_level: Some(device.access_level),
            added_by_dev_rig: false,
        }
    }
}

fn names_of(capabilities: &[CapabilityVerb]) -> Vec<String> {
    capabilities
        .iter()
        .map(|verb| verb.as_str().to_owned())
        .collect()
}

/// `encodeAccessForSigning`
fn access_signing_bytes(
    device_id: &str,
    static_public_key: &[u8],
    access: DeviceAccess,
) -> Vec<u8> {
    let mark = if access.added_by_dev_rig {
        DEV_RIG_MARK
    } else {
        ""
    };
    let parts: [&[u8]; 5] = [
        ACCESS_SIGNATURE_DOMAIN.as_bytes(),
        device_id.as_bytes(),
        static_public_key,
        access.access_level.as_str().as_bytes(),
        mark.as_bytes(),
    ];
    let mut bytes = Vec::new();
    for part in parts {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the original keeps 32 bits too"
        )]
        bytes.extend_from_slice(&(part.len() as u32).to_be_bytes());
        bytes.extend_from_slice(part);
    }
    bytes
}

/// `toStoredEntry`
fn to_stored(paired: &PairedRosterDevice, secret_key: &[u8]) -> Result<Value, CryptoError> {
    let PairedRosterDevice { entry, access } = paired;
    let device = &entry.device;
    let to_sign = access_signing_bytes(&device.device_id, &device.static_public_key, *access);
    let mut stored = json!({
        "deviceId": device.device_id,
        "staticPublicKeyHex": bytes_to_hex(&device.static_public_key),
        "displayName": device.display_name,
        "capabilities": device.capabilities,
        "pairedAt": device.paired_at,
        "expiresAt": device.expires_at,
        "signatureHex": bytes_to_hex(&entry.signature),
        "accessLevel": access.access_level.as_str(),
    });
    if access.added_by_dev_rig {
        stored["addedBy"] = DEV_RIG_MARK.into();
    }
    stored["accessSignatureHex"] = bytes_to_hex(&ed25519_sign(&to_sign, secret_key)?).into();
    Ok(stored)
}

/// Why a file that could be read is no roster: the error the original throws there.
fn wrong_shape(what: &str) -> Failure {
    Failure::named("TypeError", what)
}

fn hex_member(stored: &Map<String, Value>, name: &str) -> Result<Vec<u8>, Failure> {
    let text = stored.get(name).and_then(Value::as_str);
    let text = text.ok_or_else(|| wrong_shape("hex string expected"))?;
    hex_to_bytes(text).map_err(|error| Failure::named("RangeError", &error.to_string()))
}

/// One entry of the file, or `None` when its signature does not hold.
///
/// An error makes the whole file count as unreadable, as in the original: a member that is no hex, a
/// signature of another length, or a list of verbs that is none.
fn read_entry(stored: &Value, public_key: &[u8]) -> Result<Option<PairedRosterDevice>, Failure> {
    let stored = stored
        .as_object()
        .ok_or_else(|| wrong_shape("a roster entry is no object"))?;
    let static_public_key = hex_member(stored, "staticPublicKeyHex")?;
    let signature = hex_member(stored, "signatureHex")?;
    let capabilities = stored.get("capabilities").and_then(Value::as_array);
    let capabilities = capabilities.ok_or_else(|| wrong_shape("the capabilities are no list"))?;
    let signature: [u8; ED25519_SIGNATURE_LENGTH] =
        exact_length(&signature, "ed25519 signature").map_err(|error| Failure::of(&error))?;

    // No signature this app wrote covers a value of another type.
    let text = |name: &str| stored.get(name).and_then(Value::as_str).map(str::to_owned);
    let read = || {
        Some(RosterDevice {
            device_id: text("deviceId")?,
            static_public_key: static_public_key.try_into().ok()?,
            display_name: text("displayName")?,
            capabilities: capabilities
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
            paired_at: text("pairedAt")?,
            expires_at: match stored.get("expiresAt") {
                None | Some(Value::Null) => None,
                Some(expires_at) => Some(expires_at.as_str()?.to_owned()),
            },
        })
    };
    let Some(device) = read() else {
        return Ok(None);
    };
    let entry = RosterDeviceEntry { device, signature };
    if !entry
        .verify(public_key)
        .map_err(|error| Failure::of(&error))?
    {
        return Ok(None);
    }
    let access = read_access(stored, &entry.device, public_key);
    Ok(Some(PairedRosterDevice { entry, access }))
}

/// `readStoredAccess`
fn read_access(
    stored: &Map<String, Value>,
    device: &RosterDevice,
    public_key: &[u8],
) -> DeviceAccess {
    if !["accessLevel", "addedBy", "accessSignatureHex"]
        .iter()
        .any(|name| stored.contains_key(*name))
    {
        return LEGACY_ACCESS;
    }
    let text = |name: &str| stored.get(name).and_then(Value::as_str);
    let read = || {
        let access = DeviceAccess {
            access_level: MobileAccessLevel::from_wire(text("accessLevel")?)?,
            added_by_dev_rig: text("addedBy") == Some(DEV_RIG_MARK),
        };
        let signature = hex_to_bytes(text("accessSignatureHex")?).ok()?;
        let signed = access_signing_bytes(&device.device_id, &device.static_public_key, access);
        ed25519_verify(&signature, &signed, public_key)
            .ok()?
            .then_some(access)
    };
    read().unwrap_or(TAMPERED_ACCESS)
}

fn parse_roster(raw: &str) -> Result<PairedDeviceRoster, Failure> {
    let stored =
        parse_json(raw).map_err(|error| Failure::named("SyntaxError", &error.to_string()))?;
    let stored = stored
        .as_object()
        .ok_or_else(|| wrong_shape("the roster is no object"))?;
    let public_key = hex_member(stored, "masterSigningPublicKeyHex")?;
    let entries = stored.get("devices").and_then(Value::as_array);
    let entries = entries.ok_or_else(|| wrong_shape("the devices are no list"))?;
    let mut devices = Vec::new();
    for entry in entries {
        devices.extend(read_entry(entry, &public_key)?);
    }
    Ok(PairedDeviceRoster {
        // Without an entry the original never looks at the length.
        master_signing_public_key: exact_length(&public_key, "ed25519 public key")
            .map_err(|error| Failure::of(&error))?,
        devices,
    })
}

/// `isAbsentFile`: the path, or a folder on it, does not exist.
#[must_use]
pub fn is_absent_file(error: &io::Error) -> bool {
    matches!(system_code(error), Some("ENOENT" | "ENOTDIR"))
}

/// What the list is kept with.
pub struct RosterParts {
    /// `PATHS.configDir`
    pub config_folder: PathBuf,
    pub files: Arc<dyn Files>,
    pub writes: Arc<dyn GuardedWrites>,
    /// Deletes the file.
    pub secret_files: Arc<dyn SecretFiles>,
    pub reports: Arc<dyn BridgeReports>,
    pub clock: Arc<dyn Clock>,
}

/// Reads the file at every question, so what another copy of the app wrote counts.
///
/// Any thread may change it: a pairing ends on one of the runtime's.
pub struct RosterStore {
    path: PathBuf,
    parts: RosterParts,
    /// Held from the read to the write of one change.
    changing: Mutex<()>,
}

/// The list a change starts from.
struct ToChange {
    roster: PairedDeviceRoster,
    /// `false` when the file is there and could not be read. It may be whole, and writing would unpair every
    /// phone in it.
    may_save: bool,
}

impl RosterStore {
    #[must_use]
    pub fn new(parts: RosterParts) -> Self {
        Self {
            path: parts.config_folder.join(ROSTER_FILENAME),
            parts,
            changing: Mutex::default(),
        }
    }

    fn read(
        &self,
        identity: &BridgeIdentity,
        report_unreadable: bool,
    ) -> (PairedDeviceRoster, Option<io::Error>) {
        let empty = PairedDeviceRoster {
            master_signing_public_key: identity.master_signing_key_pair.public_key,
            devices: Vec::new(),
        };
        let report = |failure| {
            self.parts
                .reports
                .report(BridgeReport::at("roster_load", failure));
        };
        let bytes = match self.parts.files.read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if is_absent_file(&error) => return (empty, None),
            Err(error) => {
                if report_unreadable {
                    report(Failure::of(&error));
                }
                tracing::warn!(%error, "[mobile-bridge/roster-store] the roster could not be read");
                return (empty, Some(error));
            }
        };
        match parse_roster(&String::from_utf8_lossy(&bytes)) {
            Ok(roster) => (roster, None),
            Err(failure) => {
                tracing::warn!(
                    error = failure.name,
                    "[mobile-bridge/roster-store] failed to parse the roster, starting empty"
                );
                report(failure);
                (empty, None)
            }
        }
    }

    /// `loadRoster`: the phones whose entry holds. None when the file cannot be read.
    #[must_use]
    pub fn load(&self, identity: &BridgeIdentity) -> PairedDeviceRoster {
        self.read(identity, true).0
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.changing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `rosterToChange`. When the change may not be saved, the user is told as for a write that failed.
    fn to_change(&self, identity: &BridgeIdentity) -> ToChange {
        let (roster, unreadable) = self.read(identity, false);
        if let Some(error) = &unreadable {
            self.parts
                .writes
                .report_failure(error, ROSTER_WRITE_SOURCE, "read_before_write");
        }
        ToChange {
            roster,
            may_save: unreadable.is_none(),
        }
    }

    fn save(
        &self,
        identity: &BridgeIdentity,
        roster: &PairedDeviceRoster,
    ) -> Result<(), CryptoError> {
        let secret_key = &identity.master_signing_key_pair.secret_key;
        let devices: Result<Vec<Value>, CryptoError> = roster
            .devices
            .iter()
            .map(|device| to_stored(device, secret_key))
            .collect();
        let stored = json!({
            "masterSigningPublicKeyHex": bytes_to_hex(&roster.master_signing_public_key),
            "devices": devices?,
        });
        self.parts
            .writes
            .write_json(&self.path, &stored, ROSTER_WRITE_SOURCE);
        Ok(())
    }

    /// `replaceDeviceEntry`: signs the entry and puts it at the end, in place of the phone's old one.
    fn replace(
        &self,
        identity: &BridgeIdentity,
        ToChange {
            mut roster,
            may_save,
        }: ToChange,
        device: RosterDevice,
        access: DeviceAccess,
    ) -> Result<PairedDeviceRoster, RosterError> {
        roster
            .devices
            .retain(|other| other.device_id() != device.device_id);
        let entry = device.sign(&identity.master_signing_key_pair.secret_key)?;
        roster.devices.push(PairedRosterDevice { entry, access });
        if may_save {
            self.save(identity, &roster)?;
        }
        Ok(roster)
    }

    /// `addOrReplaceDevice`: the list with this phone, paired now. It has the phone also when the list could
    /// not be saved.
    ///
    /// # Errors
    /// When the entry cannot be signed.
    pub fn add_or_replace(
        &self,
        identity: &BridgeIdentity,
        device: AddDevice,
    ) -> Result<PairedDeviceRoster, RosterError> {
        let _changing = self.lock();
        let now = Timestamp::from_millisecond(self.parts.clock.now()).unwrap_or_default();
        let access = DeviceAccess {
            access_level: device.access_level.unwrap_or(MobileAccessLevel::Full),
            added_by_dev_rig: device.added_by_dev_rig,
        };
        let device = RosterDevice {
            device_id: device.device_id,
            static_public_key: device.static_public_key,
            display_name: device.display_name,
            capabilities: names_of(&device.capabilities),
            paired_at: to_iso_string(now),
            expires_at: device.expires_at,
        };
        self.replace(identity, self.to_change(identity), device, access)
    }

    /// Changes a phone that is paired. When the file cannot be read nobody knows whether it is, so the change
    /// is dropped, and the user is told.
    fn change(
        &self,
        identity: &BridgeIdentity,
        device_id: &str,
        change: impl FnOnce(&mut RosterDevice, &mut DeviceAccess),
    ) -> Result<PairedDeviceRoster, RosterError> {
        let _changing = self.lock();
        let to_change = self.to_change(identity);
        if !to_change.may_save {
            return Ok(to_change.roster);
        }
        let Some(existing) = to_change.roster.find(device_id) else {
            return Err(RefusalError::new(format!("No such paired device: {device_id}")).into());
        };
        let (mut device, mut access) = (existing.entry.device.clone(), existing.access);
        change(&mut device, &mut access);
        self.replace(identity, to_change, device, access)
    }

    /// `setDeviceCapabilities`: what the phone may do. It stays paired since when it was.
    ///
    /// # Errors
    /// When no such phone is paired.
    pub fn set_capabilities(
        &self,
        identity: &BridgeIdentity,
        device_id: &str,
        capabilities: &[CapabilityVerb],
        access_level: MobileAccessLevel,
    ) -> Result<PairedDeviceRoster, RosterError> {
        self.change(identity, device_id, |device, access| {
            device.capabilities = names_of(capabilities);
            access.access_level = access_level;
        })
    }

    /// `setDeviceDisplayName`
    ///
    /// # Errors
    /// When no such phone is paired.
    pub fn set_display_name(
        &self,
        identity: &BridgeIdentity,
        device_id: &str,
        display_name: &str,
    ) -> Result<PairedDeviceRoster, RosterError> {
        self.change(identity, device_id, |device, _| {
            display_name.clone_into(&mut device.display_name);
        })
    }

    /// `markDevRigDevice`: marks a phone from before there was a mark, and names it.
    ///
    /// # Errors
    /// When no such phone is paired.
    pub fn mark_dev_rig(
        &self,
        identity: &BridgeIdentity,
        device_id: &str,
        display_name: &str,
    ) -> Result<PairedDeviceRoster, RosterError> {
        self.change(identity, device_id, |device, access| {
            display_name.clone_into(&mut device.display_name);
            access.added_by_dev_rig = true;
        })
    }

    /// `revokeDevice`: the list without this phone. Taking it off is half of it: the phone still knows this
    /// computer's old key, so the caller makes new keys.
    ///
    /// # Errors
    /// When the list cannot be signed.
    pub fn revoke(
        &self,
        identity: &BridgeIdentity,
        device_id: &str,
    ) -> Result<PairedDeviceRoster, RosterError> {
        let _changing = self.lock();
        let ToChange {
            mut roster,
            may_save,
        } = self.to_change(identity);
        roster
            .devices
            .retain(|device| device.device_id() != device_id);
        if may_save {
            self.save(identity, &roster)?;
        }
        Ok(roster)
    }

    /// `clearRoster`. A file that cannot be deleted stays, and only the log tells.
    pub fn clear(&self) {
        if let Err(error) = self.parts.secret_files.remove(&self.path) {
            tracing::warn!(%error, "[mobile-bridge/roster-store] failed to clear roster");
        }
    }
}

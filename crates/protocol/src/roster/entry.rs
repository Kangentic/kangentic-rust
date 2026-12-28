//! One paired phone in the roster, signed by the desktop.
//!
//! The roster says who is paired, never the relay. Keeping it on disk, and changing the keys when a phone
//! is removed, is the desktop's job.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::capabilities::verbs::{CapabilitySet, CapabilityVerb};
use crate::crypto::CryptoError;
use crate::crypto::primitives::{
    ED25519_KEY_LENGTH, ED25519_SIGNATURE_LENGTH, X25519_KEY_LENGTH, ed25519_sign, ed25519_verify,
};

/// What the signature covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterDevice {
    /// Made from the phone's public key by the caller.
    pub device_id: String,
    pub static_public_key: [u8; X25519_KEY_LENGTH],
    pub display_name: String,
    /// The names as they were signed. A verb this build does not know stays in the list, or the
    /// signature would no longer match. [`capability_set`](Self::capability_set) drops it.
    pub capabilities: Vec<String>,
    /// ISO 8601.
    pub paired_at: String,
    /// ISO 8601, or `None` for a phone that stays paired.
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterDeviceEntry {
    pub device: RosterDevice,
    pub signature: [u8; ED25519_SIGNATURE_LENGTH],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRoster {
    /// The desktop's signing key. Every entry has to match it.
    pub master_signing_public_key: [u8; ED25519_KEY_LENGTH],
    pub devices: Vec<RosterDeviceEntry>,
}

impl RosterDevice {
    /// The bytes that are signed. Each part has its length in front, so moving a letter from one part to
    /// the next gives other bytes.
    #[must_use]
    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut names: Vec<&str> = self.capabilities.iter().map(String::as_str).collect();
        // JavaScript sorts text by its UTF-16 units.
        names.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
        let names = names.join(",");
        let parts: [&[u8]; 6] = [
            self.device_id.as_bytes(),
            &self.static_public_key,
            self.display_name.as_bytes(),
            names.as_bytes(),
            self.paired_at.as_bytes(),
            self.expires_at.as_deref().unwrap_or_default().as_bytes(),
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

    /// The entry, signed with the desktop's key.
    ///
    /// # Errors
    /// When the key is not 32 bytes.
    pub fn sign(self, master_signing_secret_key: &[u8]) -> Result<RosterDeviceEntry, CryptoError> {
        let signature = ed25519_sign(&self.signing_bytes(), master_signing_secret_key)?;
        Ok(RosterDeviceEntry {
            device: self,
            signature,
        })
    }

    /// The verbs this phone holds. A name this build does not know is dropped.
    #[must_use]
    pub fn capability_set(&self) -> CapabilitySet {
        CapabilitySet::from_names(&self.capabilities)
    }

    /// Whether the phone's time is up. A date that cannot be read is never up, as in the original.
    ///
    /// Read are `YYYY-MM-DD` with a time and an offset, and alone, which is midnight UTC. The app writes only
    /// the first. The original's engine also reads a time with no offset, as local time, the hour 24, older
    /// forms such as `Jul 1 2026`, and a day past the month's end.
    #[must_use]
    pub fn is_expired(&self, now: Timestamp) -> bool {
        self.expires_at
            .as_deref()
            .and_then(read_date)
            .is_some_and(|expires| expires.as_millisecond() <= now.as_millisecond())
    }
}

/// `jiff` reads more forms than JavaScript does, so those are turned away first.
fn read_date(text: &str) -> Option<Timestamp> {
    let (day, time) = text.split_at_checked("YYYY-MM-DD".len())?;
    let date: Date = day.parse().ok()?;
    if date.to_string() != day {
        return None;
    }
    if time.is_empty() {
        return TimeZone::UTC.to_timestamp(date.at(0, 0, 0, 0)).ok();
    }
    let has_minutes = time.as_bytes().get("T00".len()) == Some(&b':');
    let offset_has_minutes = !matches!(time.as_bytes(), [.., b'+' | b'-', _, _]);
    if !has_minutes || !offset_has_minutes || time.contains(['[', ',']) {
        return None;
    }
    text.parse().ok()
}

impl RosterDeviceEntry {
    /// Whether the desktop signed this entry as it is.
    ///
    /// # Errors
    /// When the key is not 32 bytes.
    pub fn verify(&self, master_signing_public_key: &[u8]) -> Result<bool, CryptoError> {
        ed25519_verify(
            &self.signature,
            &self.device.signing_bytes(),
            master_signing_public_key,
        )
    }
}

impl DeviceRoster {
    #[must_use]
    pub fn find(&self, device_id: &str) -> Option<&RosterDeviceEntry> {
        self.devices
            .iter()
            .find(|entry| entry.device.device_id == device_id)
    }
}

/// The names a roster entry keeps for these verbs.
#[must_use]
pub fn roster_capabilities(capabilities: &CapabilitySet) -> Vec<String> {
    capabilities
        .iter()
        .map(CapabilityVerb::as_str)
        .map(str::to_owned)
        .collect()
}

//! Pairs the phone of a development setup without a QR code, through two files in the project's folder.
//!
//! For builds made for development only. The app makes no [`DevQuickPair`] in any other build, because a
//! program that can write those files would be paired with full control.

use std::any::Any;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use kangentic_analytics_push::mobile_bridge::push::registration_store::GuardedWrites;
use kangentic_analytics_push::outside::Files;
use kangentic_mobile_protocol::capabilities::levels::MobileAccessLevel;
use kangentic_mobile_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_mobile_protocol::crypto::primitives::{bytes_to_hex, exact_length, hex_to_bytes};
use kangentic_mobile_protocol::wire::json_value::parse_json;
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};
use serde_json::{Value, json};

use crate::identity::BridgeIdentity;
use crate::roster_store::{AddDevice, RosterError, RosterStore, is_absent_file};

const DESKTOP_FILE: &str = "desktop.json";
const PHONE_FILE: &str = "phone.json";
const DEV_DEVICE_DISPLAY_NAME: &str = "Dev phone";
const LEGACY_DEV_DEVICE_DISPLAY_NAME: &str = "Dev Quick Pair";

/// `devPairingDir`, in the folder the app was started in.
#[must_use]
pub fn dev_pairing_folder(working_folder: &Path) -> PathBuf {
    working_folder.join(".kangentic").join("mobile-dev-pairing")
}

/// What the phone link tells about itself.
pub trait DevPairingHost {
    /// `None` before the keys were read. Nothing is paired then.
    fn identity(&self) -> Option<BridgeIdentity>;
    fn relay_url(&self) -> String;
    fn on_roster_changed(&self);
}

pub struct DevQuickPairParts {
    /// [`dev_pairing_folder`]
    pub folder: PathBuf,
    pub host: Rc<dyn DevPairingHost>,
    pub roster: Arc<RosterStore>,
    pub files: Arc<dyn Files>,
    pub writes: Arc<dyn GuardedWrites>,
    pub watches: Rc<dyn FileWatches>,
}

#[derive(Default)]
struct State {
    watch: Option<Box<dyn Any>>,
    last_adopted_key: Option<String>,
}

pub struct DevQuickPair {
    this: Weak<Self>,
    parts: DevQuickPairParts,
    state: RefCell<State>,
}

fn is_phone_key(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
}

impl DevQuickPair {
    #[must_use]
    pub fn new(parts: DevQuickPairParts) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            parts,
            state: RefCell::default(),
        })
    }

    /// Writes this computer's key for the phone, adopts the phone, and watches for the next one. Calling it
    /// again changes nothing.
    pub fn reconcile(&self, enabled: bool) {
        if !enabled {
            self.stop();
            return;
        }
        self.publish_desktop_file();
        match self.adopt_phone_file() {
            Ok(()) => self.start_watching(),
            Err(error) => tracing::warn!(%error, "[mobile-bridge/dev-quick-pair] reconcile failed"),
        }
    }

    pub fn stop(&self) {
        let watch = self.state.borrow_mut().watch.take();
        drop(watch);
    }

    fn publish_desktop_file(&self) {
        let Some(identity) = self.parts.host.identity() else {
            return;
        };
        let payload = json!({
            "desktopStaticPublicKey": bytes_to_hex(&identity.static_key_pair.public_key),
            "relayUrl": self.parts.host.relay_url(),
        });
        let path = self.parts.folder.join(DESKTOP_FILE);
        self.parts
            .writes
            .write_json(&path, &payload, "mobile_bridge_dev_quick_pair");
    }

    fn read_phone_key(&self) -> Option<String> {
        let bytes = match self.parts.files.read(&self.parts.folder.join(PHONE_FILE)) {
            Ok(bytes) => bytes,
            Err(error) => {
                if !is_absent_file(&error) {
                    tracing::warn!(%error, "[mobile-bridge/dev-quick-pair] unreadable phone.json");
                }
                return None;
            }
        };
        match parse_json(&String::from_utf8_lossy(&bytes)) {
            Ok(payload) => payload
                .get("phonePublicKey")
                .and_then(Value::as_str)
                .filter(|key| is_phone_key(key))
                .map(str::to_owned),
            Err(error) => {
                tracing::warn!(%error, "[mobile-bridge/dev-quick-pair] unreadable phone.json");
                None
            }
        }
    }

    /// A phone that is paired keeps its name and what it may do: the owner may have changed either.
    fn adopt_phone_file(&self) -> Result<(), RosterError> {
        let Some(key) = self.read_phone_key() else {
            return Ok(());
        };
        if self.state.borrow().last_adopted_key.as_ref() == Some(&key) {
            return Ok(());
        }
        let DevQuickPairParts { host, roster, .. } = &self.parts;
        let Some(identity) = host.identity() else {
            return Ok(());
        };
        let loaded = roster.load(&identity);
        self.state.borrow_mut().last_adopted_key = Some(key.clone());
        if let Some(existing) = loaded.find(&key) {
            if existing.access.added_by_dev_rig {
                return Ok(());
            }
            let display_name = match existing.device().display_name.as_str() {
                LEGACY_DEV_DEVICE_DISPLAY_NAME => DEV_DEVICE_DISPLAY_NAME,
                other => other,
            };
            roster.mark_dev_rig(&identity, &key, display_name)?;
            host.on_roster_changed();
            return Ok(());
        }
        let device = AddDevice {
            static_public_key: exact_length(&hex_to_bytes(&key)?, "x25519 public key")?,
            display_name: DEV_DEVICE_DISPLAY_NAME.to_owned(),
            capabilities: CapabilityVerb::ALL.to_vec(),
            expires_at: None,
            access_level: Some(MobileAccessLevel::Full),
            added_by_dev_rig: true,
            device_id: key.clone(),
        };
        roster.add_or_replace(&identity, device)?;
        tracing::info!(
            "[mobile-bridge/dev-quick-pair] adopted dev phone {}... at Full control",
            &key[..12]
        );
        host.on_roster_changed();
        Ok(())
    }

    fn start_watching(&self) {
        if self.state.borrow().watch.is_some() {
            return;
        }
        // The watch that is told of a failure is always the one held here, because dropping one ends it.
        let this = self.this.clone();
        let listener = move |event| {
            if let Some(this) = this.upgrade() {
                this.on_watch_event(event);
            }
        };
        let folder = self.parts.folder.to_string_lossy();
        match self.parts.watches.watch(&folder, Box::new(listener)) {
            Ok(watch) => self.state.borrow_mut().watch = Some(watch),
            Err(error) => {
                tracing::warn!(%error, "[mobile-bridge/dev-quick-pair] could not watch the pairing directory");
            }
        }
    }

    fn on_watch_event(&self, event: WatchEvent) {
        match event {
            WatchEvent::Changed(entry) if entry.as_deref() == Some(PHONE_FILE) => {
                // The same key written again counts as a new phone.
                self.state.borrow_mut().last_adopted_key = None;
                if let Err(error) = self.adopt_phone_file() {
                    tracing::warn!(%error, "[mobile-bridge/dev-quick-pair] the phone was not adopted");
                }
            }
            WatchEvent::Changed(_) => {}
            WatchEvent::Failed => {
                tracing::warn!("[mobile-bridge/dev-quick-pair] the pairing directory watch failed");
                // The next reconcile watches again.
                self.stop();
            }
        }
    }
}

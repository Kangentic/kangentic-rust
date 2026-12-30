//! The cases of `dev-quick-pair-adopt.test.ts` and `dev-quick-pair-watch-error.test.ts`.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_protocol::capabilities::levels::MobileAccessLevel;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};

use super::logged::lines_of;
use crate::dev_quick_pair::{DevPairingHost, DevQuickPair, DevQuickPairParts, dev_pairing_folder};
use crate::identity::BridgeIdentity;
use crate::roster_store::{AddDevice, RosterStore};
use crate::testing::{KeptReports, MemoryDisk, identity};

pub(super) const PHONE: &str = "/project/.kangentic/mobile-dev-pairing/phone.json";
pub(super) const DESKTOP: &str = "/project/.kangentic/mobile-dev-pairing/desktop.json";

#[derive(Default)]
struct Host {
    changes: Cell<u32>,
    /// Secure storage gives no keys.
    keyless: Cell<bool>,
}

impl DevPairingHost for Host {
    fn identity(&self) -> Option<BridgeIdentity> {
        (!self.keyless.get()).then(identity)
    }

    fn relay_url(&self) -> String {
        "wss://relay.example".to_owned()
    }

    fn on_roster_changed(&self) {
        self.changes.set(self.changes.get() + 1);
    }
}

type Listener = Rc<dyn Fn(WatchEvent)>;

#[derive(Default)]
pub(super) struct Watches {
    listeners: RefCell<Vec<Listener>>,
    pub(super) open: Rc<Cell<u32>>,
    /// The folder cannot be watched.
    refuses: Cell<bool>,
}

struct Open(Rc<Cell<u32>>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl FileWatches for Watches {
    fn watch(&self, _path: &str, listener: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        if self.refuses.get() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.listeners.borrow_mut().push(listener.into());
        self.open.set(self.open.get() + 1);
        Ok(Box::new(Open(Rc::clone(&self.open))))
    }
}

struct Rig {
    pair: Rc<DevQuickPair>,
    disk: Arc<MemoryDisk>,
    roster: Arc<RosterStore>,
    host: Rc<Host>,
    watches: Rc<Watches>,
}

pub(super) fn phone_file(digits: &str) -> String {
    format!(r#"{{"phonePublicKey":"{}"}}"#, digits.repeat(32))
}

fn rig(phone: Option<&str>) -> Rig {
    let disk = Arc::new(MemoryDisk::default());
    if let Some(text) = phone {
        disk.put(PHONE, text);
    }
    let roster = Arc::new(super::roster::store(
        &disk,
        &Arc::new(KeptReports::default()),
    ));
    let (host, watches) = (Rc::new(Host::default()), Rc::new(Watches::default()));
    let pair = DevQuickPair::new(DevQuickPairParts {
        folder: dev_pairing_folder(Path::new("/project")),
        host: host.clone(),
        roster: Arc::clone(&roster),
        files: disk.clone(),
        writes: disk.clone(),
        watches: watches.clone(),
    });
    Rig {
        pair,
        disk,
        roster,
        host,
        watches,
    }
}

impl Rig {
    fn names(&self) -> Vec<String> {
        let roster = self.roster.load(&identity());
        let names = roster.devices.iter();
        names
            .map(|paired| paired.device().display_name.clone())
            .collect()
    }

    fn pair_by_hand(
        &self,
        display_name: &str,
        access_level: MobileAccessLevel,
        added_by_dev_rig: bool,
    ) {
        let device = AddDevice {
            device_id: "ab".repeat(32),
            static_public_key: [0xab; 32],
            display_name: display_name.to_owned(),
            capabilities: vec![CapabilityVerb::ReadBoard],
            expires_at: None,
            access_level: Some(access_level),
            added_by_dev_rig,
        };
        self.roster.add_or_replace(&identity(), device).unwrap();
    }

    fn tell(&self, listener: usize, event: WatchEvent) {
        let listener = Rc::clone(&self.watches.listeners.borrow()[listener]);
        listener(event);
    }
}

#[test]
fn a_new_phone_gets_full_control_and_the_mark() {
    let rig = rig(Some(&phone_file("ab")));
    rig.pair.reconcile(true);
    let roster = rig.roster.load(&identity());
    let phone = roster.find(&"ab".repeat(32)).unwrap();
    assert_eq!(phone.device().display_name, "Dev phone");
    assert_eq!(phone.device().capabilities.len(), CapabilityVerb::ALL.len());
    assert_eq!(phone.access.access_level, MobileAccessLevel::Full);
    assert!(phone.access.added_by_dev_rig);
    assert_eq!(rig.host.changes.get(), 1);
    let desktop = &rig.disk.files()[DESKTOP];
    let expected = format!(
        "{{\n  \"desktopStaticPublicKey\": \"{}\",\n  \"relayUrl\": \"wss://relay.example\"\n}}\n",
        "02".repeat(32)
    );
    assert_eq!(*desktop, expected);

    rig.pair.reconcile(true);
    assert_eq!(rig.host.changes.get(), 1);
}

#[test]
fn a_marked_phone_stays_as_its_owner_set_it() {
    let rig = rig(Some(&phone_file("ab")));
    rig.pair_by_hand("My test phone", MobileAccessLevel::View, true);
    let before = rig.disk.files();
    rig.pair.reconcile(true);
    let mut after = rig.disk.files();
    after.remove(DESKTOP);
    assert_eq!(after, before);
    assert_eq!(rig.host.changes.get(), 0);
}

#[test]
fn a_phone_without_the_mark_gets_it_and_only_the_old_default_name_changes() {
    for (name, expected) in [
        ("Dev Quick Pair", "Dev phone"),
        ("Pixel on the desk", "Pixel on the desk"),
    ] {
        let rig = rig(Some(&phone_file("ab")));
        rig.pair_by_hand(name, MobileAccessLevel::View, false);
        rig.pair.reconcile(true);
        assert_eq!(rig.names(), [expected]);
        let roster = rig.roster.load(&identity());
        assert!(roster.devices[0].access.added_by_dev_rig);
        assert_eq!(
            roster.devices[0].access.access_level,
            MobileAccessLevel::View
        );
        assert_eq!(roster.devices[0].device().capabilities, ["read-board"]);
        assert_eq!(rig.host.changes.get(), 1);
    }
}

#[test]
fn a_file_with_no_key_adopts_nobody() {
    let upper = phone_file("AB");
    for file in [
        None,
        Some("{half"),
        Some("null"),
        Some("{}"),
        Some(upper.as_str()),
    ] {
        let rig = rig(file);
        rig.pair.reconcile(true);
        assert!(rig.names().is_empty());
        assert_eq!(rig.watches.open.get(), 1);
    }
}

#[test]
fn a_phone_written_later_is_adopted() {
    let rig = rig(None);
    rig.pair.reconcile(true);
    rig.disk.put(PHONE, &phone_file("ab"));
    rig.tell(0, WatchEvent::Changed(Some("desktop.json".to_owned())));
    assert!(rig.names().is_empty());
    rig.tell(0, WatchEvent::Changed(Some("phone.json".to_owned())));
    assert_eq!(rig.names(), ["Dev phone"]);

    // The same key counts again, for a phone that was removed meanwhile.
    rig.roster.revoke(&identity(), &"ab".repeat(32)).unwrap();
    rig.pair.reconcile(true);
    assert!(rig.names().is_empty());
    rig.tell(0, WatchEvent::Changed(Some("phone.json".to_owned())));
    assert_eq!(rig.names(), ["Dev phone"]);

    rig.pair.reconcile(false);
    assert_eq!(rig.watches.open.get(), 0);
}

#[test]
fn a_watch_that_fails_is_let_go_and_the_next_reconcile_starts_another() {
    let rig = rig(None);
    rig.pair.reconcile(true);
    rig.pair.reconcile(true);
    assert_eq!(rig.watches.listeners.borrow().len(), 1);
    rig.tell(0, WatchEvent::Failed);
    assert_eq!(rig.watches.open.get(), 0);
    rig.pair.reconcile(true);
    assert_eq!(rig.watches.listeners.borrow().len(), 2);
    assert_eq!(rig.watches.open.get(), 1);
}

#[test]
fn without_keys_nothing_is_written_and_nobody_is_adopted() {
    let rig = rig(Some(&phone_file("ab")));
    rig.host.keyless.set(true);
    let before = rig.disk.files();
    rig.pair.reconcile(true);
    assert_eq!(rig.disk.files(), before);
    assert_eq!(rig.host.changes.get(), 0);
}

#[test]
fn an_adopted_phone_is_named_in_the_log_by_the_start_of_its_key() {
    let rig = rig(Some(&phone_file("ab")));
    let lines = lines_of(|| rig.pair.reconcile(true));
    assert_eq!(
        lines,
        ["[mobile-bridge/dev-quick-pair] adopted dev phone abababababab... at Full control"]
    );
}

#[test]
fn a_phone_file_that_cannot_be_read_adopts_nobody_and_the_log_says_so() {
    let rig = rig(Some(&phone_file("ab")));
    *rig.disk.read_fails.lock().unwrap() = Some(io::ErrorKind::PermissionDenied);
    let lines = lines_of(|| rig.pair.reconcile(true));
    assert_eq!(
        lines,
        ["[mobile-bridge/dev-quick-pair] unreadable phone.json"]
    );
    *rig.disk.read_fails.lock().unwrap() = None;
    assert!(rig.names().is_empty());
}

#[test]
fn a_folder_that_cannot_be_watched_is_logged() {
    let rig = rig(None);
    rig.watches.refuses.set(true);
    let lines = lines_of(|| rig.pair.reconcile(true));
    assert_eq!(
        lines,
        ["[mobile-bridge/dev-quick-pair] could not watch the pairing directory"]
    );
}

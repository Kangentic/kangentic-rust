//! The list of paired phones, against the recording and the files it left.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use kangentic_protocol::capabilities::levels::MobileAccessLevel;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::primitives::{bytes_to_hex, hex_to_bytes};
use serde_json::{Value, json};

use super::logged::lines_of;
use crate::roster_store::{AddDevice, PairedDeviceRoster, RosterError, RosterParts, RosterStore};
use crate::testing::{FixedDate, KeptReports, MemoryDisk, cases, identity};

pub(super) fn store(disk: &Arc<MemoryDisk>, reports: &Arc<KeptReports>) -> RosterStore {
    RosterStore::new(RosterParts {
        config_folder: PathBuf::from("/config"),
        files: disk.clone(),
        writes: disk.clone(),
        secret_files: disk.clone(),
        reports: reports.clone(),
        clock: FixedDate::now(),
    })
}

fn shown(roster: &PairedDeviceRoster) -> Value {
    let devices: Vec<Value> = roster
        .devices
        .iter()
        .map(|paired| {
            let device = paired.device();
            json!({
                "deviceId": device.device_id,
                "staticPublicKey": bytes_to_hex(&device.static_public_key),
                "displayName": device.display_name,
                "capabilities": device.capabilities,
                "pairedAt": device.paired_at,
                "expiresAt": device.expires_at,
                "accessLevel": paired.access.access_level.as_str(),
                "addedByDevRig": paired.access.added_by_dev_rig,
            })
        })
        .collect();
    json!({ "key": bytes_to_hex(&roster.master_signing_public_key), "devices": devices })
}

fn verbs(names: &Value) -> Vec<CapabilityVerb> {
    let names = names.as_array().unwrap().iter();
    names
        .map(|name| CapabilityVerb::from_wire(name.as_str().unwrap()).unwrap())
        .collect()
}

fn level(name: &Value) -> Option<MobileAccessLevel> {
    name.as_str()
        .map(|name| MobileAccessLevel::from_wire(name).unwrap())
}

fn take_step(store: &RosterStore, step: &[Value]) -> Value {
    let identity = identity();
    let text = |at: usize| step[at].as_str().unwrap();
    let result: Result<PairedDeviceRoster, RosterError> = match text(0) {
        "load" => Ok(store.load(&identity)),
        "add" => {
            let input = &step[1];
            store.add_or_replace(
                &identity,
                AddDevice {
                    device_id: input["deviceId"].as_str().unwrap().to_owned(),
                    static_public_key: hex_to_bytes(input["key"].as_str().unwrap())
                        .unwrap()
                        .try_into()
                        .unwrap(),
                    display_name: input["displayName"].as_str().unwrap().to_owned(),
                    capabilities: verbs(&input["capabilities"]),
                    expires_at: input["expiresAt"].as_str().map(str::to_owned),
                    access_level: level(&input["accessLevel"]),
                    added_by_dev_rig: input["addedByDevRig"] == true,
                },
            )
        }
        "grant" => store.set_capabilities(
            &identity,
            text(1),
            &verbs(&step[2]),
            level(&step[3]).unwrap(),
        ),
        "rename" => store.set_display_name(&identity, text(1), text(2)),
        "mark" => store.mark_dev_rig(&identity, text(1), text(2)),
        "revoke" => store.revoke(&identity, text(1)),
        _ => {
            store.clear();
            return Value::Null;
        }
    };
    match result {
        Ok(roster) => shown(&roster),
        Err(RosterError::Refused(error)) => {
            json!({ "threw": "RefusalError", "message": error.to_string() })
        }
        Err(error) => json!({ "threw": "Error", "message": error.to_string() }),
    }
}

#[test]
fn roster() {
    for case in cases("roster") {
        let disk = MemoryDisk::with(case.files());
        let reports = Arc::new(KeptReports::default());
        let store = store(&disk, &reports);
        let steps: Vec<Vec<Value>> = case.argument(1);
        let answers: Vec<Value> = steps.iter().map(|step| take_step(&store, step)).collect();
        case.assert_returns(&json!({
            "answers": answers,
            "reports": reports.all(),
            "failures": *disk.failures.lock().unwrap(),
        }));
        case.assert_files(&disk.files());
    }
}

/// Such a list is not a missing one. A new one in its place would unpair every phone.
#[test]
fn a_list_on_a_network_share_that_does_not_answer_is_not_written_over() {
    let disk = MemoryDisk::with(&BTreeMap::new());
    let store = store(&disk, &Arc::new(KeptReports::default()));
    let add = |id: &str| {
        store.add_or_replace(
            &identity(),
            AddDevice {
                device_id: id.to_owned(),
                static_public_key: [3; 32],
                display_name: id.to_owned(),
                capabilities: Vec::new(),
                expires_at: None,
                access_level: None,
                added_by_dev_rig: false,
            },
        )
    };
    add("phone-1").unwrap();
    let before = disk.files();
    assert_eq!(before.len(), 1);
    disk.lost_share.store(true, Ordering::Relaxed);
    let _ = add("phone-2");
    assert_eq!(disk.files(), before);
    disk.lost_share.store(false, Ordering::Relaxed);
    assert_eq!(store.load(&identity()).devices.len(), 1);
}

#[test]
fn a_list_that_cannot_be_deleted_stays_and_the_log_says_so() {
    let disk = MemoryDisk::with(&BTreeMap::new());
    let store = store(&disk, &Arc::new(KeptReports::default()));
    let device = AddDevice {
        device_id: "phone-1".to_owned(),
        static_public_key: [3; 32],
        display_name: "Phone".to_owned(),
        capabilities: Vec::new(),
        expires_at: None,
        access_level: None,
        added_by_dev_rig: false,
    };
    store.add_or_replace(&identity(), device).unwrap();
    let before = disk.files();
    *disk.remove_fails.lock().unwrap() = Some(io::ErrorKind::PermissionDenied);
    let lines = lines_of(|| store.clear());
    assert_eq!(
        lines,
        ["[mobile-bridge/roster-store] failed to clear roster"]
    );
    assert_eq!(disk.files(), before);
}

//! The user's own notification sounds. The cases no recording has are those of `custom-sound.test.ts`.

use std::io::ErrorKind;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_notifications::custom_sound::{CustomSoundError, CustomSounds, SoundDialog};
use kangentic_shared_types::{NotificationEventKey, OrUnknown};
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::load;

const SOUND: &str = "/data/notification-sounds/onAgentIdle.wav";
const SOURCE: &str = "/music/gong.wav";

fn sounds(disk: &Arc<FakeDisk>) -> CustomSounds {
    CustomSounds {
        files: disk.clone(),
        platform: Platform::Linux,
        config_directory: "/data".to_owned(),
    }
}

fn idle() -> OrUnknown<NotificationEventKey> {
    serde_json::from_value(json!("onAgentIdle")).unwrap()
}

fn import(disk: &Arc<FakeDisk>) -> Value {
    json!(sounds(disk).import(&idle(), SOURCE).unwrap())
}

#[test]
fn takes_a_sound_as_the_original() {
    for case in load("custom-sound-imports") {
        let disk = Arc::new(FakeDisk::of(&case));
        case.assert_result(&sounds(&disk).import(&case.argument(0), &case.argument::<String>(1)));
        case.assert_files(&disk.files());
    }
    for case in load("custom-sound-reads") {
        let disk = Arc::new(FakeDisk::of(&case));
        let read = sounds(&disk).read(&case.argument(0));
        case.assert_result(&read.map(|bytes| bytes.map(|bytes| String::from_utf8(bytes).unwrap())));
    }
}

#[test]
fn refuses_a_file_over_two_megabytes() {
    let disk = Arc::new(FakeDisk::default());
    disk.put(SOUND, "old");
    // As `toFixed` rounds: 2.25 is halfway, and goes up.
    for (size, shown) in [(3 * 1024 * 1024, "3.0"), (2_359_296, "2.3")] {
        disk.put(SOURCE, vec![0; size]);
        let reason = format!("gong.wav is {shown} MB, over the 2 MB limit");
        assert_eq!(
            import(&disk),
            json!({ "status": "refused", "reason": reason })
        );
    }
    let kept = sounds(&disk).read(&idle()).unwrap();
    assert_eq!(kept.as_deref(), Some(&b"old"[..]));
    disk.put(SOURCE, vec![0; 2 * 1024 * 1024]);
    assert_eq!(import(&disk)["status"], "picked");
}

#[test]
fn a_copy_that_breaks_off_keeps_the_earlier_sound() {
    let folder = "/data/notification-sounds";
    let staged = format!("{SOUND}.importing");
    for (call, failing, reason) in [
        ("write", folder, format!("mkdir '{folder}'")),
        (
            "write",
            &staged,
            format!("copyfile '{SOURCE}' -> '{staged}'"),
        ),
        ("rename", &staged, format!("rename '{staged}' -> '{SOUND}'")),
    ] {
        let disk = Arc::new(FakeDisk::default());
        disk.put(SOUND, "old");
        disk.put(SOURCE, "new");
        let before = disk.files();
        disk.fail(call, failing, ErrorKind::StorageFull);
        let reason = format!("ENOSPC: no space left on device, {reason}");
        assert_eq!(
            import(&disk),
            json!({ "status": "refused", "reason": reason })
        );
        assert_eq!(disk.files(), before);
    }
}

#[test]
fn a_sound_that_cannot_be_read_is_an_error() {
    let disk = Arc::new(FakeDisk::default());
    disk.put("/data/notification-sounds/onAgentIdle.m4a", "m4a");
    disk.fail("read", SOUND, ErrorKind::IsADirectory);
    let error = sounds(&disk).read(&idle()).unwrap_err();
    assert!(
        matches!(error, CustomSoundError::Read(error) if error.kind() == ErrorKind::IsADirectory)
    );
}

#[tokio::test]
async fn asks_the_user_for_a_file() {
    let disk = Arc::new(FakeDisk::default());
    disk.put(SOURCE, "new");
    let sounds = sounds(&disk);
    for nothing in [None, Some(String::new())] {
        let picked = sounds.pick(&idle(), async |_| nothing).await.unwrap();
        assert_eq!(json!(picked), json!({ "status": "cancelled" }));
        assert_eq!(disk.files().len(), 1);
    }
    let ask = async |dialog: SoundDialog| {
        assert_eq!(dialog.filter_name, "Sound files");
        assert_eq!(dialog.extensions, ["wav", "mp3", "ogg", "m4a"]);
        Some(SOURCE.to_owned())
    };
    let picked = sounds.pick(&idle(), ask).await.unwrap();
    assert_eq!(
        json!(picked),
        json!({ "status": "picked", "fileName": "gong.wav" })
    );
    let unknown = serde_json::from_value(json!("../../secret")).unwrap();
    let refused = sounds
        .pick(&unknown, async |_| unreachable!("a dialog opened"))
        .await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "Unknown notification event"
    );
}

/// An earlier sound that stays would be the one that plays, so the user hears that the new one was not taken.
#[test]
fn refuses_a_sound_when_the_earlier_one_cannot_be_removed() {
    let disk = Arc::new(FakeDisk::default());
    let earlier = "/data/notification-sounds/onAgentIdle.mp3";
    disk.put(earlier, "old");
    disk.put(SOURCE, "new");
    disk.fail("remove", earlier, ErrorKind::PermissionDenied);
    let told = import(&disk);
    assert_eq!(told["status"], "refused");
    let reason = told["reason"].as_str().unwrap();
    assert!(reason.contains(&format!("unlink '{earlier}'")), "{reason}");
}

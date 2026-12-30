//! The styles are the original's, unchanged.

use std::{fs, io, path::Path};

use sha2::{Digest, Sha256};

fn lines(path: &str) -> io::Result<Vec<String>> {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))?;
    Ok(text.trim_end().lines().map(str::to_owned).collect())
}

/// The first line of the original loads Tailwind, which `app.css` does its own way.
#[test]
fn the_stylesheet_is_the_original_one() {
    let original =
        lines("../../../src/renderer/index.css").expect("the frozen original is in this repo");
    assert!(original[0].starts_with("@import"), "{}", original[0]);
    let ours = lines("styles/original.css").expect("styles/original.css");
    let theirs: Vec<String> = original[1..]
        .iter()
        .skip_while(|line| line.is_empty())
        .cloned()
        .collect();
    assert!(
        ours == theirs,
        "styles/original.css is not src/renderer/index.css after its first line"
    );
}

/// The package is there only after `npm install`, so the digest of its file stands in for it. The package
/// stays as 0.74.0 pins it, and so does this.
const ACTIVITY: &str = "f9e9261daafdc9b7846873aa78a660909cad76d1d36ef192459b864ed2e70a59";

#[test]
fn the_activity_motion_is_the_package_one() {
    let digest = |lines: &[String]| -> String {
        let bytes = Sha256::digest(lines.join("\n"));
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    };
    let ours = lines("styles/activity.css").expect("styles/activity.css");
    assert_eq!(
        digest(&ours),
        ACTIVITY,
        "styles/activity.css is not the one of @kangentic/branding"
    );
    if let Ok(package) =
        lines("../../../node_modules/@kangentic/branding/assets/activity/activity.css")
    {
        assert_eq!(digest(&package), ACTIVITY, "@kangentic/branding changed");
    }
}

/// A browser of another maker draws a ring of its own. Only a real window shows it:
/// `scripts/port-trials/board-both.mjs --look`.
#[test]
fn what_has_the_keyboard_gets_the_ring_of_electron() {
    let app = lines("styles/app.css").expect("styles/app.css").join(" ");
    let (_, ring) = app
        .split_once(":focus-visible {")
        .expect("a ring of our own");
    assert!(
        ring.trim_start().starts_with("outline-color: #e59700;"),
        "{ring}"
    );
}

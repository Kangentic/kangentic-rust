//! The styles are the original's, unchanged.

use std::{collections::HashMap, fs, io, path::Path};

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

/// The colors `name` has in the themes of a stylesheet, by the selector of the theme.
fn colors_of(css: &str, name: &str) -> HashMap<String, [u8; 3]> {
    let blocks = css.split('}').filter_map(|block| {
        let (head, body) = block.rsplit_once('{')?;
        let (_, value) = body.split_once(&format!("--kng-{name}:"))?;
        let digits = value.trim_start().strip_prefix('#')?.get(..6)?;
        let color = u32::from_str_radix(digits, 16).ok()?;
        let [_, red, green, blue] = color.to_be_bytes();
        let selector = head.trim().lines().last()?.trim().to_owned();
        Some((selector, [red, green, blue]))
    });
    blocks.collect()
}

fn luminance(color: [u8; 3]) -> f64 {
    let [red, green, blue] = color.map(|channel| {
        let channel = f64::from(channel) / 255.0;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn contrast(first: [u8; 3], second: [u8; 3]) -> f64 {
    let (first, second) = (luminance(first) + 0.05, luminance(second) + 0.05);
    first.max(second) / first.min(second)
}

/// The floors are those of the original's `theme-contrast.test.ts`.
#[test]
fn a_group_of_the_left_panel_is_readable_and_apart_from_the_panel_in_every_theme() {
    let original = lines("styles/original.css")
        .expect("styles/original.css")
        .join("\n");
    let app = lines("styles/app.css").expect("styles/app.css").join("\n");
    let (names, panels) = (
        colors_of(&original, "fg"),
        colors_of(&original, "surface-raised"),
    );
    let groups = colors_of(&app, "surface-group");
    assert_eq!(panels.len(), 12, "{panels:?}");
    for (theme, panel) in panels {
        let group = groups
            .get(&theme)
            .unwrap_or_else(|| panic!("{theme} has no color for a group"));
        let (name, apart) = (contrast(names[&theme], *group), contrast(panel, *group));
        assert!(name >= 4.5, "{theme}: the name of a group has {name}");
        assert!(
            apart > 1.03,
            "{theme}: a group stands {apart} from the panel"
        );
    }
}

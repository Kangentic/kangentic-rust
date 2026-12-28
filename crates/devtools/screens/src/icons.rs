//! The three lucide icons that only the developer tools draw. `ui-kit::icon` has those of `src/renderer/`, and its
//! script does not read `src/devtools/`. From lucide 1.94.0, under the license in `ui-kit`'s `LICENSE-lucide`.

use kangentic_ui_kit::icon::IconData;

fn icon(name: &str, shapes: &str) -> IconData {
    IconData::from_catalog(format!("lucide-{name}"), shapes.to_owned())
}

pub fn network() -> IconData {
    icon(
        "network",
        r#"<rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="9" y="2" width="6" height="6" rx="1"/><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3"/><path d="M12 12V8"/>"#,
    )
}

pub fn messages_square() -> IconData {
    icon(
        "messages-square",
        r#"<path d="M16 10a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 14.286V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"/><path d="M20 9a2 2 0 0 1 2 2v10.286a.71.71 0 0 1-1.212.502l-2.202-2.202A2 2 0 0 0 17.172 19H10a2 2 0 0 1-2-2v-1"/>"#,
    )
}

pub fn memory_stick() -> IconData {
    icon(
        "memory-stick",
        r#"<path d="M12 12v-2"/><path d="M12 18v-2"/><path d="M16 12v-2"/><path d="M16 18v-2"/><path d="M2 11h1.5"/><path d="M20 18v-2"/><path d="M20.5 11H22"/><path d="M4 18v-2"/><path d="M8 12v-2"/><path d="M8 18v-2"/><rect x="2" y="6" width="20" height="10" rx="2"/>"#,
    )
}

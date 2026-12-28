//! The color a phone draws a project in.

/// Twelve colors that read well on the phone's dark ground.
pub const PROJECT_ACCENT_PALETTE: [&str; 12] = [
    "#fbbf24", "#fb923c", "#fb7185", "#f472b6", "#c084fc", "#a78bfa", "#60a5fa", "#38bdf8",
    "#2dd4bf", "#34d399", "#4ade80", "#a3e635",
];

/// Always the same one for a project, so nothing has to be saved. It is FNV-1a over the id.
#[must_use]
pub fn project_accent_color(project_id: &str) -> &'static str {
    let hash = project_id
        .encode_utf16()
        .fold(0x811c_9dc5_u32, |hash, unit| {
            (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
        });
    PROJECT_ACCENT_PALETTE[hash as usize % PROJECT_ACCENT_PALETTE.len()]
}

//! How the viewer compares and which colors it takes: `diff-render-options.ts`.

use kangentic_shared_types::{OrUnknown, ThemeBase, ThemeMode};
use kangentic_ui_diff_editor::compare::Algorithm;
use kangentic_ui_diff_editor::tokens::Theme;

const LARGE_DIFF_CHAR_THRESHOLD: usize = 200_000;
const LARGE_DIFF_MAX_COMPUTATION_MS: u32 = 2_000;

/// How two texts are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffAlgorithmOptions {
    pub algorithm: Algorithm,
    /// `None` leaves the viewer's own limit.
    pub max_computation_time: Option<u32>,
}

/// The lengths are in UTF-16 units.
#[must_use]
pub const fn select_diff_algorithm_options(
    original_length: usize,
    modified_length: usize,
) -> DiffAlgorithmOptions {
    if original_length + modified_length > LARGE_DIFF_CHAR_THRESHOLD {
        DiffAlgorithmOptions {
            algorithm: Algorithm::Legacy,
            max_computation_time: Some(LARGE_DIFF_MAX_COMPUTATION_MS),
        }
    } else {
        DiffAlgorithmOptions {
            algorithm: Algorithm::Advanced,
            max_computation_time: None,
        }
    }
}

/// `monacoThemeForTheme`. A theme nobody knows is dark.
#[must_use]
pub fn viewer_theme(theme: &OrUnknown<ThemeMode>) -> Theme {
    match theme.known().map(ThemeMode::base) {
        Some(ThemeBase::Light) => Theme::Light,
        _ => Theme::Dark,
    }
}

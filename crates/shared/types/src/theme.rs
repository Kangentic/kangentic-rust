//! Themes.

use serde::{Deserialize, Serialize};

use crate::OrUnknown;
use crate::text_enum::string_enum;

string_enum! {
    /// `dark` and `light` are the neutral defaults (labelled Graphite and Paper); their ids predate
    /// the names and live in every config file, so they stay.
    pub enum ThemeMode {
        Dark = "dark",
        Light = "light",
        Rust = "rust",
        Clay = "clay",
        Moon = "moon",
        Forest = "forest",
        Ocean = "ocean",
        Ember = "ember",
        Sand = "sand",
        Mint = "mint",
        Sky = "sky",
        Peach = "peach",
    }
}

/// The three keys the theme resolves from; a `Pick` so main can pass a parsed config file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeChoice {
    /// The theme picked by hand.
    pub theme: OrUnknown<ThemeMode>,
    /// Follow the OS appearance: paint `themeDark` while the system is dark and `themeLight` while
    /// it is light, ignoring `theme`.
    pub theme_follows_system: bool,
    /// The theme for a light system appearance when following.
    pub theme_light: OrUnknown<ThemeMode>,
    /// The theme for a dark system appearance when following.
    pub theme_dark: OrUnknown<ThemeMode>,
}

/// Custom terminal color overrides, editable in the Terminal settings tab's Colors section.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TerminalColorOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

string_enum! {
    /// Whether a theme is light or dark underneath.
    pub enum ThemeBase {
        Dark = "dark",
        Light = "light",
    }
}

impl ThemeMode {
    /// The window's background, painted before the page draws.
    #[must_use]
    pub const fn background(self) -> &'static str {
        match self {
            Self::Dark => "#18181b",
            Self::Light => "#f5f5f4",
            Self::Rust => "#2d2017",
            Self::Clay => "#f6f1e8",
            Self::Moon => "#1a1d2e",
            Self::Forest => "#1a2318",
            Self::Ocean => "#0f1923",
            Self::Ember => "#1f1a17",
            Self::Sand => "#f5f0e8",
            Self::Mint => "#eef5f0",
            Self::Sky => "#edf3f8",
            Self::Peach => "#f8f0ec",
        }
    }

    /// The text color, which the Terminal tab offers as a terminal color.
    #[must_use]
    pub const fn foreground(self) -> &'static str {
        match self {
            Self::Dark => "#e4e4e7",
            Self::Light => "#292524",
            Self::Rust => "#ded4c8",
            Self::Clay => "#332e27",
            Self::Moon => "#c6c8d0",
            Self::Forest => "#c6cac4",
            Self::Ocean => "#c0c6ce",
            Self::Ember => "#ccc8c4",
            Self::Sand => "#3d3228",
            Self::Mint => "#1e3028",
            Self::Sky => "#1a2a3a",
            Self::Peach => "#3a2520",
        }
    }

    /// Whether the theme is light or dark underneath.
    #[must_use]
    pub const fn base(self) -> ThemeBase {
        match self {
            Self::Dark | Self::Rust | Self::Moon | Self::Forest | Self::Ocean | Self::Ember => {
                ThemeBase::Dark
            }
            Self::Light | Self::Clay | Self::Sand | Self::Mint | Self::Sky | Self::Peach => {
                ThemeBase::Light
            }
        }
    }
}

/// One tile of the Theme tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NamedTheme {
    pub id: ThemeMode,
    pub label: &'static str,
    /// `Some("kangentic")` for the product's own pair, which the grid marks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<&'static str>,
}

const fn named(id: ThemeMode, label: &'static str) -> NamedTheme {
    NamedTheme {
        id,
        label,
        group: None,
    }
}

const fn product(id: ThemeMode, label: &'static str) -> NamedTheme {
    NamedTheme {
        id,
        label,
        group: Some("kangentic"),
    }
}

/// Every theme once, in the order the Theme tab shows them.
pub const NAMED_THEMES: [NamedTheme; 12] = [
    named(ThemeMode::Dark, "Graphite"),
    product(ThemeMode::Rust, "Rust"),
    named(ThemeMode::Moon, "Moon"),
    named(ThemeMode::Forest, "Forest"),
    named(ThemeMode::Ocean, "Ocean"),
    named(ThemeMode::Ember, "Ember"),
    named(ThemeMode::Light, "Paper"),
    product(ThemeMode::Clay, "Clay"),
    named(ThemeMode::Sand, "Sand"),
    named(ThemeMode::Mint, "Mint"),
    named(ThemeMode::Sky, "Sky"),
    named(ThemeMode::Peach, "Peach"),
];

impl ThemeChoice {
    /// The theme the app paints. A theme of the wrong base, or one nobody knows, in the pair that follows
    /// the system gives way to `dark` or `light`. The hand-picked theme is returned as it is.
    #[must_use]
    pub fn resolve(&self, system_prefers_dark: bool) -> OrUnknown<ThemeMode> {
        if !self.theme_follows_system {
            return self.theme.clone();
        }
        let (choice, base, fallback) = if system_prefers_dark {
            (&self.theme_dark, ThemeBase::Dark, ThemeMode::Dark)
        } else {
            (&self.theme_light, ThemeBase::Light, ThemeMode::Light)
        };
        choice
            .known()
            .filter(|theme| theme.base() == base)
            .unwrap_or(fallback)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_colors_and_bases() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "theme-records") {
            let theme: ThemeMode = case.argument(0);
            case.assert_returns(&(theme.background(), theme.foreground(), theme.base()));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "named-themes") {
            case.assert_returns(&NAMED_THEMES);
        }
    }

    #[test]
    fn resolves_the_theme_to_paint() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "resolve-theme") {
            case.assert_returns(&case.argument::<ThemeChoice>(0).resolve(case.argument(1)));
        }
    }
}

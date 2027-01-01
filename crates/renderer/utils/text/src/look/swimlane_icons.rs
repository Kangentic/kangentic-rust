//! Which icon a column and a shortcut show. The elements that draw them are the screen's.
//!
//! A screen that draws a stored icon also listens to the registry, and calls
//! [`IconRegistry::warm_catalog`] while [`IconRegistry::is_pending`].

use std::rc::Rc;

use indexmap::IndexSet;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Swimlane, SwimlaneRole};

use crate::look::icon_registry::{CatalogIcon, IconRegistry, canonical_icon_name};

/// The stroke of a column's icon. The others keep lucide's own.
pub const COLUMN_ICON_STROKE_WIDTH: f64 = 1.75;

/// The color of the dot of a column that has no color.
pub const COLUMN_DOT_FALLBACK_COLOR: &str = "var(--color-fg-faint)";

const DEFAULT_SHORTCUT_ICON: &str = "hammer";

/// The icon of a To Do or Done column that has none of its own.
#[must_use]
pub const fn role_icon_name(role: SwimlaneRole) -> &'static str {
    match role {
        SwimlaneRole::Todo => "layers",
        SwimlaneRole::Done => "circle-check-big",
    }
}

fn icon_of(swimlane: &Swimlane) -> Option<&str> {
    swimlane.icon.as_deref().filter(|icon| !icon.is_empty())
}

fn role_icon_of(swimlane: &Swimlane) -> Option<&'static str> {
    let role = swimlane.role.as_ref().and_then(|role| role.known());
    role.map(role_icon_name)
}

/// The icons the columns have, but for the column `exclude_id`. The picker marks them as taken.
#[must_use]
pub fn used_icons(swimlanes: &[Swimlane], exclude_id: Option<&str>) -> IndexSet<String> {
    let others = swimlanes
        .iter()
        .filter(|swimlane| Some(swimlane.id.as_str()) != exclude_id);
    let name_of = |swimlane| match icon_of(swimlane) {
        Some(icon) => Some(canonical_icon_name(icon)),
        None => role_icon_of(swimlane),
    };
    others.filter_map(name_of).map(str::to_owned).collect()
}

/// The icon a column shows now, or `None` for a dot in its color.
#[must_use]
pub fn swimlane_icon_name<'a>(swimlane: &'a Swimlane, icons: &IconRegistry) -> Option<&'a str> {
    let own = icon_of(swimlane).filter(|icon| icons.resolve(Some(icon)).is_some());
    own.or_else(|| role_icon_of(swimlane))
}

/// The icon of a shortcut, which is a hammer when it has none or its name is unknown.
#[must_use]
pub fn shortcut_icon(name: Option<&str>, icons: &IconRegistry) -> Option<Rc<CatalogIcon>> {
    let name = name
        .filter(|name| !name.is_empty())
        .unwrap_or(DEFAULT_SHORTCUT_ICON);
    icons
        .resolve(Some(name))
        .or_else(|| icons.resolve(Some(DEFAULT_SHORTCUT_ICON)))
}

/// How wide the dot is that stands in for an icon this wide.
#[must_use]
pub fn column_dot_size(icon_size: f64) -> f64 {
    js::round((icon_size * 2.0) / 3.0)
}

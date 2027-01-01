//! Where the Command Terminal panel opens. Each grid shape has a place of its own.

use kangentic_shared_types::{
    CommandTerminalPanelGeometry, CommandTerminalPanelPlaces, CommandTerminalPanelShape, Number,
    OrUnknown,
};
use serde::Serialize;
use serde_json::Value;

use crate::js;

/// The size of the area the panel can stand in, or the smallest size it may have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelAreaSize {
    pub width: f64,
    pub height: f64,
}

/// The shape the panel tiles this many terminals in. Three and four share the grid.
#[must_use]
pub const fn command_terminal_panel_shape(terminal_count: usize) -> CommandTerminalPanelShape {
    match terminal_count {
        0 | 1 => CommandTerminalPanelShape::One,
        2 => CommandTerminalPanelShape::Two,
        _ => CommandTerminalPanelShape::Grid,
    }
}

fn usable_geometry(value: &Value) -> Option<CommandTerminalPanelGeometry> {
    let number = |key: &str| value.get(key)?.as_f64().filter(|number| number.is_finite());
    Some(CommandTerminalPanelGeometry {
        x: number("x")?.into(),
        y: number("y")?.into(),
        w: number("w")?.into(),
        h: number("h")?.into(),
        // The original keeps the place as it was saved. One saved without this is not maximized there either.
        // For a value that is no boolean the original answers two ways, `true` where it stands and `false`
        // once it is grown, and here it is always `false`. The app writes only booleans.
        maximized: value.get("maximized") == Some(&Value::Bool(true)),
    })
}

/// The saved places, without a shape the panel does not know or a place that lacks a number.
#[must_use]
pub fn read_panel_places(raw: &Value) -> CommandTerminalPanelPlaces {
    let Some(saved) = raw.as_object() else {
        return CommandTerminalPanelPlaces::new();
    };
    CommandTerminalPanelShape::ALL
        .iter()
        .filter_map(|shape| {
            let geometry = usable_geometry(saved.get(shape.as_str())?)?;
            Some((OrUnknown::Known(*shape), geometry))
        })
        .collect()
}

/// `base`, made large enough for `min_size` around its own center, and kept inside the area.
#[must_use]
pub fn grow_place_around_center(
    base: &CommandTerminalPanelGeometry,
    area: PanelAreaSize,
    min_size: PanelAreaSize,
) -> CommandTerminalPanelGeometry {
    if area.width <= 0.0 || area.height <= 0.0 {
        return *base;
    }
    let [x, y, w, h] = [base.x, base.y, base.w, base.h].map(Number::get);
    let base_width = w * area.width;
    let base_height = h * area.height;
    if base_width >= min_size.width && base_height >= min_size.height {
        return *base;
    }
    let width = js::min(area.width, js::max(base_width, min_size.width));
    let height = js::min(area.height, js::max(base_height, min_size.height));
    let center_x = (x + w / 2.0) * area.width;
    let center_y = (y + h / 2.0) * area.height;
    let left = js::min(js::max(0.0, center_x - width / 2.0), area.width - width);
    let top = js::min(js::max(0.0, center_y - height / 2.0), area.height - height);
    CommandTerminalPanelGeometry {
        x: (left / area.width).into(),
        y: (top / area.height).into(),
        w: (width / area.width).into(),
        h: (height / area.height).into(),
        maximized: base.maximized,
    }
}

/// Where a [`ResolvedPanelPlace`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelPlaceSource {
    /// Saved for this shape.
    Own,
    /// Grown from the place of the nearest shape that has one.
    Nearest,
    /// Grown from the single place an older version saved.
    Legacy,
    Default,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedPanelPlace {
    pub geometry: CommandTerminalPanelGeometry,
    pub source: PanelPlaceSource,
}

/// The saved place nearest to `shape`. On a tie the smaller shape wins.
fn nearest_saved_place(
    places: &CommandTerminalPanelPlaces,
    shape: CommandTerminalPanelShape,
) -> Option<&CommandTerminalPanelGeometry> {
    let shapes = CommandTerminalPanelShape::ALL;
    let index = shapes.iter().position(|candidate| *candidate == shape)?;
    (1..shapes.len())
        .flat_map(|distance| [index.checked_sub(distance), Some(index + distance)])
        .filter_map(|index| shapes.get(index?))
        .find_map(|candidate| places.get(&OrUnknown::Known(*candidate)))
}

/// What [`resolve_panel_place`] chooses from.
#[derive(Debug, Clone, Copy)]
pub struct PanelPlaceInput<'a> {
    pub places: &'a CommandTerminalPanelPlaces,
    /// The single place from before shapes had their own.
    pub legacy: Option<&'a CommandTerminalPanelGeometry>,
    pub shape: CommandTerminalPanelShape,
    pub area: PanelAreaSize,
    pub min_size: PanelAreaSize,
    pub default_geometry: &'a CommandTerminalPanelGeometry,
}

/// Where the panel opens for a shape.
#[must_use]
pub fn resolve_panel_place(input: &PanelPlaceInput<'_>) -> ResolvedPanelPlace {
    let grown = |base: &CommandTerminalPanelGeometry, source| ResolvedPanelPlace {
        geometry: grow_place_around_center(base, input.area, input.min_size),
        source,
    };
    let is_usable = |geometry: &&CommandTerminalPanelGeometry| {
        [geometry.x, geometry.y, geometry.w, geometry.h]
            .iter()
            .all(|number| number.get().is_finite())
    };
    if let Some(own) = input.places.get(&OrUnknown::Known(input.shape)) {
        ResolvedPanelPlace {
            geometry: *own,
            source: PanelPlaceSource::Own,
        }
    } else if let Some(nearest) = nearest_saved_place(input.places, input.shape) {
        grown(nearest, PanelPlaceSource::Nearest)
    } else if let Some(legacy) = input.legacy.filter(is_usable) {
        grown(legacy, PanelPlaceSource::Legacy)
    } else {
        grown(input.default_geometry, PanelPlaceSource::Default)
    }
}

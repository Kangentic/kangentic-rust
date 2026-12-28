//! Which display a button's open puts its window on, and what the window returns to when un-maximized.

use kangentic_shared_domain::js;
use kangentic_shared_domain::pop_out::WindowSize;

use super::{Display, Rect};

/// What a button's open knows before its window exists.
#[derive(Debug, Clone, Copy)]
pub struct PlacementInput<'a> {
    pub displays: &'a [Display],
    /// The window whose button was clicked.
    pub opener: Rect,
    /// Where the kind was left last.
    pub saved: Option<Rect>,
    pub default_size: WindowSize,
    pub min_size: WindowSize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub normal_bounds: Rect,
    /// The part of the chosen display that windows may use.
    pub work_area: Rect,
}

fn overlap_area(first: Rect, second: Rect) -> f64 {
    let width = (first.x + first.width).min(second.x + second.width) - first.x.max(second.x);
    let height = (first.y + first.height).min(second.y + second.height) - first.y.max(second.y);
    if width > 0.0 && height > 0.0 {
        width * height
    } else {
        0.0
    }
}

fn center_distance(first: Rect, second: Rect) -> f64 {
    let horizontal = (first.x + first.width / 2.0) - (second.x + second.width / 2.0);
    let vertical = (first.y + first.height / 2.0) - (second.y + second.height / 2.0);
    horizontal.hypot(vertical)
}

/// The display that holds most of `rect`. Of two that hold as much, the first.
fn display_holding(rect: Rect, displays: &[Display]) -> Option<usize> {
    let mut best = None;
    let mut best_area = 0.0;
    for (index, display) in displays.iter().enumerate() {
        let area = overlap_area(rect, display.bounds);
        if area > best_area {
            best = Some(index);
            best_area = area;
        }
    }
    best
}

/// The nearest of the displays but `except`. Of two as near, the first.
fn nearest_display(rect: Rect, displays: &[Display], except: Option<usize>) -> Option<usize> {
    let mut nearest: Option<(usize, f64)> = None;
    for (index, display) in displays.iter().enumerate() {
        let distance = center_distance(rect, display.bounds);
        if Some(index) != except && nearest.is_none_or(|(_, least)| distance < least) {
            nearest = Some((index, distance));
        }
    }
    nearest.map(|(index, _)| index)
}

fn fits_inside(rect: Rect, area: Rect) -> bool {
    rect.x >= area.x
        && rect.y >= area.y
        && rect.x + rect.width <= area.x + area.width
        && rect.y + rect.height <= area.y + area.height
}

/// Not `clamp`: a display can have less room than the least size.
fn clamp_length(wanted: f64, minimum: u32, available: f64) -> f64 {
    wanted.max(f64::from(minimum)).min(available)
}

/// `None` when there is no display.
#[must_use]
pub fn choose_pop_out_placement(input: PlacementInput<'_>) -> Option<Placement> {
    let PlacementInput {
        displays,
        opener,
        saved,
        default_size,
        min_size,
    } = input;
    let opener_display =
        display_holding(opener, displays).or_else(|| nearest_display(opener, displays, None))?;
    let saved_display = saved.and_then(|saved| display_holding(saved, displays));
    let target = saved_display
        .filter(|saved_display| *saved_display != opener_display)
        .or_else(|| {
            nearest_display(
                displays[opener_display].bounds,
                displays,
                Some(opener_display),
            )
        })
        .unwrap_or(opener_display);
    let work_area = displays[target].work_area;
    if let Some(saved) =
        saved.filter(|saved| saved_display == Some(target) && fits_inside(*saved, work_area))
    {
        return Some(Placement {
            normal_bounds: saved,
            work_area,
        });
    }
    let (width, height) = saved.map_or(
        (
            f64::from(default_size.width),
            f64::from(default_size.height),
        ),
        |saved| (saved.width, saved.height),
    );
    let width = clamp_length(width, min_size.width, work_area.width);
    let height = clamp_length(height, min_size.height, work_area.height);
    Some(Placement {
        normal_bounds: Rect {
            x: work_area.x + js::round((work_area.width - width) / 2.0),
            y: work_area.y + js::round((work_area.height - height) / 2.0),
            width,
            height,
        },
        work_area,
    })
}

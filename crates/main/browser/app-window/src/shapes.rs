//! Tauri's words for what a window has, in those of the window library, and the other way round.

use tao::event_loop::DeviceEventFilter as LibraryFilter;
use tao::monitor::MonitorHandle;
use tao::window as library;
use tauri_runtime::dpi::{PhysicalPosition, PhysicalRect, PhysicalSize, Position};
use tauri_runtime::monitor::Monitor;
use tauri_runtime::window::{CursorIcon, WindowSizeConstraints};
use tauri_runtime::{
    DeviceEventFilter, Error, Icon, ProgressBarState, ProgressBarStatus, ResizeDirection, Result,
    UserAttentionType,
};
use tauri_utils::Theme;

use crate::system::work_area;

pub fn theme_of(theme: Theme) -> library::Theme {
    match theme {
        Theme::Dark => library::Theme::Dark,
        _ => library::Theme::Light,
    }
}

pub fn theme_from(theme: library::Theme) -> Theme {
    match theme {
        library::Theme::Dark => Theme::Dark,
        _ => Theme::Light,
    }
}

/// Windows alone has one.
pub const fn filter_of(filter: DeviceEventFilter) -> LibraryFilter {
    match filter {
        DeviceEventFilter::Always => LibraryFilter::Always,
        DeviceEventFilter::Unfocused => LibraryFilter::Unfocused,
        DeviceEventFilter::Never => LibraryFilter::Never,
    }
}

/// A picture that can become an icon on the thread of the windows. The icon itself stays on its thread on Windows.
#[derive(Clone)]
pub struct Picture {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl Picture {
    /// Refuses one that can be no icon. On Linux the library takes every picture, and the app hands in only its own.
    pub fn of(icon: Icon<'_>) -> Result<Self> {
        let picture = Self {
            rgba: icon.rgba.into_owned(),
            width: icon.width,
            height: icon.height,
        };
        picture
            .try_icon()
            .map_err(|error| Error::InvalidIcon(Box::new(error)))?;
        Ok(picture)
    }

    fn try_icon(&self) -> std::result::Result<library::Icon, library::BadIcon> {
        library::Icon::from_rgba(self.rgba.clone(), self.width, self.height)
    }

    /// None only when the system has no room for one more.
    pub fn icon(&self) -> Option<library::Icon> {
        self.try_icon().ok()
    }
}

pub fn constraints_of(limits: WindowSizeConstraints) -> library::WindowSizeConstraints {
    library::WindowSizeConstraints {
        min_width: limits.min_width,
        min_height: limits.min_height,
        max_width: limits.max_width,
        max_height: limits.max_height,
    }
}

pub fn attention_of(kind: UserAttentionType) -> library::UserAttentionType {
    match kind {
        UserAttentionType::Critical => library::UserAttentionType::Critical,
        UserAttentionType::Informational => library::UserAttentionType::Informational,
    }
}

pub fn direction_of(direction: ResizeDirection) -> library::ResizeDirection {
    match direction {
        ResizeDirection::East => library::ResizeDirection::East,
        ResizeDirection::North => library::ResizeDirection::North,
        ResizeDirection::NorthEast => library::ResizeDirection::NorthEast,
        ResizeDirection::NorthWest => library::ResizeDirection::NorthWest,
        ResizeDirection::South => library::ResizeDirection::South,
        ResizeDirection::SouthEast => library::ResizeDirection::SouthEast,
        ResizeDirection::SouthWest => library::ResizeDirection::SouthWest,
        ResizeDirection::West => library::ResizeDirection::West,
    }
}

pub fn progress_of(progress: ProgressBarState) -> library::ProgressBarState {
    library::ProgressBarState {
        progress: progress.progress,
        state: progress.status.map(|status| match status {
            ProgressBarStatus::None => library::ProgressState::None,
            ProgressBarStatus::Normal => library::ProgressState::Normal,
            ProgressBarStatus::Indeterminate => library::ProgressState::Indeterminate,
            ProgressBarStatus::Paused => library::ProgressState::Paused,
            ProgressBarStatus::Error => library::ProgressState::Error,
        }),
        desktop_filename: progress.desktop_filename,
    }
}

/// The page lies over the whole window and shows its own. So these few are enough for the moments without a page.
pub fn cursor_of(cursor: CursorIcon) -> library::CursorIcon {
    match cursor {
        CursorIcon::Hand => library::CursorIcon::Hand,
        CursorIcon::Text => library::CursorIcon::Text,
        CursorIcon::Wait => library::CursorIcon::Wait,
        CursorIcon::Progress => library::CursorIcon::Progress,
        CursorIcon::Move => library::CursorIcon::Move,
        _ => library::CursorIcon::Default,
    }
}

pub fn monitor_from(monitor: &MonitorHandle) -> Monitor {
    Monitor {
        name: monitor.name(),
        size: monitor.size(),
        position: monitor.position(),
        work_area: work_area(monitor),
        scale_factor: monitor.scale_factor(),
    }
}

/// The screen that has this point of the desktop.
pub fn monitor_at(
    mut monitors: impl Iterator<Item = MonitorHandle>,
    position: Position,
) -> Option<MonitorHandle> {
    monitors.find(|monitor| {
        let point = position.to_physical::<i32>(monitor.scale_factor());
        is_in(point, monitor.position(), monitor.size())
    })
}

fn is_in(
    point: PhysicalPosition<i32>,
    corner: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
) -> bool {
    let within = |at: i32, from: i32, length: u32| {
        at >= from && i64::from(at) < i64::from(from) + i64::from(length)
    };
    within(point.x, corner.x, size.width) && within(point.y, corner.y, size.height)
}

/// Where a window of this size stands in the middle of the screen's free part.
pub fn middle_of(size: PhysicalSize<u32>, monitor: &MonitorHandle) -> PhysicalPosition<i32> {
    in_the_middle(size, work_area(monitor))
}

fn in_the_middle(size: PhysicalSize<u32>, free: PhysicalRect<i32, u32>) -> PhysicalPosition<i32> {
    let middle =
        |from: i32, room: u32, length: u32| from + (room.cast_signed() - length.cast_signed()) / 2;
    PhysicalPosition::new(
        middle(free.position.x, free.size.width, size.width),
        middle(free.position.y, free.size.height, size.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gets_the_theme_and_the_pointer_that_the_app_names() {
        for theme in [Theme::Dark, Theme::Light] {
            assert_eq!(theme_from(theme_of(theme)), theme);
        }
        assert_eq!(theme_of(Theme::Dark), library::Theme::Dark);
        for (asked, given) in [
            (CursorIcon::Hand, library::CursorIcon::Hand),
            (CursorIcon::Text, library::CursorIcon::Text),
            (CursorIcon::Wait, library::CursorIcon::Wait),
            (CursorIcon::Progress, library::CursorIcon::Progress),
            (CursorIcon::Move, library::CursorIcon::Move),
            (CursorIcon::Help, library::CursorIcon::Default),
        ] {
            assert_eq!(cursor_of(asked), given);
        }
    }

    #[test]
    fn a_picture_is_an_icon_only_with_a_color_for_each_of_its_dots() {
        let icon = |width| Icon {
            rgba: vec![255; 16].into(),
            width,
            height: 2,
        };
        assert!(Picture::of(icon(2)).unwrap().icon().is_some());
        // The library looks at the size everywhere but on Linux.
        #[cfg(not(target_os = "linux"))]
        assert!(matches!(Picture::of(icon(3)), Err(Error::InvalidIcon(_))));
    }

    #[test]
    fn a_window_hears_of_the_devices_when_the_app_says_so() {
        for (asked, given) in [
            (DeviceEventFilter::Always, LibraryFilter::Always),
            (DeviceEventFilter::Unfocused, LibraryFilter::Unfocused),
            (DeviceEventFilter::Never, LibraryFilter::Never),
        ] {
            assert_eq!(filter_of(asked), given);
        }
    }

    #[test]
    fn a_window_stands_in_the_middle_of_the_free_part() {
        let free = PhysicalRect {
            position: PhysicalPosition::new(1920, 40),
            size: PhysicalSize::new(1000, 800),
        };
        let at = |width, height| in_the_middle(PhysicalSize::new(width, height), free);
        assert_eq!(at(600, 400), PhysicalPosition::new(2120, 240));
        // A larger one reaches out on both sides.
        assert_eq!(at(1200, 900), PhysicalPosition::new(1820, -10));
    }

    #[test]
    fn a_screen_has_its_first_pixel_and_not_the_one_after_its_last() {
        let (corner, size) = (PhysicalPosition::new(-100, 0), PhysicalSize::new(100, 50));
        let has = |x, y| is_in(PhysicalPosition::new(x, y), corner, size);
        assert!(has(-100, 0) && has(-1, 49));
        assert!(!has(0, 0) && !has(-101, 0) && !has(-50, 50) && !has(-50, -1));
    }
}

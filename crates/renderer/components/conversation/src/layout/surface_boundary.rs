//! The boundary around each part of the window: `SurfaceBoundary.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg};
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;

/// The parts of the window that fail by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceName {
    Sidebar,
    AppRail,
    TitleBar,
    Board,
    TerminalPanel,
    Backlog,
    StatusBar,
    Settings,
    CommandTerminal,
    Search,
}

/// How what stands in for it is laid out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SurfaceLayout {
    Fill,
    Bar,
    Overlay,
}

impl SurfaceName {
    /// Its name in a report, its layout, and what the user reads.
    fn look(self) -> (&'static str, SurfaceLayout, Message) {
        use SurfaceLayout::{Bar, Fill, Overlay};
        match self {
            Self::Sidebar => ("sidebar", Fill, msg!("Failed to load the sidebar")),
            Self::AppRail => ("app rail", Fill, msg!("Failed to load the app rail")),
            Self::TitleBar => ("title bar", Bar, msg!("Failed to load the title bar")),
            Self::Board => ("board", Fill, msg!("Failed to load the board")),
            Self::TerminalPanel => (
                "terminal panel",
                Fill,
                msg!("Failed to load the terminal panel"),
            ),
            Self::Backlog => ("backlog", Fill, msg!("Failed to load the backlog")),
            Self::StatusBar => ("status bar", Bar, msg!("Failed to load the status bar")),
            Self::Settings => ("settings", Overlay, msg!("Failed to load settings")),
            Self::CommandTerminal => (
                "Command Terminal layer",
                Overlay,
                msg!("Failed to load the Command Terminal panel"),
            ),
            Self::Search => ("search", Overlay, msg!("Failed to load search")),
        }
    }
}

const fn fallback_class(layout: SurfaceLayout) -> Option<&'static str> {
    match layout {
        SurfaceLayout::Fill => None,
        SurfaceLayout::Bar => Some(
            "flex min-h-9 w-full flex-shrink-0 items-center justify-center gap-3 bg-surface px-3 py-1 text-center",
        ),
        SurfaceLayout::Overlay => Some(
            "fixed left-1/2 top-24 z-50 flex w-[420px] max-w-[calc(100vw-32px)] -translate-x-1/2 flex-col items-center gap-2 rounded-lg border border-edge bg-surface-raised p-4 text-center shadow-lg",
        ),
    }
}

#[component]
pub fn SurfaceBoundary(
    surface: SurfaceName,
    /// Closes the part. Only one that lies over the others gets the button for it.
    ondismiss: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let (panel, layout, message) = surface.look();
    rsx! {
        PanelErrorBoundary {
            panel,
            message: message.show(),
            fallback_class: fallback_class(layout).map(str::to_owned),
            ondismiss: ondismiss.filter(|_| layout == SurfaceLayout::Overlay),
            {children}
        }
    }
}

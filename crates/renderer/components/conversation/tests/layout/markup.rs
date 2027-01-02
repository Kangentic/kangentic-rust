//! The first drawing of each part, by the names of the recording.

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::AgentDetectionInfo;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_conversation::announcements::announcements_page::AnnouncementsPage;
use kangentic_ui_conversation::app::OnboardingProgress;
use kangentic_ui_conversation::layout::app_layout::AppLayout;
use kangentic_ui_conversation::layout::app_rail::AppRail;
use kangentic_ui_conversation::layout::status_bar::StatusBar;
use kangentic_ui_conversation::layout::surface_boundary::{SurfaceBoundary, SurfaceName};
use kangentic_ui_conversation::layout::title_bar::TitleBar;
use kangentic_ui_conversation::layout::toast_container::ToastContainer;
use kangentic_ui_conversation::layout::welcome_readiness::derive_welcome_readiness;
use kangentic_ui_conversation::layout::welcome_screen::WelcomeScreen;
use serde_json::Value;

use super::draw::{app, first_drawing};
use super::shared::{Build, FakeLayout};

/// Runs `check` for every case, and prints each that differs.
pub fn each_case(recording: &str, check: impl Fn(&Case)) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| check(&case)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases of {recording} differ");
}

/// What the hooks of other crates answer, by the names of `fixtures/stand-ins/answers.ts`.
pub fn answer(app: &FakeLayout, given: &Value) {
    app.elsewhere.answer(|answers| {
        if let Some(open) = given["searchOpen"].as_bool() {
            answers.is_search_open = open;
        }
        if given["sidebar"].is_object() {
            answers.sidebar = serde_json::from_value(given["sidebar"].clone()).unwrap();
        }
        let done = |step: &str| given["progress"][step].as_bool().unwrap_or_default();
        answers.progress = OnboardingProgress {
            defaults_chosen: done("defaultsChosen"),
            board_shaped: done("boardShaped"),
            task_created: done("taskCreated"),
            dragged_to_auto_spawn_lane: done("draggedToAutoSpawnLane"),
            task_detail_opened: done("taskDetailOpened"),
        };
    });
}

fn part(name: &str, props: &Value) -> Element {
    let is = |name: &str, otherwise: bool| props[name].as_bool().unwrap_or(otherwise);
    match name {
        "AnnouncementsPage" => rsx! { AnnouncementsPage {} },
        "AppLayout" => rsx! { AppLayout {} },
        "AppRail" => rsx! {
            AppRail {
                projects_open: is("projectsOpen", false),
                projects_available: is("projectsAvailable", false),
                ontoggleprojects: |()| {},
                onopensearch: |()| {},
                search_open: is("searchOpen", false),
                ontogglecommandterminal: |()| {},
                command_terminal_open: is("commandTerminalOpen", false),
            }
        },
        "StatusBar" => rsx! { StatusBar {} },
        "TitleBar" => rsx! { TitleBar { show_project_context: is("showProjectContext", true) } },
        "ToastContainer" => {
            if is("underOverlay", false) {
                // It is open for as long as somebody has it.
                let gate = use_outside().overlay_gate();
                use_hook(move || {
                    let entry = Rc::new(gate.create_overlay_entry());
                    entry.open();
                    entry
                });
            }
            match props["bottomOffsetPx"].as_u64() {
                Some(offset) => {
                    rsx! { ToastContainer { bottom_offset_px: u32::try_from(offset).unwrap() } }
                }
                None => rsx! { ToastContainer {} },
            }
        }
        "WelcomeScreen" => rsx! { WelcomeScreen {} },
        _ => unreachable!("{name}"),
    }
}

fn draws_the_part(case: &Case) {
    let app = app(Build::default());
    app.fill(&case.argument(1));
    answer(&app, &case.argument(3));
    let (name, props): (String, Value) = (case.argument(0), case.argument(2));
    case.assert_returns(&first_drawing(app, move || part(&name, &props)));
}

#[test]
fn draws_each_part() {
    each_case("layout-markup", draws_the_part);
}

/// They come from the desktop app after 0.74.0, where the X and Copy work over an open dialog.
#[test]
fn draws_the_toasts_as_the_newer_original_does() {
    each_case("newer/toasts", draws_the_part);
}

/// They come from the desktop app after 0.74.0, where a project can have several boards.
#[test]
fn names_the_open_board_and_counts_its_tasks_alone() {
    each_case("newer/boards", draws_the_part);
}

#[test]
fn draws_the_title_bar_of_a_mac() {
    each_case("title-bar-mac", |case| {
        let app = app(Build {
            is_mac: true,
            ..Build::default()
        });
        app.fill(&case.argument(0));
        case.assert_returns(&first_drawing(app, || rsx! { TitleBar {} }));
    });
}

/// "title bar displays Kangentic branding" of `tests/ui/app.spec.ts`, whose page is a development build.
#[test]
fn only_a_development_build_says_so_in_the_title_bar() {
    for is_dev in [true, false] {
        let app = app(Build {
            is_dev,
            ..Build::default()
        });
        let drawn = first_drawing(app, || rsx! { TitleBar {} }).join("\n");
        assert!(drawn.contains("Kangentic"), "{drawn}");
        assert_eq!(
            drawn.contains("data-testid=titlebar-dev-badge"),
            is_dev,
            "{drawn}"
        );
        assert_eq!(drawn.contains("(dev)"), is_dev, "{drawn}");
    }
}

#[component]
fn Breaks() -> Element {
    Err(std::io::Error::other("It broke"))?
}

#[test]
fn a_part_that_fails_says_so() {
    each_case("surface-boundary", |case| {
        let name: String = case.argument(0);
        let surface = match name.as_str() {
            "sidebar" => SurfaceName::Sidebar,
            "app-rail" => SurfaceName::AppRail,
            "title-bar" => SurfaceName::TitleBar,
            "board" => SurfaceName::Board,
            "terminal-panel" => SurfaceName::TerminalPanel,
            "backlog" => SurfaceName::Backlog,
            "status-bar" => SurfaceName::StatusBar,
            "settings" => SurfaceName::Settings,
            "command-terminal" => SurfaceName::CommandTerminal,
            _ => SurfaceName::Search,
        };
        let drawn = first_drawing(app(Build::default()), move || {
            rsx! {
                SurfaceBoundary { surface, ondismiss: |()| {}, Breaks {} }
            }
        });
        case.assert_returns(&drawn);
    });
}

#[test]
fn says_what_is_missing_to_run_a_task() {
    each_case("welcome-readiness", |case| {
        let input: Value = case.argument(0);
        let agents: Vec<AgentDetectionInfo> =
            serde_json::from_value(input["agentList"].clone()).unwrap();
        let is_loaded = input["agentListLoaded"].as_bool().unwrap();
        let readiness =
            derive_welcome_readiness(input["gitInfo"]["found"].as_bool(), &agents, is_loaded);
        case.assert_returns(&readiness);
    });
}

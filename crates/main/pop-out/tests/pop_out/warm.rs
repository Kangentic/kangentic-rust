//! The one hidden window that is built ahead of its open.

use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_agent_common::Platform;
use kangentic_pop_out::*;
use kangentic_shared_types::{PopOutAdoption, PopOutDescriptor, PopOutKind, ipc};
use serde_json::{Value, json};

use crate::desk::{Bench, Build, WORK_AREA, rect};
use crate::{browser, file};

const MOMENT: Duration = Duration::from_millis(1);

fn adoption(path: &str, seed: Option<Value>) -> PopOutAdoption {
    PopOutAdoption {
        descriptor: file(path),
        seed,
    }
}

fn with_seed() -> OpenOptions {
    OpenOptions {
        seed: Some(json!({ "original": "before" })),
        ..OpenOptions::default()
    }
}

#[test]
fn builds_one_that_names_only_its_kind() {
    let bench = Bench::new();
    bench.wants(101, true);
    bench.passes(PREWARM_BUILD_DELAY - MOMENT);
    assert_eq!(bench.built(), 0);
    bench.passes(MOMENT);
    let warm = bench.last();
    assert_eq!(
        warm.arguments(),
        [
            "--kangentic-popout-warm=changes-file",
            "--kangentic-locale=en"
        ]
    );
    assert_eq!(warm.built.title, "File Diff");
    warm.took();
    warm.tell(WindowEvent::ReadyToShow);
    warm.tell(WindowEvent::FinishedLoading);
    assert!(warm.took().is_empty());
    bench.wants(202, true);
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), 1);

    // It is no open window, and hears only that the settings changed.
    assert!(bench.manager.list_open_keys().is_empty() && bench.desk.open_sets.borrow().is_empty());
    assert_eq!(bench.manager.close_for_task("project-1", "task-1"), 0);
    let hears = |channel| bench.manager.windows_for_channel(channel).len();
    assert_eq!(
        (hears(ipc::CONFIG_CHANGED), hears(ipc::GIT_DIFF_CHANGED)),
        (1, 0)
    );

    // Another kind builds its own.
    bench.open(browser("project-1", "task-1"));
    assert!(bench.built() == 2 && !warm.destroyed.get());
}

#[test]
fn builds_none_that_nobody_wants_by_then() {
    let bench = Bench::new();
    bench
        .manager
        .set_prewarm_demand(101, PopOutKind::Browser, true);
    bench.wants(101, true);
    bench.passes(PREWARM_BUILD_DELAY - MOMENT);
    bench.wants(101, false);
    bench.passes(PREWARM_LINGER);
    // The main window goes while the build waits.
    bench.wants(101, true);
    bench.desk.can_prewarm.set(false);
    bench.passes(PREWARM_LINGER);
    bench.desk.can_prewarm.set(true);
    bench.wants(101, true);
    bench.manager.destroy_all();
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), 0);
}

#[test]
fn hands_it_to_an_open() {
    let bench = Bench::new();
    let warm = bench.warm();
    warm.tell(WindowEvent::ReadyToShow);
    let opened = bench.open(file("src/adopted.tsx"));
    assert!(std::rc::Rc::ptr_eq(&warm, &opened));
    assert_eq!(
        warm.took(),
        [
            "title adopted.tsx - #1 Sample task",
            "color #18181b",
            "show",
            "focus"
        ]
    );
    let key = "changes-file:project-1:task-1:src/adopted.tsx";
    assert_eq!(bench.manager.list_open_keys(), [key]);
    assert_eq!(*bench.desk.open_sets.borrow(), [[key]]);
    assert_eq!((bench.desk.opens.get(), bench.built()), (1, 1));
    assert_eq!(
        bench
            .manager
            .windows_for_channel(ipc::GIT_DIFF_CHANGED)
            .len(),
        1
    );

    // The next is built, once the wait has passed again, and goes beside the first.
    bench.passes(PREWARM_BUILD_DELAY - MOMENT);
    assert_eq!(bench.built(), 1);
    bench.passes(MOMENT);
    let second = bench.last();
    second.took();
    second.tell(WindowEvent::ReadyToShow);
    let by_agent = OpenOptions {
        focus: false,
        ..OpenOptions::default()
    };
    bench.open_with(file("b.tsx"), by_agent);
    assert_eq!(
        second.took().split_off(2),
        ["set position", "show inactive"]
    );
    let (x, y) = cascade_pop_out_position(warm.bounds.get(), 1, WORK_AREA);
    assert_eq!((second.bounds.get().x, second.bounds.get().y), (x, y));
}

#[test]
fn shows_it_only_with_a_page() {
    let bench = Bench::new();
    let warm = bench.warm();
    bench.open(file("early.tsx"));
    assert!(!warm.took().contains(&"show".to_owned()));
    warm.tell(WindowEvent::FinishedLoading);
    assert_eq!(warm.took(), ["show", "focus"]);

    bench.passes(PREWARM_BUILD_DELAY);
    let reloading = bench.last();
    reloading.starts_page();
    reloading.tell(WindowEvent::ReadyToShow);
    for (is_main_frame, is_same_document) in [(false, false), (true, true)] {
        reloading.tell(WindowEvent::StartedNavigation {
            is_main_frame,
            is_same_document,
        });
    }
    reloading.starts_page();
    // The paint of the page before.
    reloading.tell(WindowEvent::ReadyToShow);
    bench.open(file("reloading.tsx"));
    assert!(!reloading.took().contains(&"show".to_owned()));
    reloading.tell(WindowEvent::FinishedLoading);
    assert_eq!(reloading.took(), ["show", "focus"]);
}

#[test]
fn moves_it_to_where_the_kind_was_left_since() {
    let bench = Bench::new();
    let left_at = |x, maximized| {
        bench.desk.saved.set(Some(SavedBounds {
            bounds: rect(x, 20.0, 800.0, 600.0),
            maximized,
        }));
    };
    left_at(10.0, false);
    let warm = bench.warm();
    warm.tell(WindowEvent::ReadyToShow);
    bench.open(file("same.tsx"));
    assert_eq!(warm.took().split_off(2), ["show", "focus"]);
    warm.close();

    bench.passes(PREWARM_BUILD_DELAY);
    let warm = bench.last();
    warm.took();
    warm.tell(WindowEvent::ReadyToShow);
    left_at(40.0, false);
    bench.open(file("moved.tsx"));
    assert_eq!(warm.took().split_off(2), ["set bounds", "show", "focus"]);
    assert_eq!(warm.bounds.get(), rect(40.0, 20.0, 800.0, 600.0));
    // The user did not move it.
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 0);
    warm.tell(WindowEvent::Resized);
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 1);
}

/// `pop-out-window-manager.test.ts`: the bounds were saved after it was built, and maximized.
#[test]
fn maximizes_it_as_the_kind_was_left_since() {
    let bench = Bench::new();
    let warm = bench.warm();
    warm.tell(WindowEvent::ReadyToShow);
    let bounds = rect(40.0, 50.0, 1000.0, 640.0);
    bench.desk.saved.set(Some(SavedBounds {
        bounds,
        maximized: true,
    }));
    bench.open(file("moved-bounds.tsx"));
    assert_eq!(
        warm.took().split_off(2),
        ["set bounds", "maximize", "show", "focus"]
    );
    assert_eq!(warm.bounds.get(), bounds);
}

/// Each open puts the next build off by the whole wait.
#[test]
fn waits_again_after_an_open() {
    let bench = Bench::new();
    bench.wants(101, true);
    bench.passes(PREWARM_BUILD_DELAY - MOMENT);
    bench.open(browser("project-1", "task-1"));
    bench.passes(PREWARM_BUILD_DELAY - MOMENT);
    assert_eq!(bench.built(), 1);
    bench.passes(MOMENT);
    assert_eq!(bench.built(), 2);
}

#[test]
fn moves_it_to_the_other_display_for_a_click() {
    let clicked = || OpenOptions {
        opener: Some(rect(100.0, 100.0, 1400.0, 900.0)),
        ..OpenOptions::default()
    };
    // How often it is asked, when it lands narrower than that.
    let cases = [(0.0, "x11", 1), (120.0, "x11", 2), (120.0, "wayland", 1)];
    for (narrower, display_platform, asked) in cases {
        let bench = Bench::of(Build {
            platform: Platform::Linux,
            is_dev: false,
            dev_server: None,
        });
        let second = rect(1920.0, 0.0, 2560.0, 1440.0);
        bench.desk.displays.replace(
            [WORK_AREA, second]
                .map(|area| Display {
                    bounds: area,
                    work_area: area,
                })
                .into(),
        );
        bench.desk.display_platform.set(display_platform);
        let warm = bench.warm();
        warm.lands_narrower.set(narrower);
        bench.open_with(file("a.tsx"), clicked());
        let log = warm.took();
        assert_eq!(
            log.iter().filter(|line| *line == "set bounds").count(),
            asked
        );
        assert_eq!(log[log.len() - 3..], ["maximize", "show", "focus"]);
        assert!(warm.bounds.get().x >= second.x);
        bench.passes_ms(600);
        assert_eq!(bench.saves(), 0);
    }
}

#[test]
fn tells_its_page_which_window_it_became() {
    let bench = Bench::new();
    let ask = |page| bench.manager.await_adoption(page);
    assert_eq!(ask(9999).now_or_never(), Some(None));
    let warm = bench.warm();
    let (mut first, second) = (ask(1).boxed(), ask(1));
    assert_eq!((&mut first).now_or_never(), None);
    let seed = with_seed().seed;
    bench.open_with(file("a.tsx"), with_seed());
    let told = Some(Some(adoption("a.tsx", seed)));
    assert_eq!(first.now_or_never(), told);
    assert_eq!(second.now_or_never(), told);
    // The first page keeps the seed, even when its load is told of late. The page of a reload gets none.
    warm.starts_page();
    assert_eq!(ask(1).now_or_never(), told);
    warm.starts_page();
    assert_eq!(ask(1).now_or_never(), Some(Some(adoption("a.tsx", None))));

    // A window that was not built ahead has it all on its command line.
    let bench = Bench::new();
    bench.open_with(file("cold.tsx"), with_seed());
    let told = bench.manager.await_adoption(1).now_or_never();
    assert_eq!(told, Some(Some(adoption("cold.tsx", None))));
}

#[test]
fn answers_a_page_that_goes_away() {
    let bench = Bench::new();
    let warm = bench.warm();
    let before_reload = bench.manager.await_adoption(1);
    warm.starts_page();
    assert_eq!(before_reload.now_or_never(), Some(None));
    let before_end = bench.manager.await_adoption(1);
    bench.manager.destroy_all();
    assert_eq!(before_end.now_or_never(), Some(None));
}

#[test]
fn builds_none_while_no_more_may_open() {
    let bench = Bench::new();
    bench.warm();
    let opened: Vec<_> = (0..8)
        .map(|index| bench.open(file(&index.to_string())))
        .collect();
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), 8);
    opened[0].close();
    bench.passes(PREWARM_BUILD_DELAY);
    assert_eq!(bench.built(), 9);
    // One that closes some other way is replaced.
    bench.last().close();
    bench.passes(PREWARM_BUILD_DELAY);
    assert_eq!(bench.built(), 10);
}

#[test]
fn keeps_it_a_while_when_nobody_wants_it() {
    let bench = Bench::new();
    // A stray no does not take the next yes away.
    bench.wants(101, false);
    let warm = bench.warm();
    bench.wants(101, true);
    bench.wants(101, false);
    bench.passes(PREWARM_LINGER);
    bench.wants(101, false);
    bench.passes(PREWARM_LINGER / 2);
    bench.wants(101, true);
    bench.passes(PREWARM_LINGER);
    assert!(!warm.destroyed.get());
    bench.manager.clear_prewarm_demand(101);
    bench.passes(PREWARM_LINGER - MOMENT);
    assert!(!warm.destroyed.get());
    bench.passes(MOMENT);
    assert!(warm.destroyed.get());
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), 1);
}

#[test]
fn stops_after_a_few_that_fail() {
    let bench = Bench::new();
    let limit = usize::try_from(PREWARM_FAILURE_LIMIT).unwrap();
    bench.warm();
    for _ in 0..limit {
        let warm = bench.last();
        warm.tell(WindowEvent::RendererGone);
        assert!(warm.destroyed.get());
        bench.passes(PREWARM_BUILD_DELAY);
    }
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), limit);
    bench.wants(101, false);
    let warm = bench.warm();
    assert_eq!(bench.built(), limit + 1);

    warm.took();
    warm.fails_page(-7, true);
    assert!(warm.destroyed.get() && warm.took().is_empty());
    bench.desk.builds_fail.set(true);
    bench.passes(PREWARM_BUILD_DELAY);
    let reports = bench.reports.0.lock().unwrap();
    let tags: Vec<_> = reports.iter().map(|(_, tags)| tags).collect();
    assert_eq!(tags.len(), 2);
    assert_eq!(
        [&tags[0]["kind"], &tags[0]["error_code"], &tags[0]["stage"]],
        ["changes-file", "-7", "warm"]
    );
    assert_eq!(
        (&tags[1]["stage"], tags[1].get("error_code")),
        (&json!("warm_build"), None)
    );
    assert!(!format!("{reports:?}").contains("C:/Users"));
}

/// An open that takes one shows that they work, so the count of failures starts over.
#[test]
fn starts_counting_again_once_one_was_taken() {
    let bench = Bench::new();
    bench.warm();
    let all_but_one_fail = || {
        for _ in 1..PREWARM_FAILURE_LIMIT {
            bench.last().tell(WindowEvent::RendererGone);
            bench.passes(PREWARM_BUILD_DELAY);
        }
    };
    all_but_one_fail();
    bench.open(file("a.tsx"));
    bench.passes(PREWARM_BUILD_DELAY);
    all_but_one_fail();
    assert!(!bench.last().destroyed.get());
}

#[test]
fn stops_after_a_few_that_cannot_be_built() {
    let bench = Bench::new();
    bench.desk.builds_fail.set(true);
    // Nothing tries again by itself. Each page that asks does.
    for page in 0..PREWARM_FAILURE_LIMIT {
        bench.wants(page, true);
        bench.passes(PREWARM_BUILD_DELAY);
    }
    bench.desk.builds_fail.set(false);
    bench.wants(PREWARM_FAILURE_LIMIT, true);
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), 0);
    for page in 0..=PREWARM_FAILURE_LIMIT {
        bench.wants(page, false);
    }
    bench.warm();
    assert_eq!(bench.built(), 1);
}

/// The app gives its context again when its main window is made anew.
#[test]
fn builds_one_that_was_wanted_before_the_app_was_ready() {
    let bench = Bench::unconfigured(Platform::Windows, false);
    bench.wants(101, true);
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.built(), 0);
    bench.configure(None);
    bench.passes(PREWARM_BUILD_DELAY);
    assert_eq!(bench.built(), 1);
}

#[test]
fn leaves_an_open_window_whose_page_died() {
    let bench = Bench::new();
    let warm = bench.warm();
    bench.open(file("a.tsx"));
    warm.tell(WindowEvent::RendererGone);
    assert!(!warm.destroyed.get());
}

#[test]
fn leaves_nothing_behind_when_an_open_fails() {
    let bench = Bench::new();
    bench.open(file("first.tsx"));
    for refuses_title in [false, true] {
        let warm = bench.warm();
        let page = u32::try_from(bench.built()).unwrap();
        let asked = bench.manager.await_adoption(page);
        warm.refuses_title.set(refuses_title);
        bench.desk.displays_fail.set(!refuses_title);
        assert!(
            bench
                .manager
                .open(file("b.tsx"), OpenOptions::default())
                .is_err()
        );
        bench.desk.displays_fail.set(false);
        assert!(warm.destroyed.get());
        assert_eq!(asked.now_or_never(), Some(None));
        assert!(!bench.manager.has(&file("b.tsx")));
        let built = bench.built();
        bench.passes(PREWARM_BUILD_DELAY);
        assert_eq!(bench.built(), built + 1);
    }
    assert_eq!(bench.desk.opens.get(), 1);
    // A click that cannot be placed leaves the hidden window alone.
    let clicked = OpenOptions {
        opener: Some(WORK_AREA),
        ..OpenOptions::default()
    };
    bench.desk.displays_fail.set(true);
    assert!(bench.manager.open(file("c.tsx"), clicked).is_err());
    assert!(!bench.last().destroyed.get());
}

#[test]
fn destroys_it_with_the_others() {
    let bench = Bench::new();
    let adopted = bench.warm();
    bench.open(file("a.tsx"));
    adopted.tell(WindowEvent::Resized);
    bench.passes(PREWARM_BUILD_DELAY);
    let warm = bench.last();
    bench.open(PopOutDescriptor::Stats {});
    bench.manager.destroy_all();
    assert!(adopted.destroyed.get() && warm.destroyed.get());
    assert!(bench.manager.list_open_keys().is_empty());
    bench.passes(PREWARM_LINGER);
    assert_eq!((bench.built(), bench.saves()), (3, 0));
    bench.manager.destroy_all();
}

#[test]
fn a_window_that_cannot_be_built_fails_the_open() {
    let bench = Bench::new();
    bench.desk.builds_fail.set(true);
    let opened = bench
        .manager
        .open(browser("project-1", "task-1"), OpenOptions::default());
    assert!(opened.is_err());
    assert!(bench.manager.list_open_keys().is_empty());
}

#[test]
fn closing_and_events_of_a_window_nobody_has_do_nothing() {
    let bench = Bench::new();
    bench.manager.close(&browser("project-1", "task-1"));
    bench.manager.window_event(
        999,
        WindowEvent::StartedNavigation {
            is_main_frame: true,
            is_same_document: false,
        },
    );
    assert!(bench.desk.open_sets.borrow().is_empty());
}

#[test]
fn a_window_that_closes_while_its_place_waits_to_be_saved_saves_none() {
    let bench = Bench::new();
    let window = bench.open(browser("project-1", "task-1"));
    window.tell(WindowEvent::Moved);
    window.destroyed.set(true);
    window.tell(WindowEvent::Closed);
    let saved = bench.saves();
    bench.passes(PREWARM_LINGER);
    assert_eq!(bench.saves(), saved);
}

#[test]
fn a_window_that_is_gone_before_its_page_is_ready_is_not_shown() {
    let bench = Bench::new();
    let window = bench.open(browser("project-1", "task-1"));
    window.took();
    window.destroyed.set(true);
    window.tell(WindowEvent::ReadyToShow);
    window.tell(WindowEvent::FinishedLoading);
    assert!(window.took().iter().all(|line| !line.starts_with("show")));
}

#[test]
fn a_window_built_ahead_that_is_gone_is_built_new_at_the_open() {
    let bench = Bench::new();
    let warm = bench.warm();
    warm.destroyed.set(true);
    let window = bench.open(file("src/main.rs"));
    assert!(!window.destroyed.get());
    assert_eq!(bench.built(), 2);
}

/// The main window can be busy for a moment and back before the window built ahead is let go.
#[test]
fn a_window_that_is_wanted_again_when_its_time_is_up_stays() {
    let bench = Bench::new();
    let warm = bench.warm();
    bench.desk.can_prewarm.set(false);
    bench.wants(202, true);
    bench.desk.can_prewarm.set(true);
    bench.passes(PREWARM_LINGER);
    assert!(!warm.destroyed.get());
}

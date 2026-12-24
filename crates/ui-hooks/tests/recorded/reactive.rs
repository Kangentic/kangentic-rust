//! How a component reads a store. What is expected comes from what React does with `useSyncExternalStore` and
//! `useEffect`: no recording can draw a component of the port.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_ui_hooks::reactive::{Effect, Live, Whole, use_effect_with, use_live, use_store};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::{Store, Subscription};

#[derive(Clone, Default)]
struct Scene {
    config: Store<ConfigState>,
    prefix: Live<String>,
    lines: Rc<RefCell<Vec<String>>>,
}

impl Scene {
    fn note(&self, line: impl Into<String>) {
        self.lines.borrow_mut().push(line.into());
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Shown() -> Element {
    let scene = use_context::<Scene>();
    let prefix = use_live(&scene.prefix);
    let with = prefix.clone();
    // The newest prefix counts, also for a change of the store.
    let version = use_store(&scene.config, move |config| {
        format!("{with}{}", config.app_version.clone().unwrap_or_default())
    });
    scene.note(format!("draws {version}"));
    let (notes, ends) = (scene.clone(), scene.clone());
    use_effect_with(prefix, move |prefix| {
        notes.note(format!("starts {prefix}"));
        let prefix = prefix.clone();
        Some(Subscription::new(move || ends.note(format!("ends {prefix}"))))
    });
    rsx! { "{version}" }
}

/// Draws what is to be drawn, and runs what waits for that.
fn settle(dom: &mut VirtualDom) {
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut NoOpMutations);
    }
}

#[test]
fn a_component_is_drawn_again_when_its_part_changes() {
    let scene = Scene::default();
    let mut dom = VirtualDom::new(Shown).with_root_context(scene.clone());
    dom.rebuild_in_place();
    settle(&mut dom);
    assert_eq!(scene.lines.take(), ["draws ", "starts "]);

    // A part it does not read.
    scene.config.set(|state| state.settings_open = true);
    settle(&mut dom);
    assert!(scene.lines.take().is_empty());

    scene.config.set(|state| state.app_version = Some("1".to_owned()));
    settle(&mut dom);
    assert_eq!(scene.lines.take(), ["draws 1"]);
    assert_eq!(dioxus_ssr::render(&dom), "1");

    scene.prefix.set(|Whole(prefix)| *prefix = "v".to_owned());
    settle(&mut dom);
    assert_eq!(scene.lines.take(), ["draws v1", "ends ", "starts v"]);

    // Two changes before it is drawn are drawn once.
    scene.config.set(|state| state.app_version = Some("2".to_owned()));
    scene.config.set(|state| state.app_version = Some("3".to_owned()));
    settle(&mut dom);
    assert_eq!(scene.lines.take(), ["draws v3"]);

    drop(dom);
    assert_eq!(scene.lines.take(), ["ends v"]);
    scene.config.set(|state| state.app_version = None);
    assert!(scene.lines.take().is_empty());
}

#[test]
fn an_effect_ends_before_it_starts_again() {
    let (effect, lines) = (Effect::default(), Rc::new(RefCell::new(Vec::new())));
    let start = |with: &i32| {
        let (with, ends) = (*with, Rc::clone(&lines));
        lines.borrow_mut().push(format!("starts {with}"));
        Some(Subscription::new(move || {
            ends.borrow_mut().push(format!("ends {with}"))
        }))
    };
    effect.update(1, start);
    effect.update(1, start);
    effect.update(2, start);
    drop(effect);
    assert_eq!(*lines.borrow(), ["starts 1", "ends 1", "starts 2", "ends 2"]);
}

#[test]
fn an_effect_can_update_itself_while_it_starts() {
    let effect = Rc::new(Effect::default());
    let runs = Rc::new(Cell::new(0));
    let (inner, counts) = (Rc::clone(&effect), Rc::clone(&runs));
    effect.update(1, move |_| {
        inner.update(2, |_| None);
        counts.set(counts.get() + 1);
        None
    });
    assert_eq!(runs.get(), 1);
}

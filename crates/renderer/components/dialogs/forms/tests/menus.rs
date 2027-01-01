//! What the menus of the fields hold for a typed text, beside the originals' menus. `fixtures/record/menus.ts` has
//! the same options, fonts and models.

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use dioxus_html::SerializedFormData;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::ModelAliasOption;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxMenu, ComboboxOption};
use kangentic_ui_dialogs::font_combobox::{FontCombobox, FontComboboxMenu};
use kangentic_ui_dialogs::model_combobox::{ModelCombobox, ModelComboboxMenu, id_for_typed_name};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_utils_board::format::format_tokens::{
    DisplayNames, build_offered_ids_by_display_name,
};
use serde_json::json;

use crate::drawn;
use crate::send::send;

/// An app around it that does nothing.
struct Quiet;

impl Outside for Quiet {}

#[derive(Clone)]
struct Draws(Rc<dyn Fn() -> Element>);

impl PartialEq for Draws {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn Shows(draws: Draws) -> Element {
    use_outside_provider(|| Rc::new(Quiet));
    use_core_provider(|| Core::new(FakeCore::default()));
    (draws.0)()
}

fn markup(draws: impl Fn() -> Element + 'static) -> Vec<String> {
    let draws = Draws(Rc::new(draws));
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { draws });
    page.rebuild_in_place();
    // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
    page.mark_all_dirty();
    page.render_immediate(&mut NoOpMutations);
    drawn::drawn(&dioxus_ssr::render(&page))
}

/// Compares every case, and prints each that differs.
fn compare(recording: &str, draws: impl Fn(&Case) -> Element + Clone + 'static) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let case = Rc::new(case);
        let (given, draws) = (Rc::clone(&case), draws.clone());
        let drawn = markup(move || draws(&given));
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases of {recording} differ");
}

fn texts<const COUNT: usize>(texts: [&str; COUNT]) -> Vec<String> {
    texts.map(str::to_owned).to_vec()
}

fn languages() -> Vec<ComboboxOption> {
    let with_detail = |value, label, detail: &str| ComboboxOption {
        detail: Some(detail.to_owned()),
        ..ComboboxOption::new(value, label)
    };
    vec![
        ComboboxOption::new("en", "English"),
        with_detail("zh-cn", "Chinese", "(zh-cn)"),
        with_detail("x", "Plain \"quoted\" <one>", ""),
        with_detail("pt-br", "Portuguese", "Brasil"),
    ]
}

fn fonts() -> Vec<String> {
    texts(["Consolas", "Courier New", "JetBrains Mono"])
}

fn models() -> Vec<String> {
    texts([
        "claude-opus-5-5",
        "claude-opus-5-5[1m]",
        "claude-sonnet-5-5",
        "claude-sonnet-5",
        "claude-sonnet-5[1m]",
        "claude-haiku-4-5",
        "claude-haiku-4-5-20251001",
        "claude-haiku-4-5-20250901",
        "gemini-2.5-pro[1m]",
        "opus",
    ])
}

fn names() -> DisplayNames {
    let names = [
        ("claude-opus-5-5", "Opus 5.5"),
        ("claude-sonnet-5-5", "Sonnet 5.5"),
        ("claude-sonnet-5", "Sonnet 5"),
        ("claude-haiku-4-5-20251001", "Haiku 4.5"),
        ("opus", "Opus"),
        ("sonnet", "Sonnet"),
    ];
    names
        .map(|(id, name)| (id.to_owned(), name.to_owned()))
        .into()
}

fn aliases() -> Vec<ModelAliasOption> {
    let alias = |id: &str, resolves_to: Option<&str>| ModelAliasOption {
        id: id.to_owned(),
        resolves_to: resolves_to.map(str::to_owned),
    };
    vec![
        alias("opus", Some("claude-opus-5-5")),
        alias("sonnet", Some("claude-sonnet-5-5")),
        alias("best", None),
    ]
}

#[test]
fn options_with_the_typed_text_show() {
    compare("option-menu", |case| {
        let (value, filter_text, test_id): (String, String, String) =
            (case.argument(0), case.argument(1), case.argument(2));
        rsx! {
            ComboboxMenu { options: languages(), value, filter_text, test_id, onselect: |_| {}, onrowkey: |_| {} }
        }
    });
}

#[test]
fn fonts_with_the_typed_text_show() {
    compare("font-menu", |case| {
        let (value, filter_text): (String, String) = (case.argument(0), case.argument(1));
        rsx! {
            FontComboboxMenu {
                fonts: fonts(),
                value,
                filter_text,
                test_id: "font-combobox",
                onselect: |_| {},
                onrowkey: |_| {},
            }
        }
    });
}

#[test]
fn models_with_the_typed_text_show() {
    compare("model-menu", |case| {
        let (value, filter_text): (String, String) = (case.argument(0), case.argument(1));
        let model_aliases = if case.argument(3) {
            aliases()
        } else {
            Vec::new()
        };
        let more: Option<Vec<String>> = case.argument(4);
        let windows = json!({ "claude-sonnet-5-5": 200_000, "claude-haiku-4-5": 1_000_000, "claude-opus-5-5": 200_000 });
        rsx! {
            ModelComboboxMenu {
                value,
                available_models: [models(), more.unwrap_or_default()].concat(),
                model_aliases,
                filter_text,
                context_windows: serde_json::from_value(windows).unwrap_or_default(),
                model_display_names: names(),
                is_expanded: case.argument::<bool>(2),
                ontoggleversions: |()| {},
                onselect: |_| {},
                onrowkey: |_| {},
                onchipkey: |_| {},
            }
        }
    });
}

#[test]
fn a_typed_name_becomes_the_id_of_an_offered_model() {
    let aliases = aliases().into_iter().map(|alias| alias.id);
    let offered: Vec<String> = models().into_iter().chain(aliases).collect();
    let ids: HashMap<String, String> = build_offered_ids_by_display_name(&offered, &names());
    let id = |typed: &str| id_for_typed_name(typed, &ids);
    assert_eq!(id("Opus").as_deref(), Some("opus"));
    assert_eq!(id(" opus 5.5 ").as_deref(), Some("claude-opus-5-5"));
    // The id already, no name of a model here, and nothing typed.
    for typed in ["opus", "Gemini 2.5", ""] {
        assert_eq!(id(typed), None, "{typed}");
    }
}

/// A computer whose fonts cannot be listed: the field has no menu, and takes a typed name all the same.
#[test]
fn a_font_is_typed_where_none_is_listed() {
    let heard = Rc::new(RefCell::new(Vec::<String>::new()));
    let hears = Rc::clone(&heard);
    let draws = Draws(Rc::new(move || {
        let hears = Rc::clone(&hears);
        rsx! {
            FontCombobox {
                value: "",
                onchange: move |font: String| hears.borrow_mut().push(font),
                fonts: Vec::new(),
                test_id: "font",
            }
        }
    }));
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { draws });
    page.rebuild_in_place();
    let typed = SerializedFormData::new("Fira Code".to_owned(), Vec::new());
    send(&page, ("data-testid", "font"), "input", typed);
    page.render_immediate(&mut NoOpMutations);

    assert_eq!(*heard.borrow(), ["Fira Code"]);
    let html = dioxus_ssr::render(&page);
    assert!(
        html.contains("Fira Code") && !html.contains("No fonts match"),
        "{html}"
    );
}

#[test]
fn a_closed_field_draws_what_the_original_draws() {
    compare("field-markup", |case| {
        let name: String = case.argument(0);
        let muted = kangentic_ui_dialogs::combobox::PlaceholderVariant::Muted;
        match name.as_str() {
            "options" => rsx! {
                Combobox { value: "", onchange: |_| {}, options: languages() }
            },
            "options value" => rsx! {
                Combobox { value: "zh-cn", onchange: |_| {}, options: languages(), class: "flex-1", test_id: "language" }
            },
            "options unknown value" => rsx! {
                Combobox { value: "gone", onchange: |_| {}, options: languages(), allow_clear: false }
            },
            "options disabled" => rsx! {
                Combobox { value: "en", onchange: |_| {}, options: languages(), disabled: true, placeholder: "Off" }
            },
            "options muted icon" => rsx! {
                Combobox {
                    value: "",
                    onchange: |_| {},
                    options: languages(),
                    placeholder: "Agent default",
                    placeholder_variant: muted,
                    leading_icon: rsx! {
                        b { "icon" }
                    },
                }
            },
            "options none" => rsx! {
                Combobox { value: "", onchange: |_| {}, options: Vec::new() }
            },
            "fonts" => rsx! {
                FontCombobox { value: "Consolas", onchange: |_| {}, fonts: fonts(), class: "w-64" }
            },
            "fonts none" => rsx! {
                FontCombobox { value: "", onchange: |_| {}, fonts: Vec::new() }
            },
            "models" => rsx! {
                ModelCombobox { value: "", onchange: |_| {}, available_models: models() }
            },
            "models alias" => rsx! {
                ModelCombobox {
                    value: "opus",
                    onchange: |_| {},
                    available_models: models(),
                    model_aliases: aliases(),
                    model_display_names: names(),
                    class: "w-full",
                    test_id: "model",
                }
            },
            "models unknown value" => rsx! {
                ModelCombobox {
                    value: "claude-haiku-4-5-20251001",
                    onchange: |_| {},
                    available_models: Vec::new(),
                    model_display_names: names(),
                }
            },
            _ => rsx! {
                ModelCombobox {
                    value: "",
                    onchange: |_| {},
                    available_models: Vec::new(),
                    placeholder: "Agent default",
                    placeholder_variant: muted,
                }
            },
        }
    });
}

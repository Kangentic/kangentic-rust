//! An icon that is stored by its name: a column's and a shortcut's. `ui-utils-text` says which icon a name
//! is, and this draws it.

use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{OrUnknown, Swimlane, SwimlaneRole};
use kangentic_ui_kit::icon::HAMMER;
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::look::icon_registry::{CatalogIcon, IconRegistry};
use kangentic_ui_utils_text::look::swimlane_icons::{
    COLUMN_DOT_FALLBACK_COLOR, COLUMN_ICON_STROKE_WIDTH, column_dot_size, role_icon_name,
};
use kangentic_ui_utils_text::registration::Registration;

use crate::badges::pill::one_value;
use crate::outside::use_outside;

/// What of a column says which icon it has.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ColumnIcon {
    pub icon: Option<String>,
    pub role: Option<OrUnknown<SwimlaneRole>>,
}

impl From<&Swimlane> for ColumnIcon {
    fn from(swimlane: &Swimlane) -> Self {
        Self {
            icon: swimlane.icon.clone(),
            role: swimlane.role.clone(),
        }
    }
}

struct Icons {
    registry: Rc<IconRegistry>,
    _loaded: Registration,
}

static ICONS: GlobalSignal<Option<Icons>> = Signal::global(|| None);
/// Goes up when the whole catalog has come.
static VERSION: GlobalSignal<u32> = Signal::global(|| 0);

struct Tasks;

impl Spawn for Tasks {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        // A task of Dioxus, because its end writes a signal.
        spawn_forever(work);
    }
}

/// The window's one registry of icons. A component that calls this is drawn again when the catalog has come.
pub fn use_icon_registry() -> Rc<IconRegistry> {
    let outside = use_outside();
    let registry = use_hook(|| {
        if let Some(icons) = ICONS.peek().as_ref() {
            return Rc::clone(&icons.registry);
        }
        let registry = IconRegistry::new(outside.icon_catalog(), Rc::new(Tasks));
        let loaded = registry.subscribe(|| *VERSION.write() += 1);
        *ICONS.write() = Some(Icons {
            registry: Rc::clone(&registry),
            _loaded: loaded,
        });
        registry
    });
    VERSION.read();
    registry
}

/// The icon of a stored name, or `None` while it loads and for an unknown one. A name that is not there yet
/// starts the load.
pub fn use_registry_icon(name: Option<&str>) -> Option<Rc<CatalogIcon>> {
    let registry = use_icon_registry();
    let is_pending = registry.is_pending(name);
    use_effect({
        let registry = Rc::clone(&registry);
        use_reactive!(|is_pending| {
            if is_pending {
                registry.warm_catalog();
            }
        })
    });
    registry.resolve(name)
}

/// The name of the icon a column shows, or `None` for a dot. It starts the load of a name that is not there
/// yet.
pub fn use_swimlane_icon_name(swimlane: Option<&Swimlane>) -> Option<String> {
    use_column_icon_name(swimlane.map(ColumnIcon::from).as_ref())
}

fn use_column_icon_name(column: Option<&ColumnIcon>) -> Option<String> {
    let own = use_registry_icon(column.and_then(|column| column.icon.as_deref()));
    let column = column?;
    let name = column.icon.as_ref().filter(|_| own.is_some()).cloned();
    name.or_else(|| Some(role_icon_name(column.role.as_ref()?.known()?).to_owned()))
}

/// The icon of a stored name, or `fallback`, or nothing.
#[component]
pub fn RegistryIcon(
    name: Option<String>,
    fallback: Option<IconData>,
    #[props(default = 24.0)] size: f64,
    #[props(default = 2.0)] stroke_width: f64,
    #[props(default)] class: String,
    style: Option<String>,
) -> Element {
    let icon = use_registry_icon(name.as_deref());
    let icon = icon.map(|icon| IconData::from_catalog(icon.classes.clone(), icon.shapes.clone()));
    let Some(icon) = icon.or(fallback) else {
        return VNode::empty();
    };
    rsx! {
        Icon { icon, size, stroke_width, class, style }
    }
}

/// A shortcut's icon. A hammer stands in for none and for an unknown one.
///
/// It is also `shortcutIcon(name)`: what takes an icon as a component there takes an element here.
#[component]
pub fn ShortcutGlyph(
    name: Option<String>,
    #[props(default = 24.0)] size: f64,
    #[props(default = 2.0)] stroke_width: f64,
    #[props(default)] class: String,
    style: Option<String>,
) -> Element {
    let name = name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "hammer".to_owned());
    rsx! {
        RegistryIcon { name, fallback: HAMMER, size, stroke_width, class, style }
    }
}

/// A column's icon, or a dot in its color in a box as large. Without a color the icon has the text's.
#[component]
pub fn ColumnGlyph(
    #[props(into)] column: ColumnIcon,
    size: f64,
    #[props(default = COLUMN_ICON_STROKE_WIDTH)] stroke_width: f64,
    color: Option<String>,
) -> Element {
    if let Some(name) = use_column_icon_name(Some(&column)) {
        let style = color.map(|color| format!("color:{}", one_value(&color)));
        return rsx! {
            RegistryIcon { name, size, stroke_width, style }
        };
    }
    let dot = column_dot_size(size);
    let color = color.unwrap_or_else(|| COLUMN_DOT_FALLBACK_COLOR.to_owned());
    rsx! {
        span {
            class: "inline-flex items-center justify-center shrink-0",
            style: "width:{size}px;height:{size}px",
            "data-testid": "column-glyph-dot",
            span {
                class: "block rounded-full",
                style: "width:{dot}px;height:{dot}px;background-color:{one_value(&color)}",
            }
        }
    }
}

/// A column's icon or dot in the column's color. The dot has the caller's class.
#[component]
pub fn SwimlaneIcon(swimlane: Swimlane, size: f64, #[props(into)] dot_class: String) -> Element {
    let color = one_value(&swimlane.color);
    match use_swimlane_icon_name(Some(&swimlane)) {
        Some(name) => rsx! {
            span { style: "color:{color}",
                RegistryIcon { name, size, stroke_width: COLUMN_ICON_STROKE_WIDTH }
            }
        },
        None => rsx! {
            div { class: dot_class, style: "background-color:{color}" }
        },
    }
}

//! The icons a user picks and the app stores by name: those of columns, shortcuts and saved prompts.
//!
//! The 15 a new board uses are part of the app. The other 2,184 come as one text, read the first time a screen
//! needs one, so a window that never does pays nothing for them. [`IconCatalogSource`] says where that text is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_utils_board::page::Spawn;

use crate::registration::{Listeners, Registration};

/// The text of [`IconCatalog::read`] with every icon, for a source that has it in the app itself. It is half a
/// megabyte, and only an app that names it here holds it.
pub const ICON_CATALOG_TEXT: &str = include_str!("../assets/icon-catalog.txt");

const CORE_ICONS_TEXT: &str = include_str!("../assets/core-icons.txt");

/// One icon of lucide's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogIcon {
    /// What the app stores.
    pub name: String,
    /// What the icon picker calls it. English only, as lucide has it.
    pub label: String,
    /// The classes of its `<svg>` past `lucide`: its name in lucide, then its older ones.
    pub classes: String,
    /// The SVG inside, on a 24 by 24 field.
    pub shapes: String,
}

/// Whether a word begins at `character` in a name such as `CircleCheckBig` or `Grid2X2`.
fn begins_word(before: Option<char>, character: char) -> bool {
    let is_small = |before: char| before.is_ascii_lowercase() || before.is_ascii_digit();
    character.is_ascii_uppercase() && before.is_some_and(is_small)
}

fn split_words(value: &str, separator: char) -> String {
    let mut words = String::with_capacity(value.len() + 8);
    let mut before = None;
    for character in value.chars() {
        if begins_word(before, character) {
            words.push(separator);
        }
        words.push(character);
        before = Some(character);
    }
    words
}

/// `CircleCheckBig` as `circle-check-big`.
#[must_use]
pub fn to_kebab_case(value: &str) -> String {
    split_words(value, '-').to_lowercase()
}

/// `CircleCheckBig` as `Circle Check Big`.
#[must_use]
pub fn to_display_label(value: &str) -> String {
    split_words(value, ' ')
}

/// The names lucide gave up, and what each is called now. A board may still hold the old ones.
#[rustfmt::skip]
pub const LEGACY_ICON_NAMES: [(&str, &str); 52] = [
    ("accessibility", "person-wheelchair-mobility"),
    ("archive-restore", "archive-arrow-up"),
    ("badge-alert", "badge-exclamation-point"),
    ("battery-warning", "battery-exclamation-point"),
    ("bike", "person-cycling"),
    ("bold", "letter-b"),
    ("book-alert", "book-exclamation-point"),
    ("circle-alert", "circle-exclamation-point"),
    ("circle-arrow-out-down-left", "circle-arrow-down-left-exit"),
    ("circle-arrow-out-down-right", "circle-arrow-down-right-exit"),
    ("circle-arrow-out-up-left", "circle-arrow-up-left-exit"),
    ("circle-arrow-out-up-right", "circle-arrow-up-right-exit"),
    ("circle-parking", "circle-letter-p"),
    ("circle-parking-off", "circle-letter-poff"),
    ("clock-alert", "clock-exclamation-point"),
    ("cloud-alert", "cloud-exclamation-point"),
    ("copyright", "circle-letter-c"),
    ("flip-horizontal2", "carets-to-axis-dashed-horizontal"),
    ("flip-vertical2", "carets-to-axis-dashed-vertical"),
    ("fold-horizontal", "arrows-to-axis-dashed-vertical"),
    ("fold-vertical", "arrows-to-axis-dashed-horizontal"),
    ("heading", "letter-h"),
    ("link2", "link-horizontal"),
    ("link2-off", "link-horizontal-off"),
    ("mail-warning", "mail-exclamation-point"),
    ("message-circle-warning", "message-circle-exclamation-point"),
    ("message-square-warning", "message-square-exclamation-point"),
    ("navigation2", "navigation-vertical"),
    ("navigation2-off", "navigation-vertical-off"),
    ("octagon-alert", "octagon-exclamation-point"),
    ("person-standing", "person-arms-spread"),
    ("rectangle-landscape-play", "rectangle-horizontal-play"),
    ("search-alert", "search-exclamation-point"),
    ("shield-alert", "shield-exclamation-point"),
    ("square-arrow-out-down-left", "square-arrow-down-left-exit"),
    ("square-arrow-out-down-right", "square-arrow-down-right-exit"),
    ("square-arrow-out-up-left", "square-arrow-up-left-exit"),
    ("square-arrow-out-up-right", "square-arrow-up-right-exit"),
    ("square-centerline-dashed-horizontal", "square-axis-dashed-vertical"),
    ("square-centerline-dashed-vertical", "square-axis-dashed-horizontal"),
    ("square-m", "square-letter-m"),
    ("square-parking", "square-letter-p"),
    ("square-parking-off", "square-letter-poff"),
    ("square-split-horizontal", "square-axis-vertical"),
    ("square-split-vertical", "square-axis-horizontal"),
    ("triangle-alert", "triangle-exclamation-point"),
    ("triangles-centerline-dashed-horizontal", "carets-to-axis-dashed-horizontal"),
    ("triangles-centerline-dashed-vertical", "carets-to-axis-dashed-vertical"),
    ("unfold-horizontal", "arrows-from-axis-dashed-vertical"),
    ("unfold-vertical", "arrows-from-axis-dashed-horizontal"),
    ("unlink", "link-broken"),
    ("unlink2", "link-horizontal-broken"),
];

/// The name lucide has for an icon now.
#[must_use]
pub fn canonical_icon_name(name: &str) -> &str {
    let renamed = LEGACY_ICON_NAMES.iter().find(|(old, _)| *old == name);
    renamed.map_or(name, |(_, new)| new)
}

/// Icons in lucide's order, and by name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IconCatalog {
    icons: Vec<Rc<CatalogIcon>>,
    by_name: IndexMap<String, Rc<CatalogIcon>>,
}

impl IconCatalog {
    /// Reads one icon a line: its key in lucide, its classes and its shapes, with a tab between.
    #[must_use]
    pub fn read(text: &str) -> Self {
        let mut catalog = Self::default();
        for line in text.lines() {
            let mut fields = line.splitn(3, '\t');
            let (Some(key), Some(classes), Some(shapes)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let icon = Rc::new(CatalogIcon {
                name: to_kebab_case(key),
                label: to_display_label(key),
                classes: classes.to_owned(),
                shapes: shapes.to_owned(),
            });
            catalog.icons.push(Rc::clone(&icon));
            // Two keys can give one name. The later icon has it then, as in the original.
            catalog.by_name.insert(icon.name.clone(), icon);
        }
        catalog
    }

    /// Every icon, for the picker. A name can come twice.
    #[must_use]
    pub fn icons(&self) -> &[Rc<CatalogIcon>] {
        &self.icons
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Rc<CatalogIcon>> {
        self.by_name.get(name)
    }
}

/// Where the text of the whole catalog is: a file beside the page, or [`ICON_CATALOG_TEXT`].
pub trait IconCatalogSource {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>>;
}

/// The catalog, once it is there. Everyone who asks while it loads waits for the same one.
pub type LoadedIconCatalog =
    Shared<LocalBoxFuture<'static, Result<Rc<IconCatalog>, Rc<CaughtError>>>>;

pub struct IconRegistry {
    core: IconCatalog,
    source: Rc<dyn IconCatalogSource>,
    spawn: Rc<dyn Spawn>,
    catalog: RefCell<Option<Rc<IconCatalog>>>,
    loading: RefCell<Option<LoadedIconCatalog>>,
    version: Cell<u32>,
    listeners: Listeners,
}

impl IconRegistry {
    /// The page has one of these. `spawn` ends a load that nobody waits for.
    #[must_use]
    pub fn new(source: Rc<dyn IconCatalogSource>, spawn: Rc<dyn Spawn>) -> Rc<Self> {
        Rc::new(Self {
            core: IconCatalog::read(CORE_ICONS_TEXT),
            source,
            spawn,
            catalog: RefCell::default(),
            loading: RefCell::default(),
            version: Cell::new(0),
            listeners: Listeners::default(),
        })
    }

    /// The icons that are always there (`CORE_ICONS`).
    #[must_use]
    pub const fn core_icons(&self) -> &IconCatalog {
        &self.core
    }

    /// The icon of a stored name. `None` for no name, for an unknown one, and for one that is not loaded yet.
    #[must_use]
    pub fn resolve(&self, name: Option<&str>) -> Option<Rc<CatalogIcon>> {
        let name = canonical_icon_name(name.filter(|name| !name.is_empty())?);
        if let Some(icon) = self.core.get(name) {
            return Some(Rc::clone(icon));
        }
        self.catalog.borrow().as_ref()?.get(name).cloned()
    }

    #[must_use]
    pub fn loaded_catalog(&self) -> Option<Rc<IconCatalog>> {
        self.catalog.borrow().clone()
    }

    /// Whether the name may be an icon once the catalog is loaded.
    #[must_use]
    pub fn is_pending(&self, name: Option<&str>) -> bool {
        let has_no_icon =
            |name: &str| !name.is_empty() && self.core.get(canonical_icon_name(name)).is_none();
        self.catalog.borrow().is_none() && name.is_some_and(has_no_icon)
    }

    /// Loads the catalog, once. After a failure the next call tries again.
    pub fn load_catalog(self: &Rc<Self>) -> LoadedIconCatalog {
        if let Some(catalog) = self.loaded_catalog() {
            return ready(catalog);
        }
        if let Some(loading) = self.loading.borrow().clone() {
            return loading;
        }
        let (registry, text) = (Rc::clone(self), self.source.load());
        let load = async move {
            let text = text.await;
            registry.loading.take();
            let catalog = Rc::new(IconCatalog::read(&text.map_err(Rc::new)?));
            registry.catalog.replace(Some(Rc::clone(&catalog)));
            registry.version.set(registry.version.get() + 1);
            registry.listeners.call_live();
            Ok(catalog)
        };
        let loading = load.boxed_local().shared();
        self.loading.replace(Some(loading.clone()));
        self.spawn.spawn(loading.clone().map(drop).boxed_local());
        loading
    }

    /// Loads the catalog for whoever listens. A failure shows as an icon that stays out.
    pub fn warm_catalog(self: &Rc<Self>) {
        drop(self.load_catalog());
    }

    /// What to wait for before these names can be drawn, or `None` when they all can be now. It ends when the
    /// load fails too, since a board has to open without its icons then.
    #[must_use]
    pub fn ensure<'names>(
        self: &Rc<Self>,
        names: impl IntoIterator<Item = Option<&'names str>>,
    ) -> Option<LocalBoxFuture<'static, ()>> {
        let is_any_pending = names.into_iter().any(|name| self.is_pending(name));
        is_any_pending.then(|| self.load_catalog().map(|_| ()).boxed_local())
    }

    /// Calls `listener` when the catalog has come.
    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Registration {
        self.listeners.add(listener)
    }

    /// Goes up when the catalog has come, for a screen that draws again on a change.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version.get()
    }
}

fn ready(catalog: Rc<IconCatalog>) -> LoadedIconCatalog {
    std::future::ready(Ok(catalog)).boxed_local().shared()
}

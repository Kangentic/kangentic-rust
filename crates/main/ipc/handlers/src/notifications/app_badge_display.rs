//! `app-badge-display.ts`: puts the count of waiting agents on the app's icon, as each system does it.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

use kangentic_i18n::t;

use super::badge_overlay_image::{DrawingPage, OverlayImage, OverlayImages, overlay_label};
use crate::app::Background;

/// The main window, for its button on the taskbar of Windows.
pub trait BadgeWindow: DrawingPage {
    /// `window.id`
    fn id(&self) -> u32;

    fn is_destroyed(&self) -> bool;

    /// `setOverlayIcon`. `None` takes the overlay away.
    fn set_overlay(&self, image: Option<&OverlayImage>, description: &str);

    /// Listens for `show` and for `focus`, as long as the window is there.
    fn on_return(&self, listener: Rc<dyn Fn()>);
}

/// The main window of now. A rebuilt one takes the place of the one before.
pub type MainBadgeWindow = Rc<dyn Fn() -> Rc<dyn BadgeWindow>>;

/// `createAppBadgeDisplay` on macOS and Linux: `set_badge_count` is the system's own `app.setBadgeCount`, which
/// says `false` on a desktop that shows no counts.
pub fn system_badge(set_badge_count: impl Fn(usize) -> bool + 'static) -> Rc<dyn Fn(usize)> {
    Rc::new(move |count| {
        set_badge_count(count);
    })
}

/// `createAppBadgeDisplay` on Windows, where the count is a picture over the button.
pub struct TaskbarBadge {
    this: Weak<Self>,
    window: MainBadgeWindow,
    background: Rc<dyn Background>,
    images: OverlayImages,
    latest_count: Cell<usize>,
    /// The window whose return puts the overlay back.
    puts_back_on: Cell<Option<u32>>,
    /// `applied`
    applied: RefCell<(Option<Rc<OverlayImage>>, String)>,
}

impl TaskbarBadge {
    #[must_use]
    pub fn new(
        window: MainBadgeWindow,
        background: Rc<dyn Background>,
        images: OverlayImages,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            window,
            background,
            images,
            latest_count: Cell::new(0),
            puts_back_on: Cell::new(None),
            applied: RefCell::default(),
        })
    }

    pub fn show(self: &Rc<Self>, count: usize) {
        self.latest_count.set(count);
        let window = (self.window)();
        let Some(label) = overlay_label(count).filter(|_| !window.is_destroyed()) else {
            self.apply(None, String::new());
            return;
        };
        let drawing = self.images.load(&*window, &label);
        let badge = self.clone();
        self.background.spawn(Box::pin(async move {
            match drawing.await {
                Ok(image) => badge.drawn(count, image),
                Err(error) => {
                    tracing::error!("[NOTIFICATION] could not draw the taskbar overlay {error}");
                    if count == badge.latest_count.get() {
                        badge.apply(None, String::new());
                    }
                }
            }
        }));
    }

    fn drawn(&self, count: usize, image: Rc<OverlayImage>) {
        // A newer count is on its way, or is there already.
        if count != self.latest_count.get() {
            return;
        }
        let description = t!(
            "{count, plural, one {# agent needs you} other {# agents need you}}",
            count = count
        );
        self.apply(Some(image), description);
        self.put_back_on_return();
    }

    fn apply(&self, image: Option<Rc<OverlayImage>>, description: String) {
        self.applied.replace((image, description));
        self.put_back();
    }

    fn put_back(&self) {
        let window = (self.window)();
        if window.is_destroyed() {
            return;
        }
        let (image, description) = self.applied.borrow().clone();
        window.set_overlay(image.as_deref(), &description);
    }

    /// Windows loses the overlay when its Explorer starts again, so it goes back on when the user returns.
    fn put_back_on_return(&self) {
        let window = (self.window)();
        if self.puts_back_on.get() == Some(window.id()) || window.is_destroyed() {
            return;
        }
        self.puts_back_on.set(Some(window.id()));
        let badge = self.this.clone();
        window.on_return(Rc::new(move || {
            if let Some(badge) = badge.upgrade() {
                badge.put_back();
            }
        }));
    }
}

impl fmt::Debug for TaskbarBadge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskbarBadge")
            .field("latest_count", &self.latest_count)
            .finish_non_exhaustive()
    }
}

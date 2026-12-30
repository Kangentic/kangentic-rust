//! Panes' views on macOS. Each is a view of the app's window with Chromium's own view inside it.
//!
//! A pane is known by a number, and never by its view's address. One that is gone is an error then, and no crash.
//! Everything here runs on the main thread, where the views are.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

use kangentic_browser_pane::{PaneError, Rect, WindowHandle};
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSEvent, NSResponder, NSView,
    NSWindow, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::{NSPoint, NSRect};
use objc2_quartz_core::CAShapeLayer;

use super::engine;
use crate::app_side::{Host, HostWindows, parts_around};
use crate::in_app::points::{Area, Around, moves_window};

/// Tells that a view is gone, whoever let go of it.
struct Gone(Option<Box<dyn FnOnce() + Send>>);

impl Drop for Gone {
    fn drop(&mut self) {
        if let Some(gone) = self.0.take() {
            gone();
        }
    }
}

struct Pane {
    is_shown: Cell<bool>,
    /// Whether the user's mouse reaches the page. Chromium gets an agent's clicks without the view.
    takes_input: Cell<bool>,
    /// In the view's own points. A click in one goes to what is under the pane.
    holes: RefCell<Vec<Area>>,
    /// Where the app's own page has its title bar, in the page's pixels. A pane has none.
    title: RefCell<Vec<(bool, Rect)>>,
    _gone: Gone,
}

define_class!(
    // SAFETY: `NSView` asks nothing of its subclasses that this one breaks, and it has no `Drop` of its own.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AppChromiumPane"]
    #[ivars = Pane]
    struct PaneView;

    impl PaneView {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            if self.lets_through(point) {
                None
            } else if self.is_title(point) {
                // The press comes to this view then, and not to the page.
                Some(Retained::into_super(self.retain()))
            } else {
                // SAFETY: the method of `NSView`, with the arguments the system gave.
                unsafe { msg_send![super(self), hitTest: point] }
            }
        }

        /// Only a press on the title bar comes here.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let Some(window) = self.window() else { return };
            if event.clickCount() == 2 {
                window.performZoom(None);
            } else {
                window.performWindowDragWithEvent(event);
            }
        }
    }
);

impl PaneView {
    /// A point of the view around this one, in this view's own.
    fn own_point(&self, point: NSPoint) -> NSPoint {
        // SAFETY: the view around this one holds it, and lives as long as this call.
        let around = unsafe { self.superview() };
        self.convertPoint_fromView(point, around.as_deref())
    }

    /// Whether the app's page has its title bar at this point of the view around it. The page counts from the top.
    fn is_title(&self, point: NSPoint) -> bool {
        let own = self.own_point(point);
        let from_top = self.bounds().size.height - own.y;
        moves_window(&self.ivars().title.borrow(), own.x, from_top)
    }

    /// Whether the mouse goes to what is under the pane. The point is one of the view around it.
    fn lets_through(&self, point: NSPoint) -> bool {
        let own = self.own_point(point);
        let pane = self.ivars();
        !pane.is_shown.get()
            || !pane.takes_input.get()
            || pane
                .holes
                .borrow()
                .iter()
                .any(|hole| hole.has(own.x, own.y))
    }
}

thread_local! {
    static PANES: RefCell<HashMap<isize, Weak<PaneView>>> = RefCell::default();
    static NEXT: Cell<isize> = const { Cell::new(1) };
    /// The window around every pane that is not in one of the app's. It is never shown.
    static PARKED: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
}

fn main_thread() -> Result<MainThreadMarker, PaneError> {
    MainThreadMarker::new().ok_or(PaneError::Unavailable)
}

fn pane(host: Host) -> Option<Retained<PaneView>> {
    PANES.with(|panes| panes.borrow().get(&host.0).and_then(Weak::load))
}

fn known(host: Host) -> Result<Retained<PaneView>, PaneError> {
    pane(host).ok_or(PaneError::Closed)
}

/// The view that fills a window of this app. The window library sets another one once it has made its page, so it is
/// asked for each time.
fn content_of(window: WindowHandle) -> Result<Retained<NSView>, PaneError> {
    let windows = NSApplication::sharedApplication(main_thread()?).windows();
    let ours = windows
        .iter()
        .find(|ours| Retained::as_ptr(ours) as isize == window.0);
    ours.and_then(|window| window.contentView())
        .ok_or(PaneError::BadWindow)
}

fn parked(main: MainThreadMarker) -> Result<Retained<NSView>, PaneError> {
    let window = PARKED.with(|parked| {
        Retained::clone(parked.borrow_mut().get_or_insert_with(|| {
            let area = rect(Area {
                x: 0.0,
                y: 0.0,
                width: 1280.0,
                height: 800.0,
            });
            // SAFETY: the arguments are plain values, and the window is never closed.
            unsafe {
                let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(main),
                    area,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                );
                window.setReleasedWhenClosed(false);
                window
            }
        }))
    });
    window.contentView().ok_or(PaneError::BadWindow)
}

const fn rect(area: Area) -> NSRect {
    CGRect {
        origin: CGPoint {
            x: area.x,
            y: area.y,
        },
        size: CGSize {
            width: area.width,
            height: area.height,
        },
    }
}

fn scale_of(view: &NSView) -> f64 {
    view.window()
        .map_or(1.0, |window| window.backingScaleFactor())
}

fn put(view: &NSView, parent: &NSView, bounds: Rect) {
    let around = Around {
        height: parent.bounds().size.height,
        is_flipped: parent.isFlipped(),
        scale: scale_of(parent),
    };
    // The distance to the top stays when the window changes its size, until the app places the pane anew.
    view.setAutoresizingMask(if around.is_flipped {
        NSAutoresizingMaskOptions::ViewMaxYMargin
    } else {
        NSAutoresizingMaskOptions::ViewMinYMargin
    });
    view.setFrame(rect(around.area(bounds)));
    // A view that once had no size does not follow the one around it any more.
    for page in &view.subviews() {
        page.setFrame(view.bounds());
    }
}

/// Whether what has the keyboard in this view's window is in the view.
fn holds_keyboard(view: &NSView) -> bool {
    let holder = view.window().and_then(|window| window.firstResponder());
    let holder = holder.and_then(|holder| holder.downcast::<NSView>().ok());
    holder.is_some_and(|holder| holder.isDescendantOf(view))
}

/// Give the keyboard back to the app's page when a pane has it. The user would go on typing into a page nobody sees.
fn release_keyboard(view: &NSView) {
    let Some(window) = view.window().filter(|_| holds_keyboard(view)) else {
        return;
    };
    // SAFETY: the view around this one holds it, and lives as long as this call.
    let beside = unsafe { view.superview() }.map(|around| around.subviews());
    let page = beside.and_then(|beside| {
        let is_pane = |view: &Retained<NSView>| view.downcast_ref::<PaneView>().is_some();
        // The page of WebKit is a view beside the panes. Our own is in the lowest of them.
        let page = beside.iter();
        let page = page.filter(|view| !is_pane(view) && view.acceptsFirstResponder());
        let lowest = beside.iter().find(is_pane);
        let lowest = lowest.filter(|lowest| !std::ptr::eq(&raw const **lowest, view));
        let own = lowest.and_then(|lowest| lowest.subviews().firstObject());
        page.chain(own).next()
    });
    window.makeFirstResponder(page.as_deref().map(|page| -> &NSResponder { page }));
}

pub(crate) struct Views;

impl HostWindows for Views {
    fn create(
        &self,
        parent: Option<WindowHandle>,
        bounds: Rect,
        gone: Box<dyn FnOnce() + Send>,
    ) -> Result<Host, PaneError> {
        let main = main_thread()?;
        let parent = match parent {
            Some(window) => content_of(window)?,
            None => parked(main)?,
        };
        let made = PaneView::alloc(main).set_ivars(Pane {
            is_shown: Cell::new(false),
            takes_input: Cell::new(true),
            holes: RefCell::default(),
            title: RefCell::default(),
            _gone: Gone(Some(gone)),
        });
        // SAFETY: the method of `NSView` that makes one, with a plain value.
        let view: Retained<PaneView> =
            unsafe { msg_send![super(made), initWithFrame: NSRect::ZERO] };
        // Alone a layer can be cut.
        view.setWantsLayer(true);
        view.setAlphaValue(0.0);
        parent.addSubview(&view);
        put(&view, &parent, bounds);
        let host = Host(NEXT.with(|next| next.replace(next.get() + 1)));
        PANES.with(|panes| {
            let mut panes = panes.borrow_mut();
            panes.retain(|_, view| view.load().is_some());
            panes.insert(host.0, Weak::from_retained(&view));
        });
        Ok(host)
    }

    fn destroy(&self, host: Host) {
        // Chromium's view may still be inside and ends with this one, which it may not do in the middle of a call.
        engine::later(move || {
            if let Some(view) = pane(host) {
                release_keyboard(&view);
                view.removeFromSuperview();
            }
        });
    }

    fn place(&self, host: Host, bounds: Rect) -> Result<(), PaneError> {
        let view = known(host)?;
        // SAFETY: the view around this one holds it, and lives as long as this call.
        let parent = unsafe { view.superview() }.ok_or(PaneError::BadWindow)?;
        put(&view, &parent, bounds);
        Ok(())
    }

    fn raise(&self, host: Host) -> Result<(), PaneError> {
        let view = known(host)?;
        // SAFETY: as in `place`.
        let parent = unsafe { view.superview() }.ok_or(PaneError::BadWindow)?;
        let is_on_top = parent
            .subviews()
            .lastObject()
            .is_some_and(|top| std::ptr::eq::<NSView>(&*top, &**view));
        if is_on_top {
            return Ok(());
        }
        // Adding it again takes it out for a moment, and the keyboard would stay behind.
        let holder = view
            .window()
            .filter(|_| holds_keyboard(&view))
            .and_then(|window| Some((window.firstResponder()?, window)));
        parent.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Above, None);
        if let Some((holder, window)) = holder {
            window.makeFirstResponder(Some(&holder));
        }
        Ok(())
    }

    fn show(&self, host: Host, is_shown: bool) {
        let Some(view) = pane(host) else { return };
        view.ivars().is_shown.set(is_shown);
        if !is_shown {
            release_keyboard(&view);
        }
        // `setHidden:` would tell the page that nobody sees it, and it would stop drawing.
        view.setAlphaValue(if is_shown { 1.0 } else { 0.0 });
    }

    fn take_input(&self, host: Host, takes: bool) -> Result<(), PaneError> {
        known(host)?.ivars().takes_input.set(takes);
        Ok(())
    }

    fn set_parent(&self, host: Host, parent: WindowHandle) -> Result<(), PaneError> {
        let view = known(host)?;
        content_of(parent)?.addSubview(&view);
        Ok(())
    }

    fn cut(&self, host: Host, bounds: Rect, holes: &[Rect]) -> Result<(), PaneError> {
        let view = known(host)?;
        let layer = view.layer().ok_or(PaneError::BadWindow)?;
        let own = Around {
            height: f64::from(bounds.height.max(0)) / scale_of(&view),
            is_flipped: false,
            scale: scale_of(&view),
        };
        *view.ivars().holes.borrow_mut() = holes.iter().map(|hole| own.area(*hole)).collect();
        let mask = (!holes.is_empty()).then(|| {
            let path = CGMutablePath::new();
            for part in parts_around(bounds, holes) {
                // SAFETY: no matrix is given, and the path is alive.
                unsafe {
                    CGMutablePath::add_rect(Some(&path), std::ptr::null(), rect(own.area(part)))
                };
            }
            let mask = CAShapeLayer::new();
            mask.setPath(Some(&path));
            mask
        });
        // SAFETY: the mask is new, so it is in no other layer.
        unsafe { layer.setMask(mask.as_deref().map(|mask| &**mask)) };
        Ok(())
    }

    /// The system has the edges itself. A point of the screen is one of the page's pixels, so the scale has no part in it.
    fn frame(&self, host: Host, _: Rect, areas: &[(bool, Rect)], _: f64) -> Result<(), PaneError> {
        areas.clone_into(&mut known(host)?.ivars().title.borrow_mut());
        Ok(())
    }
}

// ---- What the pages ask ----

/// Chromium's own view of a page. None when it has ended, or another view got it.
fn page_view(view: *mut c_void) -> Option<Retained<NSView>> {
    // By looking for it, so an address that is no view any more is only an address.
    let panes: Vec<_> =
        PANES.with(|panes| panes.borrow().values().filter_map(Weak::load).collect());
    panes
        .iter()
        .flat_map(|pane| pane.subviews().to_vec())
        .find(|page| Retained::as_ptr(page).cast::<c_void>() == view.cast_const())
}

/// The view a new page goes into, and its size in whole points.
pub(crate) fn inside(handle: isize) -> Option<(*mut c_void, (i32, i32))> {
    let view = pane(Host(handle))?;
    let size = view.bounds().size;
    // One of no size would never grow with the view around it.
    let length = |length: f64| (length.round() as i32).max(1);
    let address = Retained::as_ptr(&view).cast_mut().cast();
    Some((address, (length(size.width), length(size.height))))
}

/// Give a page the size of its pane.
pub(crate) fn fill(page: *mut c_void) {
    let Some(page) = page_view(page) else { return };
    // SAFETY: the view around this one holds it, and lives as long as this call.
    if let Some(around) = unsafe { page.superview() } {
        page.setFrame(around.bounds());
    }
}

pub(crate) fn is_shown(page: *mut c_void) -> bool {
    let Some(page) = page_view(page) else {
        return false;
    };
    // SAFETY: as in `fill`.
    let around = unsafe { page.superview() };
    let is_pane_shown = around
        .as_deref()
        .and_then(|around| around.downcast_ref::<PaneView>())
        .is_some_and(|pane| pane.ivars().is_shown.get());
    is_pane_shown && page.window().is_some_and(|window| window.isVisible())
}

/// Take a page's view away, which ends the page.
pub(crate) fn remove(page: *mut c_void) {
    if let Some(page) = page_view(page) {
        // Asked of the pane, because the app's page lies beside that one and not beside this view.
        // SAFETY: the view around this one holds it, and lives as long as this call.
        if let Some(around) = unsafe { page.superview() } {
            release_keyboard(&around);
        }
        page.removeFromSuperview();
    }
}

/// Whether the user's keys go to this page: the app is in front, and the page has the keyboard in its window.
pub(crate) fn has_keyboard(page: *mut c_void) -> bool {
    page_view(page).is_some_and(|page| {
        holds_keyboard(&page) && page.window().is_some_and(|window| window.isKeyWindow())
    })
}

/// Whether a key comes from no keyboard. Chromium makes the event of an agent's key itself, and for no window.
pub(crate) fn is_from_nowhere(event: *mut u8) -> bool {
    // SAFETY: Chromium gives the event it is handling, or none, and it lives as long as the call.
    let event = unsafe { event.cast::<AnyObject>().as_ref() };
    let event = event.and_then(|event| event.downcast_ref::<NSEvent>());
    event.is_none_or(|event| event.windowNumber() == 0)
}

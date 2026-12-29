//! Where the dictation chip stands. It follows the field or the terminal the text goes to.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use kangentic_ui_stores::dictation::{DictationState, DictationTargetKind, Element, GuestAnchor};
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_utils_board::dictation_anchor::{
    ChipPlacement, ChipPlacementInput, DictationAnchorTarget, place_dictation_chip,
    resolve_dictation_anchor,
};
use kangentic_ui_utils_board::guest_text_target::GuestFieldRect;
use kangentic_ui_utils_board::page::Element as _;
use kangentic_ui_utils_board::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_text::page::Frames;

use crate::reactive::{Effect, Live, use_live, use_store};
use crate::use_dictation::DictationPlace;

/// Space between the field and the chip. A field stands in a frame the chip has to clear too.
const ANCHOR_GAP_PX: f64 = 16.0;

/// What the chip is placed by. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct ChipPositionPage<P: DictationPlace> {
    pub page: P,
    pub terminals: TerminalAnchors<P::Element>,
    pub frames: Rc<dyn Frames>,
    pub dictation: Store<DictationState>,
}

/// The parts of the state that say where the text goes.
#[derive(Debug, Clone, PartialEq)]
pub struct ChipTarget {
    kind: Option<DictationTargetKind>,
    session_id: Option<String>,
    element: Option<Element>,
    content_editable_element: Option<Element>,
    guest_anchor: Option<Shared<GuestAnchor>>,
}

impl ChipTarget {
    #[must_use]
    pub fn read(state: &DictationState) -> Self {
        Self {
            kind: state.target_kind,
            session_id: state.target_session_id.clone(),
            element: state.target_element.clone(),
            content_editable_element: state.content_editable_element.clone(),
            guest_anchor: state.guest_anchor.clone(),
        }
    }

    fn anchor<P: DictationPlace>(&self) -> Option<DictationAnchorTarget<P::Element>> {
        let on_page = |element: &Element| element.get::<P::Element>().cloned();
        if let Some(guest) = &self.guest_anchor {
            let rect = guest.rect;
            return Some(DictationAnchorTarget::Guest {
                webview: on_page(&guest.webview)?,
                rect: GuestFieldRect {
                    left: rect.left.get(),
                    top: rect.top.get(),
                    width: rect.width.get(),
                    height: rect.height.get(),
                },
            });
        }
        match self.kind? {
            DictationTargetKind::Input => {
                let field = self
                    .element
                    .as_ref()
                    .or(self.content_editable_element.as_ref())?;
                Some(DictationAnchorTarget::Input {
                    element: on_page(field)?,
                })
            }
            DictationTargetKind::Terminal => {
                let session_id = self.session_id.clone().filter(|id| !id.is_empty())?;
                Some(DictationAnchorTarget::Terminal { session_id })
            }
        }
    }
}

struct Inner<P: DictationPlace> {
    page: ChipPositionPage<P>,
    /// The chip, once it is drawn.
    chip: RefCell<Option<P::Element>>,
    placement: Live<Option<ChipPlacement>>,
}

/// The place of one chip. It is measured again on every frame while this lives, because the window, the field
/// and the chip itself can all move or grow by themselves.
pub struct ChipPosition<P: DictationPlace> {
    inner: Rc<Inner<P>>,
    /// How often a chip came where none was. Each time it is measured at once.
    arrivals: Cell<u32>,
    follows: Effect<(ChipTarget, u32)>,
}

impl<P: DictationPlace> ChipPosition<P> {
    #[must_use]
    pub fn new(page: ChipPositionPage<P>) -> Self {
        Self {
            inner: Rc::new(Inner {
                page,
                chip: RefCell::default(),
                placement: Live::default(),
            }),
            arrivals: Cell::new(0),
            follows: Effect::default(),
        }
    }

    /// `None` when nothing on the screen can be stood by. The chip then goes to its corner.
    #[must_use]
    pub fn placement(&self) -> &Live<Option<ChipPlacement>> {
        &self.inner.placement
    }

    /// Follows `target` from now on. It measures at once, so the chip is not seen in its corner first. The
    /// original has the chip when it first measures. Here it can come one drawing later.
    pub fn after_draw(&self, chip: Option<P::Element>, target: ChipTarget) {
        let is_there = chip.is_some();
        let was_there = self.inner.chip.replace(chip).is_some();
        if is_there && !was_there {
            self.arrivals.set(self.arrivals.get() + 1);
        }
        self.follows
            .update((target, self.arrivals.get()), |(target, _)| {
                let following = Rc::new(Following {
                    inner: Rc::clone(&self.inner),
                    target: target.anchor::<P>(),
                });
                following.measure();
                following.follow();
                Some(Subscription::new(move || drop(following)))
            });
    }
}

/// One target that is followed. A frame that comes after it was dropped does nothing.
struct Following<P: DictationPlace> {
    inner: Rc<Inner<P>>,
    target: Option<DictationAnchorTarget<P::Element>>,
}

impl<P: DictationPlace> Following<P> {
    fn follow(self: &Rc<Self>) {
        let follows = Rc::downgrade(self);
        let next = Box::new(move |_| {
            if let Some(following) = follows.upgrade() {
                following.follow();
                following.measure();
            }
        });
        self.inner.page.frames.request_frame(next);
    }

    fn measure(&self) {
        let ChipPositionPage {
            page, terminals, ..
        } = &self.inner.page;
        let chip = self.inner.chip.borrow().clone();
        let anchor = resolve_dictation_anchor(self.target.as_ref(), page, terminals);
        let (Some(chip), Some(anchor)) = (chip, anchor) else {
            self.inner.placement.set(|placement| placement.0 = None);
            return;
        };
        let size = chip.rect();
        // Before it is laid out it has no size, and the last answer stays.
        if size.width == 0.0 || size.height == 0.0 {
            return;
        }
        let next = place_dictation_chip(&ChipPlacementInput {
            anchor,
            chip_width: size.width,
            chip_height: size.height,
            viewport: page.viewport(),
            gap: ANCHOR_GAP_PX,
        });
        self.inner
            .placement
            .set(|placement| placement.0 = Some(next));
    }
}

/// Where the chip stands now: `useDictationChipPosition`. `chip` is `None` until it is drawn.
#[must_use]
pub fn use_dictation_chip_position<P: DictationPlace>(
    chip: Option<P::Element>,
) -> Option<ChipPlacement> {
    let page = use_context::<ChipPositionPage<P>>();
    let position = use_hook(|| Rc::new(ChipPosition::new(page)));
    let target = use_store(&position.inner.page.dictation, ChipTarget::read);
    let follows = Rc::clone(&position);
    use_effect_each_drawing(move || follows.after_draw(chip, target));
    use_live(position.placement())
}

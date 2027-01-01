//! A window the page of a Browser pane opened: its title, where it may go, its zoom and its keys
//! (`hardenWebviewPopupWindow` of `window-open-policy.ts`).

use std::cell::Cell;
use std::rc::Rc;

use kangentic_analytics::analytics::renderer_classification::RendererClassification;
use kangentic_browser_sessions::pane::sign_in_refusal::{
    EmbeddedSignInRefusal, detect_embedded_sign_in_refusal,
};
use kangentic_shared_domain::browser::{EMBEDDED_BROWSER_SCHEMES, is_allowed_external_url};
use kangentic_shared_domain::browser::{ZoomDirection, step_zoom, wheel_zoom_target};

use super::open_policy::{
    PaneOpenPolicy, PopupShortcut, WindowOpenAnswer, WindowOpenDetails, popup_shortcut_for_input,
    popup_window_title_for_url,
};

/// A key in a popup, before the page gets it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(clippy::struct_excessive_bools, reason = "they are the modifier keys")]
pub struct PopupKey {
    pub is_key_down: bool,
    pub key: String,
    pub control: bool,
    pub meta: bool,
    pub alt: bool,
    /// The key is part of a character an input method puts together.
    pub is_composing: bool,
}

/// A popup's window and the page in it.
pub trait PopupWindow {
    fn is_destroyed(&self) -> bool;
    fn web_contents_id(&self) -> u32;
    fn url(&self) -> String;
    fn set_title(&self, title: &str);
    fn zoom_factor(&self) -> f64;
    fn set_zoom_factor(&self, factor: f64);
    fn reload(&self);
}

/// The pane a popup came from.
pub trait PopupPane: PaneOpenPolicy {
    /// The window exists. The pane counts it, and hears when it closes.
    fn popup_opened(&self, popup: &Rc<dyn PopupWindow>);

    /// Offers to go on in the user's own browser.
    fn show_sign_in_refusal(&self, popup: &Rc<dyn PopupWindow>, refusal: EmbeddedSignInRefusal);
}

/// Answers the events of one popup. The window library hands them over for as long as the window lives.
pub struct HardenedPopup {
    window: Rc<dyn PopupWindow>,
    opened_url: String,
    pane: Rc<dyn PopupPane>,
    marks: Rc<RendererClassification>,
    has_prompted: Cell<bool>,
}

impl HardenedPopup {
    /// `hardenWebviewPopupWindow(popupWindow, openedUrl, policy)`. `None` for a window that is gone already.
    ///
    /// It leaves the title alone: the page has no address yet, and the window was made with the right one.
    pub fn new(
        window: Rc<dyn PopupWindow>,
        opened_url: String,
        pane: Rc<dyn PopupPane>,
        marks: Rc<RendererClassification>,
    ) -> Option<Self> {
        if window.is_destroyed() {
            return None;
        }
        pane.popup_opened(&window);
        marks.mark_browser_guest(window.web_contents_id());
        Some(Self {
            window,
            opened_url,
            pane,
            marks,
            has_prompted: Cell::new(false),
        })
    }

    fn show_whose_page_it_is(&self) {
        if !self.window.is_destroyed() {
            self.window
                .set_title(&popup_window_title_for_url(&self.window.url()));
        }
    }

    /// `page-title-updated`. The page's own title never shows, so the caller refuses it.
    pub fn title_updated(&self) {
        self.show_whose_page_it_is();
    }

    /// `did-navigate`
    pub fn navigated(&self) {
        self.show_whose_page_it_is();
        if self.has_prompted.get() || self.window.is_destroyed() {
            return;
        }
        if let Some(refusal) = detect_embedded_sign_in_refusal(&self.window.url(), &self.opened_url)
        {
            self.has_prompted.set(true);
            self.pane.show_sign_in_refusal(&self.window, refusal);
        }
    }

    /// `did-navigate-in-page`
    pub fn navigated_in_page(&self) {
        self.show_whose_page_it_is();
    }

    /// `will-navigate`: whether the page may go there.
    #[must_use]
    pub fn may_navigate(&self, url: &str) -> bool {
        let is_allowed = is_allowed_external_url(url, &EMBEDDED_BROWSER_SCHEMES);
        if !is_allowed {
            tracing::warn!("[WINDOW_OPEN] Blocked popup navigation to disallowed URL: {url}");
        }
        is_allowed
    }

    /// `zoom-changed`: Ctrl and the wheel. The browser engine only asks.
    pub fn wheel_zoomed(&self, direction: ZoomDirection) {
        self.window
            .set_zoom_factor(wheel_zoom_target(self.window.zoom_factor(), direction));
    }

    /// `before-input-event`: whether the key was one of the popup's own, so the page does not get it.
    #[must_use]
    pub fn takes_key(&self, key: &PopupKey) -> bool {
        let Some(shortcut) = popup_shortcut_for_input(key) else {
            return false;
        };
        let step = |direction| step_zoom(self.window.zoom_factor(), direction);
        match shortcut {
            PopupShortcut::Reload => self.window.reload(),
            PopupShortcut::ZoomIn => self.window.set_zoom_factor(step(ZoomDirection::In)),
            PopupShortcut::ZoomOut => self.window.set_zoom_factor(step(ZoomDirection::Out)),
            PopupShortcut::ZoomReset => self.window.set_zoom_factor(1.0),
        }
        true
    }

    /// The page of the popup asks for a window itself, as one site that signs in with the next does.
    #[must_use]
    pub fn window_open(&self, details: &WindowOpenDetails) -> WindowOpenAnswer {
        WindowOpenAnswer::for_pane(details, &*self.pane)
    }

    /// `did-create-window`: the window it asked for, under the same rules.
    pub fn created_window(&self, window: Rc<dyn PopupWindow>, opened_url: String) -> Option<Self> {
        Self::new(window, opened_url, self.pane.clone(), self.marks.clone())
    }
}

#[cfg(test)]
impl PopupKey {
    pub(super) fn from_recording(input: &serde_json::Value) -> Self {
        let is = |name: &str| input[name].as_bool().unwrap_or_default();
        Self {
            is_key_down: input["type"] == "keyDown",
            key: input["key"].as_str().unwrap().to_owned(),
            control: is("control"),
            meta: is("meta"),
            alt: is("alt"),
            is_composing: is("isComposing"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::open_policy::PopupParent;
    use super::*;
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::Number;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    type Log = Rc<RefCell<Vec<Value>>>;

    struct FakePopup {
        id: u32,
        url: RefCell<String>,
        zoom: Cell<f64>,
        destroyed: Cell<bool>,
        log: Log,
    }

    impl FakePopup {
        fn new(id: u32, log: &Log) -> Rc<Self> {
            Rc::new(Self {
                id,
                url: RefCell::default(),
                zoom: Cell::new(1.0),
                destroyed: Cell::new(false),
                log: log.clone(),
            })
        }
    }

    impl PopupWindow for FakePopup {
        fn is_destroyed(&self) -> bool {
            self.destroyed.get()
        }

        fn web_contents_id(&self) -> u32 {
            self.id
        }

        fn url(&self) -> String {
            self.url.borrow().clone()
        }

        fn set_title(&self, title: &str) {
            self.log.borrow_mut().push(json!(["title", self.id, title]));
        }

        fn zoom_factor(&self) -> f64 {
            self.zoom.get()
        }

        fn set_zoom_factor(&self, factor: f64) {
            self.zoom.set(factor);
            self.log
                .borrow_mut()
                .push(json!(["zoom", self.id, Number::new(factor)]));
        }

        fn reload(&self) {
            self.log.borrow_mut().push(json!(["reload", self.id]));
        }
    }

    struct Pane(Log);

    impl PaneOpenPolicy for Pane {
        fn parent_window(&self) -> Option<PopupParent> {
            None
        }

        fn has_popup_budget(&self) -> bool {
            true
        }

        fn is_agent_driving(&self) -> bool {
            false
        }

        fn popup_granted(&self) {
            self.0.borrow_mut().push(json!(["granted"]));
        }
    }

    impl PopupPane for Pane {
        fn popup_opened(&self, popup: &Rc<dyn PopupWindow>) {
            self.0
                .borrow_mut()
                .push(json!(["opened", popup.web_contents_id()]));
        }

        fn show_sign_in_refusal(
            &self,
            popup: &Rc<dyn PopupWindow>,
            refusal: EmbeddedSignInRefusal,
        ) {
            let entry = json!(["refused", popup.web_contents_id(), refusal]);
            self.0.borrow_mut().push(entry);
        }
    }

    #[test]
    fn a_popup_behaves_as_in_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "popup-story") {
            let log = Log::default();
            let marks = Rc::new(RendererClassification::default());
            let windows = [FakePopup::new(1, &log), FakePopup::new(2, &log)];
            let opened_url: String = case.argument(0);
            let mut popups = vec![HardenedPopup::new(
                windows[0].clone(),
                opened_url,
                Rc::new(Pane(log.clone())),
                marks.clone(),
            )];
            for (action, value) in case.argument::<Vec<(String, Value)>>(1) {
                let last = popups.len() - 1;
                let popup = popups[last].as_ref().unwrap();
                let window = &windows[last];
                let text = value.as_str().unwrap_or_default();
                match action.as_str() {
                    "go" => window.url.replace(text.to_owned()),
                    "destroy" => {
                        window.destroyed.set(true);
                        continue;
                    }
                    "title" => {
                        popup.title_updated();
                        log.borrow_mut().push(json!(["prevented"]));
                        continue;
                    }
                    "navigate" => {
                        popup.navigated();
                        continue;
                    }
                    "navigate in page" => {
                        popup.navigated_in_page();
                        continue;
                    }
                    "will navigate" => {
                        if !popup.may_navigate(text) {
                            log.borrow_mut().push(json!(["prevented"]));
                        }
                        continue;
                    }
                    "wheel" => {
                        popup.wheel_zoomed(if text == "in" {
                            ZoomDirection::In
                        } else {
                            ZoomDirection::Out
                        });
                        continue;
                    }
                    "key" => {
                        let before = log.borrow().len();
                        if popup.takes_key(&PopupKey::from_recording(&value)) {
                            // The original refuses the key first and acts then.
                            log.borrow_mut().insert(before, json!(["prevented"]));
                        }
                        continue;
                    }
                    "open" => {
                        let details = WindowOpenDetails {
                            url: text.to_owned(),
                            features: String::new(),
                            disposition: "new-window".to_owned(),
                        };
                        let is_allowed = popup.window_open(&details) != WindowOpenAnswer::Deny;
                        log.borrow_mut().push(json!(["may open", is_allowed]));
                        continue;
                    }
                    "child" => {
                        let child = popup.created_window(windows[1].clone(), text.to_owned());
                        popups.push(child);
                        continue;
                    }
                    other => panic!("the recording has a step {other}"),
                };
            }
            let marked: Vec<bool> = [1, 2]
                .into_iter()
                .map(|id| marks.renderer_name(Some(id), None).is_some())
                .collect();
            let log = log.borrow().clone();
            case.assert_returns(&json!({ "log": log, "marked": marked }));
        }
    }

    #[test]
    fn a_window_that_is_gone_is_left_alone() {
        let log = Log::default();
        let marks = Rc::new(RendererClassification::default());
        let window = FakePopup::new(1, &log);
        window.destroyed.set(true);
        let popup = HardenedPopup::new(
            window,
            String::new(),
            Rc::new(Pane(log.clone())),
            marks.clone(),
        );
        assert!(popup.is_none());
        assert!(log.borrow().is_empty());
        assert!(marks.renderer_name(Some(1), None).is_none());
    }
}

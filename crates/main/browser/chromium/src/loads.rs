//! Turns what Chromium says about loading into the events a pane tells: each navigation starts, commits and
//! finishes once. No Chromium here, so it can be tested.

use kangentic_browser_pane::{NavigationError, PaneEvent};

/// The page Chromium shows when one cannot load.
const ERROR_PAGE: &str = "chrome-error://chromewebdata/";

/// The navigations of one page's main frame.
#[derive(Debug, Default)]
pub(crate) struct Loads {
    /// Asked for and not committed, the oldest first.
    waiting: Vec<String>,
    /// The app said no to these, and Chromium has not reported their end yet.
    refused: Vec<String>,
    /// The page that is still loading its parts.
    committed: Option<String>,
    /// Chromium reports the address of a page that committed too, right after it says that it started.
    is_new_page: bool,
    has_page: bool,
}

impl Loads {
    pub(crate) fn start(&mut self, url: &str, is_redirect: bool) -> PaneEvent {
        if is_redirect {
            self.waiting.pop();
        }
        self.waiting.push(url.to_owned());
        PaneEvent::NavigationStarted {
            url: url.to_owned(),
        }
    }

    pub(crate) fn refuse(&mut self, url: &str, is_redirect: bool) {
        if is_redirect {
            self.waiting.pop();
        }
        self.refused.push(url.to_owned());
    }

    pub(crate) fn commit(&mut self, url: &str) -> PaneEvent {
        // Chromium runs one navigation of a frame at a time, so the ones before this are over.
        self.waiting.clear();
        self.committed = Some(url.to_owned());
        self.is_new_page = true;
        self.has_page = true;
        PaneEvent::NavigationCommitted {
            url: url.to_owned(),
            is_error_page: false,
        }
    }

    /// Whether any page was there yet, Chromium's own one for an error included.
    pub(crate) const fn has_page(&self) -> bool {
        self.has_page
    }

    /// The address changed. Only without a new page is that news.
    pub(crate) fn address(&mut self, url: &str) -> Option<PaneEvent> {
        let is_new_page = std::mem::take(&mut self.is_new_page);
        (!is_new_page).then(|| PaneEvent::AddressChanged {
            url: url.to_owned(),
        })
    }

    /// The page and its parts are loaded.
    pub(crate) fn end(&mut self) -> Option<PaneEvent> {
        self.committed.take().map(|url| self.finished(url, None))
    }

    pub(crate) fn fail(&mut self, url: &str, error: NavigationError) -> Vec<PaneEvent> {
        if url == ERROR_PAGE {
            // Another page took its place. The navigation that led to it has ended already.
            return Vec::new();
        }
        let known = |list: &mut Vec<String>| {
            let at = list.iter().position(|waiting| waiting == url);
            at.map(|at| list.remove(at)).is_some()
        };
        let is_refused = known(&mut self.refused);
        if !is_refused
            && !known(&mut self.waiting)
            && self.committed.take_if(|page| *page == url).is_none()
        {
            // An address the app never heard of, such as one Chromium wrote in another way.
            if self.waiting.is_empty() {
                self.committed = None;
            } else {
                self.waiting.remove(0);
            }
        }
        let mut events = Vec::new();
        if error != NavigationError::Canceled {
            // Chromium shows a page of its own for this, and says no more about it.
            self.committed = None;
            self.has_page = true;
            events.push(PaneEvent::NavigationCommitted {
                url: url.to_owned(),
                is_error_page: true,
            });
        }
        events.push(self.finished(url.to_owned(), Some(error)));
        events
    }

    /// Nothing loads any more. What did not say how it ended was stopped.
    pub(crate) fn idle(&mut self) -> Option<PaneEvent> {
        self.refused.clear();
        let url = self.waiting.pop().or_else(|| self.committed.take())?;
        self.waiting.clear();
        self.committed = None;
        Some(self.finished(url, Some(NavigationError::Canceled)))
    }

    /// The page's process ended.
    pub(crate) fn crash(&mut self) {
        *self = Self {
            has_page: self.has_page,
            ..Self::default()
        };
    }

    fn finished(&self, url: String, error: Option<NavigationError>) -> PaneEvent {
        PaneEvent::NavigationFinished {
            url,
            error,
            // A click that turned out to be a download leaves the page around it loading.
            still_loading: !self.waiting.is_empty() || self.committed.is_some(),
        }
    }
}

/// The nearest name for one of Chromium's error numbers (`net_error_list.h`).
pub(crate) fn navigation_error(code: i32) -> NavigationError {
    match code {
        -3 => NavigationError::Canceled,
        -105 | -137 => NavigationError::HostNotFound,
        -102 | -104 | -108 | -109 | -115 | -312 => NavigationError::CannotConnect,
        -15 | -21 | -100 | -101 | -103 | -106 | -324 => NavigationError::ConnectionLost,
        -7 | -118 => NavigationError::TimedOut,
        -299..=-200 | -110 | -117 => NavigationError::BadCertificate,
        -338 => NavigationError::SignInRequired,
        _ => NavigationError::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(url: &str, error: Option<NavigationError>, still_loading: bool) -> PaneEvent {
        PaneEvent::NavigationFinished {
            url: url.into(),
            error,
            still_loading,
        }
    }

    #[test]
    fn a_page_starts_commits_and_finishes_once() {
        let mut loads = Loads::default();
        assert_eq!(
            loads.start("a", false),
            PaneEvent::NavigationStarted { url: "a".into() }
        );
        loads.commit("a");
        assert_eq!(loads.address("a"), None);
        assert_eq!(loads.end(), Some(finished("a", None, false)));
        assert_eq!(loads.end(), None);
        assert_eq!(loads.idle(), None);
        assert_eq!(
            loads.address("a#b"),
            Some(PaneEvent::AddressChanged { url: "a#b".into() })
        );
    }

    #[test]
    fn a_navigation_that_lost_leaves_the_newer_one_loading() {
        let mut loads = Loads::default();
        loads.start("slow", false);
        loads.start("new", false);
        assert_eq!(
            loads.fail("slow", NavigationError::Canceled),
            [finished("slow", Some(NavigationError::Canceled), true)]
        );
        loads.commit("new");
        assert_eq!(loads.end(), Some(finished("new", None, false)));
    }

    #[test]
    fn a_page_goes_on_loading_when_a_click_on_it_leads_nowhere() {
        let mut loads = Loads::default();
        loads.start("page", false);
        loads.commit("page");
        loads.start("file", false);
        assert_eq!(
            loads.fail("file", NavigationError::Canceled),
            [finished("file", Some(NavigationError::Canceled), true)]
        );
        assert_eq!(loads.end(), Some(finished("page", None, false)));
    }

    #[test]
    fn a_page_that_is_replaced_ends_before_the_next_one_is_there() {
        // The order Chromium reports it in, as `half_a_page` of `chromium_pane_check` sees.
        let mut loads = Loads::default();
        loads.start("half", false);
        loads.commit("half");
        loads.start("new", false);
        assert_eq!(
            loads.fail("half", NavigationError::Canceled),
            [finished("half", Some(NavigationError::Canceled), true)]
        );
        loads.commit("new");
        assert_eq!(loads.end(), Some(finished("new", None, false)));
    }

    #[test]
    fn a_redirect_is_the_same_navigation_and_a_refused_one_ends_it() {
        let mut loads = Loads::default();
        loads.start("a", false);
        loads.refuse("someapp://b", true);
        assert_eq!(
            loads.fail("someapp://b", NavigationError::Canceled),
            [finished(
                "someapp://b",
                Some(NavigationError::Canceled),
                false
            )]
        );
    }

    #[test]
    fn a_page_that_cannot_load_commits_the_browsers_own_page() {
        let mut loads = Loads::default();
        loads.start("a", false);
        assert_eq!(
            loads.fail("a", NavigationError::CannotConnect),
            [
                PaneEvent::NavigationCommitted {
                    url: "a".into(),
                    is_error_page: true
                },
                finished("a", Some(NavigationError::CannotConnect), false)
            ]
        );
        assert_eq!(loads.end(), None);
    }

    #[test]
    fn an_error_page_that_is_replaced_ends_nothing_the_app_asked_for() {
        let mut loads = Loads::default();
        loads.start("a", false);
        loads.fail("a", NavigationError::CannotConnect);
        loads.start("b", false);
        assert_eq!(loads.fail(ERROR_PAGE, NavigationError::Canceled), []);
        loads.commit("b");
        assert_eq!(loads.end(), Some(finished("b", None, false)));
    }

    #[test]
    fn what_never_said_how_it_ended_was_stopped() {
        let mut loads = Loads::default();
        loads.start("a", false);
        assert_eq!(
            loads.idle(),
            Some(finished("a", Some(NavigationError::Canceled), false))
        );
        loads.start("b", false);
        loads.commit("b");
        assert_eq!(
            loads.idle(),
            Some(finished("b", Some(NavigationError::Canceled), false))
        );
        assert_eq!(loads.idle(), None);
    }

    #[test]
    fn error_numbers_get_the_nearest_name() {
        for (code, name) in [
            (-3, NavigationError::Canceled),
            (-105, NavigationError::HostNotFound),
            (-102, NavigationError::CannotConnect),
            (-101, NavigationError::ConnectionLost),
            (-118, NavigationError::TimedOut),
            (-202, NavigationError::BadCertificate),
            (-2, NavigationError::Other),
        ] {
            assert_eq!(navigation_error(code), name, "{code}");
        }
    }

    #[test]
    fn a_page_that_crashed_ends_nothing_it_was_loading() {
        let mut loads = Loads::default();
        loads.start("http://a/", false);
        assert!(!loads.has_page());
        loads.commit("http://a/");
        assert!(loads.has_page());
        loads.crash();
        assert_eq!((loads.end(), loads.idle()), (None, None));
    }

    #[test]
    fn a_redirect_takes_the_place_of_the_address_that_led_to_it() {
        let mut loads = Loads::default();
        loads.start("a", false);
        loads.start("b", true);
        assert_eq!(
            loads.fail("b", NavigationError::Canceled),
            [finished("b", Some(NavigationError::Canceled), false)]
        );
    }

    /// Chromium can write an address another way than it was asked for.
    #[test]
    fn an_end_at_an_address_nobody_asked_for_leaves_no_load_open() {
        let mut loads = Loads::default();
        loads.start("asked", false);
        assert_eq!(
            loads.fail("written", NavigationError::Canceled),
            [finished("written", Some(NavigationError::Canceled), false)]
        );
        loads.commit("page");
        assert_eq!(
            loads.fail("other", NavigationError::Canceled),
            [finished("other", Some(NavigationError::Canceled), false)]
        );
        assert_eq!(loads.end(), None);
    }

    #[test]
    fn a_server_that_wants_a_name_and_password_is_named_so() {
        assert_eq!(navigation_error(-338), NavigationError::SignInRequired);
    }
}

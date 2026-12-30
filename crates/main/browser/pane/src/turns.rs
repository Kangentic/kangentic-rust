//! Who has to wait for whom when calls overlap: a pane being made, a profile being deleted, and a browser
//! that is ending. No WebView2 here, so it can be tested.
//!
//! Nothing stays borrowed while work runs or is dropped, because both can come back here.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::ProfileName;

pub(crate) type Work = Box<dyn FnOnce()>;

/// One profile of one pane system.
pub(crate) type ProfileKey = (u64, ProfileName);

/// The profiles being deleted, and the panes being made.
#[derive(Default)]
pub(crate) struct ProfileTurns {
    /// What waits until the delete of a profile is done.
    held: RefCell<HashMap<ProfileKey, Vec<Work>>>,
    making: RefCell<HashMap<u64, ProfileKey>>,
}

impl ProfileTurns {
    /// Run `work` now, or once the delete that holds the profile is done.
    pub(crate) fn when_free(&self, key: &ProfileKey, work: Work) {
        if let Some(waiting) = self.held.borrow_mut().get_mut(key) {
            waiting.push(work);
            return;
        }
        work();
    }

    pub(crate) fn hold(&self, key: ProfileKey) {
        self.held.borrow_mut().entry(key).or_default();
    }

    /// The delete is done. What waited runs in its order, and another delete among it holds up the rest.
    pub(crate) fn release(&self, key: &ProfileKey) {
        let waiting = self.held.borrow_mut().remove(key);
        for work in waiting.unwrap_or_default() {
            self.when_free(key, work);
        }
    }

    pub(crate) fn start_making(&self, pane: u64, key: ProfileKey) {
        self.making.borrow_mut().insert(pane, key);
    }

    /// Whether nothing closed the pane while it was being made.
    pub(crate) fn is_wanted(&self, pane: u64) -> bool {
        self.making.borrow().contains_key(&pane)
    }

    #[cfg(windows)]
    pub(crate) fn end_making(&self, pane: u64) {
        self.making.borrow_mut().remove(&pane);
    }

    /// Close the panes of a profile that are still being made.
    pub(crate) fn close_making(&self, key: &ProfileKey) {
        self.making.borrow_mut().retain(|_, of| of != key);
    }

    /// Close every pane of a system that is still being made, and drop all that waits. A delete under way
    /// goes on.
    pub(crate) fn shut_down(&self, system: u64) {
        self.making.borrow_mut().retain(|_, (of, _)| *of != system);
        let dropped: Vec<Work> = self
            .held
            .borrow_mut()
            .iter_mut()
            .filter(|((of, _), _)| *of == system)
            .flat_map(|(_, waiting)| std::mem::take(waiting))
            .collect();
        drop(dropped);
    }
}

/// Something that keeps a browser running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum BrowserUse {
    /// A page being made, by an id of its own. Its process is not known yet.
    Making(u64),
    /// A browser process, by its process id.
    Process(u32),
}

struct Ending {
    system: u64,
    uses: HashSet<BrowserUse>,
    /// Only the pages being made are waited for, and the browser lives on.
    is_of_pages: bool,
    then: Work,
}

/// What uses the browsers now, and who waits for that to end. `Browser` is kept as long as its use.
pub(crate) struct BrowserUses<Browser> {
    uses: RefCell<HashMap<BrowserUse, (u64, Browser)>>,
    ending: RefCell<Vec<Ending>>,
}

impl<Browser> Default for BrowserUses<Browser> {
    fn default() -> Self {
        Self {
            uses: RefCell::default(),
            ending: RefCell::default(),
        }
    }
}

impl<Browser> BrowserUses<Browser> {
    pub(crate) fn start(&self, new: BrowserUse, system: u64, browser: Browser) {
        let before = self.uses.borrow_mut().insert(new, (system, browser));
        drop(before);
    }

    /// The page that was being made runs in this process. Whoever waits for the page now waits for that.
    pub(crate) fn made(
        &self,
        making: BrowserUse,
        process: BrowserUse,
        system: u64,
        browser: Browser,
    ) {
        self.start(process, system, browser);
        for ending in self.ending.borrow_mut().iter_mut() {
            if !ending.is_of_pages && ending.uses.contains(&making) {
                ending.uses.insert(process);
            }
        }
    }

    pub(crate) fn end(&self, ended: BrowserUse) {
        let before = self.uses.borrow_mut().remove(&ended);
        drop(before);
        let ready: Vec<_> = self
            .ending
            .borrow_mut()
            .extract_if(.., |ending| {
                ending.uses.remove(&ended) && ending.uses.is_empty()
            })
            .collect();
        for ending in ready {
            (ending.then)();
        }
    }

    pub(crate) fn has_any(&self, system: u64) -> bool {
        self.uses.borrow().values().any(|(of, _)| *of == system)
    }

    /// Run `work` when everything that uses the browser of `system` now has ended. What starts later does
    /// not count.
    pub(crate) fn after_end(&self, system: u64, work: Work) {
        self.after(system, false, work);
    }

    /// Run `work` when no page of `system` that is being made now is still on its way.
    pub(crate) fn after_making(&self, system: u64, work: Work) {
        self.after(system, true, work);
    }

    fn after(&self, system: u64, is_of_pages: bool, work: Work) {
        let uses: HashSet<_> = self
            .uses
            .borrow()
            .iter()
            .filter(|(_, (of, _))| *of == system)
            .map(|(running, _)| *running)
            .filter(|running| !is_of_pages || matches!(running, BrowserUse::Making(_)))
            .collect();
        if uses.is_empty() {
            work();
        } else {
            self.ending.borrow_mut().push(Ending {
                system,
                uses,
                is_of_pages,
                then: work,
            });
        }
    }

    /// Run `work`, which starts a browser of `system`, after an end somebody waits for. A browser that is
    /// still ending takes a new page in and lives on, and that end would not come.
    pub(crate) fn before_start(&self, system: u64, work: Work) {
        let ending = self.ending.borrow();
        let is_ending = ending
            .iter()
            .any(|ending| ending.system == system && !ending.is_of_pages);
        drop(ending);
        if is_ending {
            self.after_end(system, work);
        } else {
            work();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Log(Rc<RefCell<Vec<&'static str>>>);

    impl Log {
        fn work(&self, name: &'static str) -> Work {
            let log = self.clone();
            Box::new(move || log.0.borrow_mut().push(name))
        }

        fn read(&self) -> Vec<&'static str> {
            self.0.borrow().clone()
        }
    }

    fn key(system: u64) -> ProfileKey {
        (system, ProfileName::from_jar("kng-one").unwrap())
    }

    #[test]
    fn work_on_a_profile_waits_for_its_delete_in_order() {
        let (turns, log) = (Rc::new(ProfileTurns::default()), Log::default());
        turns.when_free(&key(1), log.work("before"));
        turns.hold(key(1));
        turns.when_free(&key(1), log.work("create"));
        turns.when_free(&key(2), log.work("another system"));
        let (again, second_delete) = (Rc::clone(&turns), log.work("second delete"));
        turns.when_free(
            &key(1),
            Box::new(move || {
                again.hold(key(1));
                second_delete();
            }),
        );
        turns.when_free(&key(1), log.work("last"));
        assert_eq!(log.read(), ["before", "another system"]);
        turns.release(&key(1));
        assert_eq!(log.read()[2..], ["create", "second delete"]);
        turns.release(&key(1));
        assert_eq!(log.read()[4..], ["last"]);
    }

    #[test]
    fn a_delete_or_a_shut_down_closes_the_panes_being_made() {
        let (turns, log) = (ProfileTurns::default(), Log::default());
        turns.start_making(1, key(1));
        turns.start_making(2, key(2));
        turns.close_making(&key(1));
        assert!(!turns.is_wanted(1) && turns.is_wanted(2));
        turns.hold(key(2));
        turns.when_free(&key(2), log.work("waited"));
        turns.shut_down(2);
        assert!(!turns.is_wanted(2));
        turns.when_free(&key(2), log.work("after"));
        assert!(log.read().is_empty(), "the profile is still held");
        turns.release(&key(2));
        assert_eq!(log.read(), ["after"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_pane_that_is_made_is_no_longer_waited_for() {
        let turns = ProfileTurns::default();
        turns.start_making(1, key(1));
        turns.start_making(2, key(1));
        turns.end_making(1);
        assert!(!turns.is_wanted(1) && turns.is_wanted(2));
    }

    #[test]
    fn an_end_waits_for_what_ran_then_and_not_for_what_came_later() {
        let (uses, log) = (BrowserUses::default(), Log::default());
        uses.after_end(1, log.work("nothing ran"));
        uses.start(BrowserUse::Making(7), 1, ());
        uses.start(BrowserUse::Process(100), 1, ());
        uses.start(BrowserUse::Process(200), 2, ());
        uses.after_end(1, log.work("ended"));
        uses.start(BrowserUse::Process(300), 1, ());
        uses.end(BrowserUse::Process(100));
        uses.made(BrowserUse::Making(7), BrowserUse::Process(400), 1, ());
        uses.end(BrowserUse::Making(7));
        assert_eq!(log.read(), ["nothing ran"]);
        uses.end(BrowserUse::Process(400));
        assert_eq!(log.read(), ["nothing ran", "ended"]);
        assert!(uses.has_any(1));
        uses.end(BrowserUse::Process(300));
        assert!(!uses.has_any(1) && uses.has_any(2));
    }

    #[test]
    fn a_browser_that_lives_on_is_waited_for_no_longer_than_its_new_pages() {
        let (uses, log) = (BrowserUses::default(), Log::default());
        uses.start(BrowserUse::Process(100), 1, ());
        uses.after_making(1, log.work("nothing on its way"));
        uses.start(BrowserUse::Making(7), 1, ());
        uses.after_making(1, log.work("made"));
        uses.before_start(1, log.work("start"));
        assert_eq!(log.read(), ["nothing on its way", "start"]);
        uses.made(BrowserUse::Making(7), BrowserUse::Process(100), 1, ());
        uses.end(BrowserUse::Making(7));
        assert_eq!(log.read()[2..], ["made"]);
        assert!(uses.has_any(1));
    }

    #[test]
    fn a_start_waits_for_an_end_somebody_waits_for() {
        let (uses, log) = (BrowserUses::default(), Log::default());
        uses.start(BrowserUse::Process(100), 1, ());
        uses.before_start(1, log.work("nobody waits"));
        uses.after_end(1, log.work("ended"));
        uses.before_start(2, log.work("another system"));
        uses.before_start(1, log.work("start"));
        assert_eq!(log.read(), ["nobody waits", "another system"]);
        uses.end(BrowserUse::Process(100));
        assert_eq!(log.read()[2..], ["ended", "start"]);
    }
}

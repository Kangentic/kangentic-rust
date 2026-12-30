//! Counts what a case looked at. `scripts/port-spec/same-tests.mjs` holds the numbers against those of the file in TypeScript that a
//! file here takes the place of. A case that looks at less can still pass, and still fail on each broken page.
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

thread_local! {
    static COUNTED: RefCell<BTreeMap<String, u32>> = const { RefCell::new(BTreeMap::new()) };
    static IS_QUIET: Cell<bool> = const { Cell::new(false) };
}

/// One more of this kind. The kinds are those of `countedIn` in `scripts/port-spec/reporter.mjs`.
pub fn count(kind: &str) {
    if !IS_QUIET.get() {
        COUNTED.with_borrow_mut(|counted| *counted.entry(kind.to_owned()).or_default() += 1);
    }
}

/// One more claim about a value. An `assert!` does not say which of Playwright's it stands for, so all of them are one kind.
pub fn count_value() {
    count("value");
}

/// Counts nothing while `part` runs, because nobody knows how often it looks: a poll reads until it is right, and what the cases
/// share is made by whichever comes first.
pub fn uncounted<T>(part: impl FnOnce() -> T) -> T {
    /// Counts again also when the part fails.
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            IS_QUIET.set(self.0);
        }
    }
    let _before = Before(IS_QUIET.replace(true));
    part()
}

/// What was counted since the last time.
pub fn take_counted() -> BTreeMap<String, u32> {
    COUNTED.take()
}

/// The value that has to be there. It stands for `expect(value).not.toBeNull()`.
#[track_caller]
pub fn present<T>(value: Option<T>, what: &str) -> T {
    count_value();
    value.unwrap_or_else(|| panic!("there is no {what}"))
}

// The files of tests come after this one in `main.rs`, so each claim in them is one of these.
macro_rules! assert {
    ($($claim:tt)*) => {{
        $crate::counted::count_value();
        ::std::assert!($($claim)*)
    }};
}

macro_rules! assert_eq {
    ($($claim:tt)*) => {{
        $crate::counted::count_value();
        ::std::assert_eq!($($claim)*)
    }};
}

macro_rules! assert_ne {
    ($($claim:tt)*) => {{
        $crate::counted::count_value();
        ::std::assert_ne!($($claim)*)
    }};
}

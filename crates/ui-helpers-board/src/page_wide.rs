//! State a whole page shares, which is a module's own variable in the original.

/// Gives a type `page()`, the one value every screen of this page shares. The main window and each window
/// popped out of it are pages of their own, and share nothing.
///
/// The type keeps its state behind `&self`. It has to let go of a `RefCell` before it calls anyone, because
/// the one it calls may come straight back.
macro_rules! page_wide {
    ($state:ty) => {
        impl $state {
            /// The one of this page.
            #[must_use]
            pub fn page() -> ::std::rc::Rc<Self> {
                thread_local! {
                    static PAGE: ::std::rc::Rc<$state> = ::std::rc::Rc::default();
                }
                PAGE.with(::std::rc::Rc::clone)
            }
        }
    };
}
pub(crate) use page_wide;

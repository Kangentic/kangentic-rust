//! The icon picker when its icons do not load. The words are those that `tests/ui/column-icon-catalog.spec.ts` and
//! `tests/ui/renderer-failure-reports.spec.ts` expect of the original.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::FutureExt as _;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_dialogs::icon_picker_dialog::IconPickerDialog;

type Reports = Rc<RefCell<Vec<(&'static str, &'static str)>>>;

/// An app whose icons fail to load, which is what `Outside` does by itself.
struct NoIcons(Reports);

impl Outside for NoIcons {
    fn report_renderer_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.0.borrow_mut().push((area, operation));
    }
}

#[test]
fn a_picker_whose_icons_do_not_load_says_so() {
    let reports = Reports::default();
    let mut page = VirtualDom::new(|| {
        let reports = use_context::<Reports>();
        use_outside_provider(|| Rc::new(NoIcons(reports)));
        rsx! {
            IconPickerDialog { onclose: |()| {}, onselect: |_| {}, selected_icon: None::<String> }
        }
    });
    page.insert_any_root_context(Box::new(Rc::clone(&reports)));
    page.rebuild_in_place();
    let first = dioxus_ssr::render(&page);
    assert!(first.contains("icon-picker-loading"), "{first}");
    assert!(!first.contains("icon-picker-failed"), "{first}");

    // Until nothing is left to do: the effects, the load, and what it changes.
    while page.wait_for_work().now_or_never().is_some() {
        page.render_immediate(&mut NoOpMutations);
    }
    let last = dioxus_ssr::render(&page);
    assert!(
        last.contains("Icons failed to load. Restart Kangentic to try again."),
        "{last}"
    );
    assert!(!last.contains("icon-picker-loading"), "{last}");
    assert!(!last.contains("No icons match"), "{last}");
    assert_eq!(*reports.borrow(), [("icon_picker", "catalog_load")]);
}

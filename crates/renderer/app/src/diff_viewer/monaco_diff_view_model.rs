//! Who ends the comparison that a diff viewer shows.
//!
//! A viewer compares its two texts in the background, in its view model. A comparison that outlives its texts
//! fails with an error nobody caught, so whoever takes a view model out of a viewer ends it, and one that is
//! still in when the viewer goes ends with it.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_ui_stores_board::Subscription;

/// A comparison that its owner holds. To end it is all an owner does with it. Ending it twice does nothing.
pub trait DisposableViewModel {
    fn dispose(&self);
}

/// Names the two texts that a viewer shows. Another pair has another number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPair(pub usize);

/// What is in a viewer: the comparison, and the texts it compares.
#[derive(Clone)]
pub struct AttachedViewModel {
    pub view_model: Rc<dyn DisposableViewModel>,
    pub texts: TextPair,
}

/// A diff viewer, as far as the end of its comparison goes.
pub trait DiffEditor {
    fn attached(&self) -> Option<AttachedViewModel>;
    /// `getModel`
    fn texts(&self) -> Option<TextPair>;
    /// `onDidChangeModel`. Other texts are in, or none.
    fn on_did_change_model(&self, run: Box<dyn Fn()>) -> Subscription;
    /// `getModifiedEditor().onDidDispose`
    fn on_did_dispose(&self, run: Box<dyn FnOnce()>);
}

/// The comparison of the texts that the viewer shows now. `None` when it shows none, and when the comparison is
/// one of other texts.
#[must_use]
pub fn read_attached_view_model(editor: &dyn DiffEditor) -> Option<Rc<dyn DisposableViewModel>> {
    let attached = editor.attached()?;
    (editor.texts() == Some(attached.texts)).then_some(attached.view_model)
}

/// Ends the comparison that was in the viewer last when the viewer itself ends.
///
/// The last one, because by then the texts are gone and none is in. One that its owner has ended may be ended
/// again here.
pub fn dispose_view_model_with_editor(editor: &Rc<dyn DiffEditor>) {
    let last_attached = Rc::new(RefCell::new(None));
    let subscription = editor.on_did_change_model(Box::new({
        let (editor, last_attached) = (Rc::downgrade(editor), Rc::clone(&last_attached));
        move || {
            let editor = editor.upgrade();
            if let Some(view_model) = editor.and_then(|editor| read_attached_view_model(&*editor)) {
                last_attached.replace(Some(view_model));
            }
        }
    }));
    editor.on_did_dispose(Box::new(move || {
        drop(subscription);
        if let Some(view_model) = last_attached.take() {
            view_model.dispose();
        }
    }));
}

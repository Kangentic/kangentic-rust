use dioxus::core::Runtime;

/// Draws every component again, with its state kept. For something they all show and none of them reads
/// from a signal: call it after `kangentic_i18n::set_language`.
pub fn redraw_everything() {
    if let Some(runtime) = Runtime::try_current() {
        runtime.force_all_dirty();
    }
}

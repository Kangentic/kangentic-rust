//! `src/shared/artifacts/harness-marker.ts`.

/// The attribute on a style element that the web demo or a screenshot run adds to a page. A captured design
/// kit leaves such a style out, because it is not the app's own.
pub const HARNESS_STYLE_ATTRIBUTE: &str = "data-kangentic-harness";

#[cfg(test)]
mod tests {
    #[test]
    fn is_the_same_name() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "harness-style-attribute")
        {
            case.assert_returns(&super::HARNESS_STYLE_ATTRIBUTE);
        }
    }
}

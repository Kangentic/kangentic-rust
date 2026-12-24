use super::*;

#[test]
fn puts_every_column_on_the_cheap_model_as_the_original_does() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "cheap-overrides") {
        // A board that cannot be read leaves no file either.
        let overrides = cheap_overrides(&case.argument::<String>(0)).unwrap_or_default();
        case.assert_returns(&overrides);
    }
}

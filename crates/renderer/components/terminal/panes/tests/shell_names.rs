//! The name of a shell and the short name of a branch.

use kangentic_port_fixtures::load;
use kangentic_ui_terminal::shell_display_name::shell_display_name;
use kangentic_ui_terminal::slugify::slugify;

#[test]
fn names_shells_and_branches() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "shell-display-name") {
        let (path, platform): (Option<String>, String) = (case.argument(0), case.argument(2));
        case.assert_returns(&shell_display_name(
            path.as_deref(),
            case.argument(1),
            &platform,
        ));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "slugify") {
        case.assert_returns(&slugify(&case.argument::<String>(0)));
    }
}

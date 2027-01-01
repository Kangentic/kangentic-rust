use kangentic_ui_utils_board::input::description_mentions::*;

use crate::check;

#[test]
fn description_mentions() {
    check("detect-description-mention-trigger", |case| {
        detect_description_mention_trigger(
            &case.argument::<String>(0),
            case.argument(1),
            case.argument(2),
        )
    });
    check("replace-description-range", |case| {
        replace_description_range(
            &case.argument::<String>(0),
            case.argument(1),
            case.argument(2),
            &case.argument::<String>(3),
        )
    });
    check("extend-mention-range", |case| {
        extend_description_mention_range_for_trailing_space(
            &case.argument::<String>(0),
            case.argument(1),
            &case.argument::<String>(2),
        )
    });
    check("basename-of-mention-path", |case| {
        basename_of_mention_path(&case.argument::<String>(0)).to_owned()
    });
}

//! What the board shows when the team's file and the board do not agree: a column that the file no longer has, and a warning.
use crate::app::{create_project, launch_page};
use crate::expect::expect;
use crate::locator::{Find, pattern};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Ghost Columns > ghost column renders with dimmed style and tooltip",
        ghost_column,
    ),
    (
        "Config Warning Banner > warning banner shows and can be dismissed",
        warning,
    ),
]);

fn ghost_column() {
    let page = launch_page();
    create_project(&page, "ghost-test");
    page.evaluate(
        "() => {
          window.electronAPI.swimlanes.create({
            name: 'Deprecated Review', color: '#888888', is_ghost: true, auto_spawn: false,
          }).then(() => { window.__zustandStores.board.getState().loadBoard(); });
        }",
    );
    let column = page.locator(r#"[data-swimlane-name="Deprecated Review"]"#);
    expect(&column).to_be_visible();
    expect(&column).to_have_class(pattern("opacity-50", ""));
    expect(&column).to_have_class(pattern("border-dashed", ""));
    expect(&column)
        .to_have_accessible_description("Removed from team config. Move tasks to continue.");
    // Nothing new goes into it.
    expect(&column.locator("text=Add task")).to_have_count(0);
    expect(&column.locator("text=Removed from team config")).to_be_visible();
}

fn warning() {
    let page = launch_page();
    create_project(&page, "warning-test");
    page.evaluate(
        "() => {
          window.__zustandStores?.board?.getState().setConfigWarnings([
            'kangentic.json has a syntax error. Board loaded from local database.',
          ]);
        }",
    );
    let banner = page.locator("text=kangentic.json has a syntax error");
    expect(&banner).to_be_visible();
    page.locator(r#"button[aria-label="Dismiss warning"]"#)
        .click();
    expect(&banner).not().to_be_visible();
}

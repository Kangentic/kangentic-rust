use kangentic_ui_utils_text::links::markdown_repo_link::{
    anchor_element_ids, resolve_markdown_href, resolve_repo_asset_path,
};

use crate::cases;

#[test]
fn links_and_images() {
    for case in cases("resolve-markdown-href") {
        let href: Option<String> = case.argument(0);
        case.assert_returns(&resolve_markdown_href(
            href.as_deref(),
            &case.argument::<String>(1),
        ));
    }
    for case in cases("resolve-repo-asset-path") {
        let source: Option<String> = case.argument(0);
        case.assert_returns(&resolve_repo_asset_path(
            source.as_deref(),
            &case.argument::<String>(1),
        ));
    }
}

#[test]
fn ids_an_anchor_can_mean() {
    for case in cases("anchor-element-ids") {
        case.assert_returns(&anchor_element_ids(&case.argument::<String>(0)));
    }
}

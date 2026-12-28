use kangentic_shared_types::{SerializedTileNode, SerializedWorkspace};
use kangentic_ui_window_manager::persistence::workspace::{
    RestoreContext, RestoredWorkspace, deserialize_workspace, serialize_workspace,
};
use kangentic_ui_window_manager::{ManagedWindow, TileTree, WindowContentKind};

use super::cases;

#[test]
fn a_layout_to_save() {
    for case in cases("serialize-workspace") {
        let windows: Vec<ManagedWindow> = case.argument(0);
        let tree: Option<TileTree> = case.argument(1);
        let focused: Option<String> = case.argument(3);
        case.assert_returns(&serialize_workspace(
            &windows.iter().collect::<Vec<_>>(),
            tree.as_ref(),
            case.argument(2),
            focused.as_deref(),
        ));
    }
}

fn restore(
    workspace: &SerializedWorkspace,
    kind: WindowContentKind,
    known: Option<&[String]>,
) -> Option<RestoredWorkspace> {
    let (mut windows, mut tiles) = (0, 0);
    deserialize_workspace(
        workspace,
        RestoreContext {
            kind,
            resolve_session_id: &|anchor, kind| {
                Some(match kind {
                    WindowContentKind::Conversation => anchor.to_owned(),
                    kind => format!("{}-session", kind.as_str()),
                })
            },
            is_known_anchor: &|anchor, kind| {
                kind == WindowContentKind::Conversation
                    || known.is_none_or(|known| known.iter().any(|known| known == anchor))
            },
            make_window_id: &mut || {
                windows += 1;
                format!("window-{windows}")
            },
            make_tile_id: &mut |kind| {
                tiles += 1;
                format!("{}-{tiles}", kind.as_str())
            },
        },
    )
}

#[test]
fn a_saved_layout() {
    for case in cases("deserialize-workspace") {
        let known: Option<Vec<String>> = case.argument(2);
        case.assert_returns(&restore(
            &case.argument(0),
            case.argument(1),
            known.as_deref(),
        ));
    }
}

/// The app never wrote such a node. The original stops with an error on it, and here the windows float.
#[test]
fn a_node_nobody_knows() {
    let case = cases("deserialize-workspace")
        .nth(7)
        .expect("the case with two tiles");
    let mut workspace: SerializedWorkspace = case.argument(0);
    workspace.tile_tree = Some(SerializedTileNode::Unknown(
        serde_json::json!({ "kind": "stack" }),
    ));
    let restored = restore(&workspace, WindowContentKind::TaskDetail, None).expect("two windows");
    assert!(restored.tile_tree.is_none());
    assert!(
        restored
            .windows
            .values()
            .all(|window| window.leaf_id.is_none())
    );
}

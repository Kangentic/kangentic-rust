//! Which crates may use which, and where they may lie.

use kangentic_repo_tools::places::wrong_places;
use serde_json::{Value, json};

/// Crates in these folders below `crates/`. A link is `a > b`, or `a > b dev` with its kind.
fn wrong(folders: &[&str], links: &[&str]) -> Vec<String> {
    let package = |folder: &&str| {
        let of_it = links.iter().filter_map(|link| {
            let (from, rest) = link.split_once(" > ").unwrap();
            let (to, kind) = rest
                .split_once(' ')
                .map_or((rest, None), |(to, kind)| (to, Some(kind)));
            (from == *folder)
                .then(|| json!({ "name": to, "kind": kind, "path": format!("crates/{to}") }))
        });
        json!({
            "name": folder,
            "manifest_path": format!("C:\\here\\crates\\{}\\Cargo.toml", folder.replace('/', "\\")),
            "dependencies": of_it.collect::<Vec<Value>>(),
        })
    };
    let packages: Vec<Value> = folders.iter().map(package).collect();
    wrong_places(&packages)
}

const NONE: [String; 0] = [];

#[test]
fn a_crate_uses_what_lies_below_it() {
    let folders = ["main/git", "renderer/kit", "shared/types", "libraries/drag"];
    let links = [
        "main/git > shared/types",
        "renderer/kit > libraries/drag",
        "shared/types > libraries/drag",
        "libraries/drag > shared/types build",
    ];
    assert_eq!(wrong(&folders, &links), NONE);
}

#[test]
fn a_link_the_other_way_is_named_with_what_to_do() {
    let links = [
        "shared/types > main/git",
        "main/git > renderer/kit",
        "libraries/drag > renderer/kit build",
        "renderer/kit > port-tools/symbols",
    ];
    let folders = [
        "main/git",
        "renderer/kit",
        "shared/types",
        "libraries/drag",
        "port-tools/symbols",
    ];
    let found = wrong(&folders, &links);
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(
        found[3],
        "crates/shared/types uses crates/main/git. What both need goes to crates/shared, or the one above hands it in"
    );
}

#[test]
fn a_test_may_use_any_crate_and_a_tool_too() {
    let folders = ["shared/types", "main/git", "port-tools/symbols", "app"];
    let links = [
        "shared/types > main/git dev",
        "port-tools/symbols > app",
        "port-tools/symbols > main/git",
    ];
    // The app here lacks the two links that are let through, and is told so.
    let found = wrong(&folders, &links);
    assert!(
        found.iter().all(|line| line.contains("no longer uses")),
        "{found:?}"
    );
}

#[test]
fn a_known_link_passes_and_is_told_when_it_is_gone() {
    let folders = ["app", "port-tools/page-patch", "port-tools/preview"];
    let both = ["app > port-tools/page-patch", "app > port-tools/preview"];
    assert_eq!(wrong(&folders, &both), NONE);
    assert_eq!(
        wrong(&folders, &both[..1]),
        [
            "crates/app no longer uses crates/port-tools/preview. Take that line out of KNOWN in places.rs"
        ]
    );
}

#[test]
fn no_crate_lies_inside_of_another() {
    assert_eq!(
        wrong(&["main/git", "main/git/core", "main/git-more"], &[]),
        [
            "crates/main/git/core lies inside of the crate crates/main/git. Put the two beside each other"
        ]
    );
}

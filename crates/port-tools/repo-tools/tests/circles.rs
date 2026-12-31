//! What counts as a circle of crates, and what the command says of one.

use std::fs;

use kangentic_repo_tools::circles::circles;
use serde_json::{Value, json};

use crate::{checkout, run};

/// Crates as `cargo metadata` names them. A link is `a > b`, or `a > b dev` with its kind.
fn found(names: &[&str], links: &[&str]) -> Vec<Vec<String>> {
    let package = |name: &&str| {
        let of_it = links.iter().filter_map(|link| {
            let (from, rest) = link.split_once(" > ").unwrap();
            let (to, kind) = rest
                .split_once(' ')
                .map_or((rest, None), |(to, kind)| (to, Some(kind)));
            (from == *name)
                .then(|| json!({ "name": to, "kind": kind, "path": format!("crates/{to}") }))
        });
        json!({ "name": name, "dependencies": of_it.collect::<Vec<Value>>() })
    };
    let packages: Vec<Value> = names.iter().map(package).collect();
    let circles = circles(&packages);
    circles
        .iter()
        .map(|circle| circle.iter().map(ToString::to_string).collect())
        .collect()
}

const NONE: [Vec<String>; 0] = [];

#[test]
fn a_crate_that_two_others_use_closes_no_circle() {
    let links = ["top > left", "top > right", "left > low", "right > low dev"];
    assert_eq!(found(&["top", "left", "right", "low"], &links), NONE);
    assert_eq!(found(&[], &[]), NONE);
}

#[test]
fn a_link_for_tests_or_for_a_build_closes_one() {
    for (kind, table) in [("dev", "dev-dependencies"), ("build", "build-dependencies")] {
        let back = format!("browser > window {kind}");
        let circles = found(
            &["app", "browser", "low", "window"],
            &["app > window", "window > browser", &back, "browser > low"],
        );
        let wanted = [
            format!("browser uses window ({table})"),
            "window uses browser (dependencies)".to_owned(),
        ];
        // Whoever uses the circle, and what it uses, are not in it.
        assert_eq!(circles, [wanted]);
    }
}

#[test]
fn finds_one_over_three_crates_and_each_one_apart() {
    let links = ["a > b", "b > c", "c > a dev", "c > x", "x > y", "y > x dev"];
    let circles = found(&["a", "b", "c", "x", "y"], &links);
    let wanted = [
        vec![
            "a uses b (dependencies)",
            "b uses c (dependencies)",
            "c uses a (dev-dependencies)",
        ],
        vec!["x uses y (dependencies)", "y uses x (dev-dependencies)"],
    ];
    assert_eq!(circles, wanted);
}

#[test]
fn circles_that_share_a_crate_are_one() {
    let links = ["a > b", "b > a dev", "a > c", "c > a dev"];
    let wanted = [
        "a uses b (dependencies)",
        "a uses c (dependencies)",
        "b uses a (dev-dependencies)",
        "c uses a (dev-dependencies)",
    ];
    assert_eq!(found(&["a", "b", "c"], &links), [wanted]);
}

#[test]
fn a_crate_that_its_own_tests_name_is_one_too() {
    let circles = found(&["alone"], &["alone > alone dev"]);
    assert_eq!(circles, [["alone uses alone (dev-dependencies)"]]);
}

#[test]
fn a_crate_from_outside_with_the_name_of_ours_closes_none() {
    let from_outside = json!([
        { "name": "a", "dependencies": [{ "name": "b", "kind": null, "path": "crates/b" }] },
        { "name": "b", "dependencies": [{ "name": "a", "kind": "dev" }] },
    ]);
    assert!(circles(from_outside.as_array().unwrap()).is_empty());
}

// runs-here: it starts only this program, and through it `cargo metadata`, which builds nothing.
#[test]
fn the_command_names_the_links_and_how_to_take_one_out() {
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, more: &str| {
        let own = folder.path().join(name);
        fs::create_dir_all(own.join("src")).unwrap();
        fs::write(own.join("src/lib.rs"), "").unwrap();
        let manifest =
            format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        fs::write(own.join("Cargo.toml"), manifest + more).unwrap();
    };
    let check = || {
        let place = folder.path().to_str().unwrap();
        let ended = run(&checkout(), &["circles", place], "");
        (ended.code, ended.stdout, ended.stderr)
    };
    // A manifest that Cargo cannot read is no answer, and never "none".
    fs::write(folder.path().join("Cargo.toml"), "[workspace").unwrap();
    let (code, says, errors) = check();
    assert_eq!((code, says.as_str()), (1, ""));
    assert!(errors.contains("cargo metadata"), "{errors}");
    assert!(!errors.contains("in a circle"), "{errors}");

    let workspace = "[workspace]\nresolver = \"3\"\nmembers = [\"browser\", \"window\"]\n";
    fs::write(folder.path().join("Cargo.toml"), workspace).unwrap();
    write("browser", "");
    write(
        "window",
        "[dependencies]\nbrowser = { path = \"../browser\" }\n",
    );
    let (code, says, errors) = check();
    assert_eq!(
        (code, says.as_str()),
        (
            0,
            "circles: 2 crates, and none uses itself through others\n"
        ),
        "{errors}"
    );
    // For one system alone, as the link was that this is here for, and under another name.
    let back = "[target.'cfg(not(target_os = \"macos\"))'.dev-dependencies]\nother = { package = \"window\", path = \"../window\" }\n";
    write("browser", back);
    let (code, says, errors) = check();
    assert_eq!((code, says.as_str()), (1, ""));
    for wanted in [
        "circles:   browser uses window (dev-dependencies)\n",
        "circles:   window uses browser (dependencies)\n",
        "move the test or example",
    ] {
        assert!(errors.contains(wanted), "{errors}");
    }
}

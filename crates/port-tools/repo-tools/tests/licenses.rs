use std::fs;
use std::path::Path;

use kangentic_repo_tools::licenses::{is_cleared, judge};
use serde_json::{Value, json};

use crate::{checkout, run};

#[test]
fn reads_what_a_license_leaves_to_choose() {
    for license in [
        "MIT",
        "MIT/Apache-2.0",
        "GPL-3.0-only OR MIT",
        "(MIT OR Apache-2.0) AND Unicode-3.0",
        "Unicode-3.0 AND (GPL-3.0-only OR (ISC AND Zlib))",
        "Apache-2.0 WITH LLVM-exception OR GPL-2.0-only",
    ] {
        assert!(is_cleared(license), "{license}");
    }
    for license in [
        "MIT AND GPL-3.0-only",
        "GPL-3.0-only AND MIT",
        "(MIT AND GPL-3.0-only) OR AGPL-3.0-only",
        "GPL-3.0-only",
        "Apache-2.0 WITH Unknown-exception",
        "MIT WITH",
        "MIT ISC",
        "(MIT",
        "MIT)",
        "MIT OR",
        "mit",
        "",
    ] {
        assert!(!is_cleared(license), "{license}");
    }
}

fn outside(name: &str, license: Value) -> Value {
    json!({ "name": name, "version": "1.0.0", "source": "registry", "license": license, "license_file": "LICENSE" })
}

#[test]
fn names_each_package_nobody_cleared() {
    let fine = [outside("one", json!("MIT")), outside("two", json!("ISC"))];
    assert_eq!(judge(&fine, Path::new("work"), true), Ok(2));
    let mut unnamed = outside("four", Value::Null);
    unnamed["license_file"] = Value::Null;
    let refused = judge(
        &[
            outside("one", json!("MIT")),
            outside("two", json!("GPL-3.0-only")),
            outside("three", Value::Null),
            unnamed,
        ],
        Path::new("work"),
        true,
    );
    let text = refused.unwrap_err();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[..3],
        [
            "two 1.0.0 has the license GPL-3.0-only",
            "three 1.0.0 has the license file LICENSE",
            "four 1.0.0 has the license file missing",
        ]
    );
    assert!(lines[3].contains("Needs owner:"));
}

#[test]
fn a_crate_of_this_repo_names_its_license() {
    let own =
        |name: &str, license: Value| json!({ "name": name, "source": null, "license": license });
    let crates = [
        own("one", json!("AGPL-3.0-only")),
        own("two", json!("MIT")),
        own("three", Value::Null),
    ];
    assert!(
        judge(&crates, Path::new("work"), true)
            .unwrap_err()
            .ends_with("Cargo.toml of two, three")
    );
    assert_eq!(judge(&crates, Path::new("work"), false), Ok(0));
}

#[test]
fn a_copy_in_vendor_is_the_work_of_others() {
    let root = Path::new("work");
    let lies_in = |folder: &str, license: &str| {
        let manifest = root.join(folder).join("Cargo.toml");
        json!({ "name": folder, "version": "1.0.0", "source": null, "license": license, "manifest_path": manifest })
    };
    let ours = lies_in("crates/app", "AGPL-3.0-only");
    let copy = lies_in("vendor/engine", "MIT");
    assert_eq!(judge(&[ours.clone(), copy], root, true), Ok(1));
    // The name of a folder further in, or one that only begins like it, says nothing.
    for folder in ["crates/vendor/engine", "vendored/engine"] {
        let refused = judge(&[ours.clone(), lies_in(folder, "MIT")], root, true);
        assert!(
            refused.unwrap_err().contains("license.workspace"),
            "{folder}"
        );
    }
    let refused = judge(
        &[ours, lies_in("vendor/engine", "GPL-3.0-only")],
        root,
        true,
    );
    assert!(
        refused
            .unwrap_err()
            .contains("has the license GPL-3.0-only")
    );
}

// runs-here: it starts only this program, and through it `cargo metadata`, which builds nothing.
#[test]
fn looks_at_another_workspace_too() {
    let folder = tempfile::tempdir().unwrap();
    let manifest =
        "[package]\nname = \"alone\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n";
    fs::create_dir(folder.path().join("src")).unwrap();
    fs::write(folder.path().join("src/lib.rs"), "").unwrap();
    fs::write(folder.path().join("Cargo.toml"), manifest).unwrap();
    let place = folder.path().to_str().unwrap();
    let ended = run(&checkout(), &["licenses", place], "");
    let says = (ended.code, ended.stdout.trim());
    assert_eq!(
        says,
        (0, "licenses: 0 packages, every license cleared"),
        "{}",
        ended.stderr
    );
    let ended = run(&checkout(), &["licenses", &format!("{place}/src")], "");
    assert_eq!(
        (ended.code, ended.stdout.as_str()),
        (0, "licenses: 0 packages, every license cleared\n")
    );
    fs::remove_file(folder.path().join("Cargo.toml")).unwrap();
    let ended = run(&checkout(), &["licenses", place], "");
    assert_eq!((ended.code, ended.stdout.as_str()), (1, ""));
    assert!(
        ended.stderr.contains("licenses: cargo metadata"),
        "{}",
        ended.stderr
    );
}

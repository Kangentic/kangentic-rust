use std::fs;
use std::path::Path;

use kangentic_repo_tools::notices::{Entry, check, crate_entries, document, linked, texts_of};
use serde_json::{Value, json};

fn write(folder: &Path, place: &str) {
    let path = folder.join(place);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("\u{feff}\r\n{place}\r\nits text\r\n")).unwrap();
}

fn found(folder: &Path, depth: u8) -> Vec<String> {
    let texts = texts_of(folder, depth).unwrap();
    let place = |path: &Path| {
        path.strip_prefix(folder)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/")
    };
    texts.iter().map(|path| place(path)).collect()
}

#[test]
fn finds_the_texts_of_a_crate_and_of_the_c_code_inside_it_and_no_source_file() {
    let folder = tempfile::tempdir().unwrap();
    for place in [
        "LICENSE-MIT",
        "third-party-notices.txt",
        "vendor/zlib/COPYING",
        "vendor/a/b/c/LICENSE",
        "LICENSES/BSD-3-Clause.txt",
        "LICENSES/check.py",
        "src/tables/LICENSE-UNICODE",
        "license.rs",
        "licensed.txt",
        "src/license/parse.rs",
        "tests/LICENSE",
        "README.md",
    ] {
        write(folder.path(), place);
    }
    assert_eq!(
        found(folder.path(), 3),
        [
            "LICENSE-MIT",
            "third-party-notices.txt",
            "LICENSES/BSD-3-Clause.txt",
            "src/tables/LICENSE-UNICODE",
            "vendor/zlib/COPYING",
        ]
    );
    let of_the_top = [
        "LICENSE-MIT",
        "third-party-notices.txt",
        "LICENSES/BSD-3-Clause.txt",
    ];
    assert_eq!(found(folder.path(), 0), of_the_top);
}

#[test]
fn takes_what_a_program_links_and_leaves_out_what_only_builds_or_tests_it() {
    let dependency =
        |name: &str, kind: Value| json!({ "pkg": name, "dep_kinds": [{ "kind": kind }] });
    let package = |name: &str| {
        let source = if name == "app" {
            Value::Null
        } else {
            json!("registry")
        };
        json!({ "id": name, "name": name, "source": source })
    };
    let packages = ["app", "direct", "below", "builds", "tests"].map(package);
    let metadata = json!({
        "packages": packages,
        "resolve": { "nodes": [
            { "id": "app", "deps": [
                dependency("direct", Value::Null),
                dependency("builds", json!("build")),
                dependency("tests", json!("dev")),
            ] },
            { "id": "direct", "deps": [dependency("below", Value::Null), dependency("app", json!("dev"))] },
            { "id": "below", "deps": [] },
            { "id": "builds", "deps": [] },
            { "id": "tests", "deps": [] },
        ] },
    });
    let names: Vec<&Value> = linked(&metadata, "app")
        .iter()
        .map(|package| &package["name"])
        .collect();
    assert_eq!(names, ["app", "direct", "below"]);
}

#[test]
fn writes_a_text_once_under_every_name_that_has_it() {
    let entry = |name: &str, text: &str| Entry {
        name: name.into(),
        text: text.into(),
    };
    let entries = [
        entry("one 1.0.0", "MIT"),
        entry("two 2.0.0", "ISC"),
        entry("three 3.0.0", "MIT"),
        entry("one 1.0.0", "MIT"),
    ];
    let (above, below) = ("=".repeat(80), "-".repeat(80));
    assert_eq!(
        document(&entries, "About."),
        format!(
            "About.\n\n{above}\none 1.0.0\nthree 3.0.0\n{below}\nMIT\n\n{above}\ntwo 2.0.0\n{below}\nISC\n"
        )
    );
}

#[test]
fn a_crate_without_a_license_file_gets_a_sentence() {
    let folder = tempfile::tempdir().unwrap();
    let mut package = json!({
        "name": "one", "version": "1.0.0", "license": "MIT", "authors": ["Dev", "Another"],
        "repository": "https://example.com/one", "manifest_path": folder.path().join("Cargo.toml"),
    });
    let of = |package: &Value| {
        let (entries, has_some) = crate_entries(package).unwrap();
        assert_eq!(
            (entries.len(), entries[0].name.as_str()),
            (1, "one 1.0.0 (MIT)")
        );
        (entries[0].text.clone(), has_some)
    };
    let sentence = "The package has no license file. It is under MIT.";
    assert_eq!(
        of(&package),
        (
            format!("By Dev, Another. https://example.com/one\n{sentence}"),
            false
        )
    );
    package["authors"] = json!([]);
    package["repository"] = Value::Null;
    assert_eq!(
        of(&package),
        (format!("By its authors. \n{sentence}"), false)
    );
    write(folder.path(), "LICENSE");
    assert_eq!(of(&package), ("LICENSE\nits text".to_owned(), true));
}

#[test]
fn names_a_place_of_the_lists_that_is_gone() {
    let folder = tempfile::tempdir().unwrap();
    let error = check(folder.path()).unwrap_err().to_string();
    assert!(
        error.contains("names what is not there: crates/libraries/drag, "),
        "{error}"
    );
}

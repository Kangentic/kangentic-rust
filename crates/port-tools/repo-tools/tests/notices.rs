use std::fs;
use std::path::Path;

use kangentic_repo_tools::notices::lists::{
    IN_SOURCE, PORTED, PORTED_WITHOUT_PACKAGE, REPO_ONLY, Texts,
};
use kangentic_repo_tools::notices::{
    Entry, REPO_FILE, check, crate_entries, document, linked, of_the_repo, texts_of,
};
use serde_json::{Value, json};

use crate::run;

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
        .unwrap()
        .iter()
        .map(|package| &package["name"])
        .collect();
    assert_eq!(names, ["app", "direct", "below"]);
    // A program with another name now would leave its libraries out without a word.
    let error = linked(&metadata, "renamed").unwrap_err().to_string();
    assert_eq!(error, "Cargo knows no package renamed");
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

/// A checkout with all places of the lists, and packages of its own.
fn made_up_checkout() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let put = |place: &str| {
        let path = root.path().join(place);
        if !path.exists() {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("Copyright Dev, in {place}\n")).unwrap();
        }
    };
    let parts = || {
        PORTED_WITHOUT_PACKAGE
            .iter()
            .chain(IN_SOURCE)
            .chain(REPO_ONLY)
    };
    let mut places: Vec<&str> = vec!["demo/fonts/LICENSE-made-up.txt"];
    let mut packages: Vec<&str> = PORTED.iter().map(|(name, _)| *name).collect();
    places.extend(PORTED.iter().flat_map(|(_, at)| *at));
    for part in parts() {
        places.extend(part.at);
        match part.texts {
            Texts::Files(files) => places.extend(files),
            Texts::Npm(name) => packages.push(name),
            Texts::Said(_) => {}
        }
    }
    // The longest first, so that a folder is there before its name could become a file.
    places.sort_by_key(|place| std::cmp::Reverse(place.len()));
    places.into_iter().for_each(put);
    for name in packages {
        put(&format!("node_modules/{name}/LICENSE"));
        let about = root
            .path()
            .join(format!("node_modules/{name}/package.json"));
        fs::write(about, r#"{ "version": "1.0.0", "license": "MIT" }"#).unwrap();
    }
    root
}

#[test]
fn holds_the_file_of_the_repo_to_what_the_lists_say() {
    let root = made_up_checkout();
    let file = root.path().join(REPO_FILE);
    let says = || check(root.path()).map_err(|error| error.to_string());
    let written = of_the_repo(root.path()).unwrap();
    for right in [written.clone(), written.replace('\n', "\r\n")] {
        fs::write(&file, right).unwrap();
        assert_eq!(says(), Ok(()));
    }
    for wrong in [format!("{written}\n"), written.replacen("MIT", "ISC", 1)] {
        fs::write(&file, wrong).unwrap();
        assert!(says().unwrap_err().contains("is out of date"));
    }
}

#[test]
fn a_font_keeps_its_copyright_line() {
    let root = made_up_checkout();
    let font = root.path().join("demo/fonts/LICENSE-made-up.txt");
    fs::write(font, "SIL OPEN FONT LICENSE\n").unwrap();
    let error = check(root.path()).unwrap_err().to_string();
    assert!(
        error.ends_with("LICENSE-made-up.txt does not begin with its copyright line"),
        "{error}"
    );
}

#[test]
fn a_ported_package_without_a_license_file_is_not_left_out_without_a_word() {
    let root = made_up_checkout();
    let (name, _) = PORTED[0];
    fs::remove_file(root.path().join(format!("node_modules/{name}/LICENSE"))).unwrap();
    let error = of_the_repo(root.path())
        .err()
        .map(|error| error.to_string());
    assert_eq!(error, Some(format!("{name} has no license file")));
}

// runs-here: it starts only this program, and through it `cargo metadata`, which builds nothing.
#[test]
fn writes_each_part_with_its_places_and_the_check_of_the_licenses_holds_the_file_to_it() {
    let root = made_up_checkout();
    let put = |place: &str, text: &str| {
        let path = root.path().join(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    // What makes it a checkout of this repo, with one crate and nothing from outside.
    fs::create_dir_all(root.path().join("crates/port-tools/repo-tools")).unwrap();
    put(
        "Cargo.toml",
        "[package]\nname = \"alone\"\nversion = \"1.0.0\"\nedition = \"2024\"\nlicense = \"AGPL-3.0-only\"\n[workspace]\n",
    );
    put("src/lib.rs", "");
    let ran = |words: &[&str]| run(root.path(), words, "");

    let ended = ran(&["notices", "--repo"]);
    assert_eq!(ended.code, 0, "{ended:?}");
    let written = fs::read_to_string(root.path().join(REPO_FILE)).unwrap();
    let ported = PORTED
        .iter()
        .map(|(name, at)| (format!("{name} 1.0.0 (MIT)"), *at));
    let parts = PORTED_WITHOUT_PACKAGE
        .iter()
        .chain(IN_SOURCE)
        .chain(REPO_ONLY)
        .map(|part| (part.name.to_owned(), part.at));
    for (name, at) in ported.chain(parts) {
        let places: String = at.iter().map(|place| format!("\n    {place}")).collect();
        let heading = format!("{name}{places}\n");
        assert!(written.contains(&heading), "no {heading:?}");
    }

    let place = root.path().to_str().unwrap();
    let ended = ran(&["licenses"]);
    assert_eq!(ended.code, 0, "{ended:?}");
    assert!(ended.stdout.contains("is up to date"));
    put(
        &format!("node_modules/{}/LICENSE", PORTED[0].0),
        "Copyright Another\n",
    );
    // This checkout named by its path is this checkout too.
    for words in [&["licenses"][..], &["licenses", place]] {
        let ended = ran(words);
        assert_eq!(ended.code, 1, "{words:?} {ended:?}");
        assert!(ended.stderr.contains("is out of date"), "{ended:?}");
    }
}

// runs-here: it starts only this program, which refuses the word and writes nothing.
#[test]
fn takes_no_mistyped_word_for_the_name_of_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let ended = run(folder.path(), &["notices", "--repoo"], "");
    assert_eq!(ended.code, 2);
    assert!(ended.stderr.contains("notices --repo "));
}

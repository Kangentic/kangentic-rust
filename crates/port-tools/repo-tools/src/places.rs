//! Where the crates of this repo lie, and which of them may use which. `cargo tools circles` looks at this too.
//!
//! The app is built on `main` and `renderer`, those on `shared`, and `libraries` knows nothing of the app. A link the other way
//! makes every crate above it wait for what it has no use for, and the two can no longer be changed apart.

use std::collections::BTreeMap;

use serde_json::Value;

/// What lies in each folder below `crates/`, and the folders that it may use besides its own.
const MAY_USE: [(&str, &[&str]); 7] = [
    (
        "app",
        &[
            "devtools",
            "libraries",
            "main",
            "protocol",
            "renderer",
            "shared",
        ],
    ),
    (
        "devtools",
        &["libraries", "main", "protocol", "renderer", "shared"],
    ),
    ("libraries", &["shared"]),
    ("main", &["libraries", "protocol", "shared"]),
    ("protocol", &["libraries"]),
    ("renderer", &["libraries", "protocol", "shared"]),
    ("shared", &["libraries", "protocol"]),
];

/// The tools may use all, because none of them ships.
const TOOLS: &str = "port-tools";

/// Every crate takes this one. It has no code, and holds the features of the libraries together.
const FEATURES: &str = "port-tools/library-features";

/// Links that go another way, each with its reason.
const KNOWN: [(&str, &str, &str); 6] = [
    (
        "app",
        "port-tools/page-patch",
        "a preview makes its live updates small with it",
    ),
    (
        "app",
        "port-tools/preview",
        "the command `preview` is a part of the program",
    ),
    (
        "main/core",
        "devtools/main",
        "it starts the tools for developers, and hands them what they ask",
    ),
    (
        "main/core",
        "devtools/screens",
        "it starts the tools for developers, and hands them what they ask",
    ),
    (
        "main/startup",
        "devtools/main",
        "the kinds of its menus and the marks of its timer are types of the tools",
    ),
    (
        "main/startup",
        "devtools/screens",
        "it puts the tools into a start",
    ),
];

/// The folder of a package below `crates/`, with `/`.
fn place(package: &Value) -> Option<String> {
    let manifest = package["manifest_path"].as_str()?.replace('\\', "/");
    let (_, inside) = manifest.rsplit_once("/crates/")?;
    Some(inside.strip_suffix("/Cargo.toml")?.to_owned())
}

/// What is wrong with the places of these packages of `cargo metadata`, a line for each.
pub fn wrong_places(packages: &[Value]) -> Vec<String> {
    let places: BTreeMap<&str, String> = packages
        .iter()
        .filter_map(|package| Some((package["name"].as_str()?, place(package)?)))
        .collect();
    let mut wrong = Vec::new();
    for inner in places.values() {
        for outer in places.values() {
            if inner.starts_with(&format!("{outer}/")) {
                wrong.push(format!(
                    "crates/{inner} lies inside of the crate crates/{outer}. Put the two beside each other"
                ));
            }
        }
    }
    let mut used = Vec::new();
    for package in packages {
        let Some(from) = package["name"].as_str().and_then(|name| places.get(name)) else {
            continue;
        };
        for dependency in package["dependencies"].as_array().into_iter().flatten() {
            // A test may use what its crate does not.
            if !dependency["path"].is_string() || dependency["kind"] == "dev" {
                continue;
            }
            let Some(to) = dependency["name"]
                .as_str()
                .and_then(|name| places.get(name))
            else {
                continue;
            };
            if let Some(known) = KNOWN
                .iter()
                .position(|(one, other, _)| one == from && other == to)
            {
                used.push(known);
            } else if !may_use(from, to) {
                wrong.push(format!(
                    "crates/{from} uses crates/{to}. What both need goes to crates/shared, or the one above hands it in"
                ));
            }
        }
    }
    for (at, (from, to, _)) in KNOWN.iter().enumerate() {
        let is_here = places.values().any(|place| place == from);
        if is_here && !used.contains(&at) {
            wrong.push(format!(
                "crates/{from} no longer uses crates/{to}. Take that line out of KNOWN in places.rs"
            ));
        }
    }
    wrong.sort();
    wrong.dedup();
    wrong
}

fn may_use(from: &str, to: &str) -> bool {
    let top = |place: &str| place.split('/').next().unwrap_or_default().to_owned();
    let (from, above) = (top(from), top(to));
    from == TOOLS
        || from == above
        || to == FEATURES
        || MAY_USE
            .iter()
            .any(|(folder, others)| *folder == from && others.contains(&above.as_str()))
}

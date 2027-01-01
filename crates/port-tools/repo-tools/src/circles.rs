//! `cargo tools circles` fails when crates of this repo use each other in a circle, through a link for tests or examples too.
//!
//! Cargo allows such a circle when one of its links is only for tests, examples or benches. The builder of the page (`dx`) counts that
//! link as well, and then a logic edit in a crate that the circle uses, directly or not, never reaches an open preview. Nothing
//! else says so, because the page builds and all tests pass.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::Value;

use crate::checkout;
use crate::error::ToolError;
use crate::places::wrong_places;

/// One crate names another in its `Cargo.toml`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    pub from: String,
    pub to: String,
    /// The table it stands in, such as `dev-dependencies`.
    pub table: &'static str,
}

impl fmt::Display for Link {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} uses {} ({})", self.from, self.to, self.table)
    }
}

/// The links between these packages of `cargo metadata`, for whatever system they are.
fn links_between(packages: &[Value]) -> BTreeSet<Link> {
    let name = |of: &Value| of["name"].as_str().unwrap_or_default().to_owned();
    let ours: BTreeSet<String> = packages.iter().map(name).collect();
    let mut links = BTreeSet::new();
    for package in packages {
        for dependency in package["dependencies"].as_array().into_iter().flatten() {
            let to = name(dependency);
            // One from outside can have the name of one of ours.
            if !dependency["path"].is_string() || !ours.contains(&to) {
                continue;
            }
            let table = match dependency["kind"].as_str() {
                Some("dev") => "dev-dependencies",
                Some("build") => "build-dependencies",
                _ => "dependencies",
            };
            links.insert(Link {
                from: name(package),
                to,
                table,
            });
        }
    }
    links
}

/// All that a crate uses, directly or not. It is among them itself only when a way leads back to it.
fn used_by<'l>(from: &'l str, uses: &BTreeMap<&'l str, BTreeSet<&'l str>>) -> BTreeSet<&'l str> {
    let mut found = BTreeSet::new();
    let mut next = vec![from];
    while let Some(one) = next.pop() {
        let direct = uses.get(one).into_iter().flatten();
        next.extend(direct.filter(|to| found.insert(**to)));
    }
    found
}

/// The links of each circle. Circles that share a crate are one.
pub fn circles(packages: &[Value]) -> Vec<Vec<Link>> {
    let links = links_between(packages);
    let mut uses: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for link in &links {
        uses.entry(&link.from).or_default().insert(&link.to);
    }
    let reached: BTreeMap<&str, BTreeSet<&str>> = uses
        .keys()
        .map(|from| (*from, used_by(from, &uses)))
        .collect();
    let reaches = |from: &str, to: &str| {
        reached
            .get(from)
            .is_some_and(|reached| reached.contains(to))
    };
    let mut found = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for one in uses.keys().filter(|one| reaches(one, one)) {
        if seen.contains(one) {
            continue;
        }
        let is_in = |other: &str| reaches(one, other) && reaches(other, one);
        let circle: Vec<Link> = links
            .iter()
            .filter(|link| is_in(&link.from) && is_in(&link.to))
            .cloned()
            .collect();
        seen.extend(uses.keys().filter(|other| is_in(other)));
        found.push(circle);
    }
    found
}

/// Looks at the workspace in `folder`, or at this one, and gives what the program ends with.
pub fn run(folder: Option<&str>) -> Result<u8, ToolError> {
    let root = folder.map_or_else(checkout::root, |folder| Ok(folder.into()))?;
    let metadata = checkout::metadata(&root, &["--no-deps"])?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or_else(|| ToolError::Refused("Cargo named no packages".into()))?;
    let found = circles(packages);
    let wrong = wrong_places(packages);
    for line in &wrong {
        eprintln!("circles: {line}");
    }
    if found.is_empty() && !wrong.is_empty() {
        return Ok(1);
    }
    if found.is_empty() {
        println!(
            "circles: {} crates, and none uses itself through others",
            packages.len()
        );
        return Ok(0);
    }
    for circle in &found {
        eprintln!("circles: these crates use each other in a circle:");
        for link in circle {
            eprintln!("circles:   {link}");
        }
    }
    eprintln!(
        "circles: a logic edit in any crate below a circle no longer reaches an open preview. Take one link out, most often one of dev-dependencies. For that, move the test or example that needs it to the crate that uses the other"
    );
    Ok(1)
}

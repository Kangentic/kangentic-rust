//! Fails when a Rust package that is pulled in, directly or not, has a license nobody cleared, and when a crate
//! of this repo does not name ours.
//!
//! The other half of the library rule, that a package is widely used and maintained, is judged when one is added
//! (`.claude/rules/rust-port.md`).

use std::path::Path;

use serde_json::Value;

use crate::error::ToolError;
use crate::{checkout, notices};

const CLEARED: [&str; 15] = [
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "BSL-1.0",
    "CC0-1.0",
    "Unlicense",
    "Unicode-3.0",
    // Data only: the certificate roots browsers trust.
    "CDLA-Permissive-2.0",
    // Its terms cover changes to its own files, so take such a package as published and never patch it.
    "MPL-2.0",
];
const OURS: &str = "AGPL-3.0-only";

/// Reads `(MIT OR Apache-2.0) AND Unicode-3.0`: every part joined by AND needs one cleared choice.
struct Expression {
    words: Vec<String>,
    at: usize,
}

impl Expression {
    fn takes(&mut self, word: &str) -> bool {
        let is_next = self.words.get(self.at).is_some_and(|next| next == word);
        self.at += usize::from(is_next);
        is_next
    }

    fn single(&mut self) -> bool {
        if self.takes("(") {
            let inner = self.either();
            return self.takes(")") && inner;
        }
        let mut name = self.words.get(self.at).cloned().unwrap_or_default();
        self.at += 1;
        if self.takes("WITH") {
            name += " WITH ";
            name += self.words.get(self.at).map_or("", String::as_str);
            self.at += 1;
        }
        CLEARED.contains(&name.as_str())
    }

    fn every(&mut self) -> bool {
        let mut result = self.single();
        while self.takes("AND") {
            result = self.single() && result;
        }
        result
    }

    fn either(&mut self) -> bool {
        let mut result = self.every();
        while self.takes("OR") {
            result = self.every() || result;
        }
        result
    }
}

pub fn is_cleared(license: &str) -> bool {
    let spaced = license
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let words: Vec<String> = spaced.split_whitespace().map(str::to_owned).collect();
    let mut expression = Expression { words, at: 0 };
    expression.either() && expression.at == expression.words.len()
}

/// Whether others wrote a package. One without a source is of the workspace in `root`, but for a copy that lies in
/// `vendor/`.
fn is_of_others(package: &Value, root: &Path) -> bool {
    let manifest = Path::new(package["manifest_path"].as_str().unwrap_or_default());
    package["source"].is_string() || manifest.starts_with(root.join("vendor"))
}

/// What stands against these packages of `cargo metadata`, or how many come from outside. `is_ours`: the crates
/// of the workspace in `root` are those of this repo, and have to name its license.
pub fn judge(packages: &[Value], root: &Path, is_ours: bool) -> Result<usize, String> {
    let text = |package: &Value, key: &str| package[key].as_str().unwrap_or_default().to_owned();
    let (outside, own): (Vec<_>, Vec<_>) = packages
        .iter()
        .partition(|package| is_of_others(package, root));
    let refused: Vec<String> = outside
        .iter()
        .filter(|package| !is_cleared(&text(package, "license")))
        .map(|package| {
            let license = package["license"].as_str().map_or_else(
                || {
                    format!(
                        "file {}",
                        package["license_file"].as_str().unwrap_or("missing")
                    )
                },
                str::to_owned,
            );
            let (name, version) = (text(package, "name"), text(package, "version"));
            format!("{name} {version} has the license {license}")
        })
        .collect();
    if !refused.is_empty() {
        return Err(format!(
            "{}\nuse another package. If none exists, end your turn on `Needs owner:` and name this one.",
            refused.join("\n")
        ));
    }
    let unnamed: Vec<String> = own
        .iter()
        .filter(|one| text(one, "license") != OURS)
        .map(|one| text(one, "name"))
        .collect();
    if is_ours && !unnamed.is_empty() {
        return Err(format!(
            "write `license.workspace = true` below the edition in the Cargo.toml of {}",
            unnamed.join(", ")
        ));
    }
    Ok(outside.len())
}

/// Looks at the workspace in `folder`, or at this one and its notices.
pub fn run(folder: Option<&str>) -> Result<(), ToolError> {
    let root = folder.map_or_else(checkout::root, |folder| Ok(folder.into()))?;
    // Somebody can name this checkout too.
    let is_ours = folder.is_none()
        || checkout::root().is_ok_and(|ours| {
            let whole = |path: &Path| path.canonicalize().ok();
            whole(&ours).is_some_and(|ours| Some(ours) == whole(&root))
        });
    let metadata = checkout::metadata(&root, &[])?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or_else(|| ToolError::Refused("Cargo named no packages".into()))?;
    // As Cargo writes it, so that it is the beginning of each manifest's path.
    let workspace = Path::new(metadata["workspace_root"].as_str().unwrap_or_default());
    let outside = judge(packages, workspace, is_ours).map_err(ToolError::Refused)?;
    println!("licenses: {outside} packages, every license cleared");
    if is_ours {
        notices::check(&root)?;
        println!("licenses: {} is up to date", notices::REPO_FILE);
    }
    Ok(())
}

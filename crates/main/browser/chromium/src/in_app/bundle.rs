//! Where Chromium lies in the app's bundle:
//!
//! ```text
//! Name.app/Contents/MacOS/name
//! Name.app/Contents/Frameworks/Chromium Embedded Framework.framework
//! Name.app/Contents/Frameworks/name Helper.app/Contents/MacOS/name Helper
//! Name.app/Contents/Frameworks/name Helper (GPU).app/Contents/MacOS/name Helper (GPU)
//! Name.app/Contents/Frameworks/name Helper (Renderer).app/Contents/MacOS/name Helper (Renderer)
//! ```
//!
//! It is told of the first helper, and starts all its processes there, those of the pages and of the graphics card too. `name` is
//! the one of the app's program file, and not of the bundle.

use std::path::{Path, PathBuf};

const FRAMEWORK: &str = "Chromium Embedded Framework.framework";
const FRAMEWORK_FILE: &str = "Chromium Embedded Framework";

/// Chromium's parts in the bundle of one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bundle {
    pub(crate) app: PathBuf,
    pub(crate) framework: PathBuf,
    pub(crate) helper: PathBuf,
}

impl Bundle {
    /// The bundle around the app's own program, or none when it is not in one.
    pub(crate) fn around(program: &Path) -> Option<Self> {
        let programs = program.parent()?;
        let contents = programs.parent()?;
        if !programs.ends_with("Contents/MacOS") {
            return None;
        }
        let frameworks = contents.join("Frameworks");
        let helper = format!("{} Helper", program.file_name()?.to_str()?);
        Some(Self {
            app: contents.parent()?.to_owned(),
            framework: frameworks.join(FRAMEWORK),
            helper: program_of(&frameworks, &helper),
        })
    }

    /// The file to load. The rest of the framework lies around it.
    pub(crate) fn library(&self) -> PathBuf {
        self.framework.join(FRAMEWORK_FILE)
    }

    /// The library with Chromium's sandbox. No helper starts without it.
    fn sandbox(&self) -> PathBuf {
        sandbox_beside(&self.library())
    }

    /// The programs that a bundle of Chromium has. It starts the first.
    pub(crate) fn helpers(&self) -> Vec<PathBuf> {
        let Some(name) = self.helper.file_name().and_then(|name| name.to_str()) else {
            return Vec::new();
        };
        let Some(frameworks) = self.framework.parent() else {
            return Vec::new();
        };
        ["", " (GPU)", " (Renderer)"]
            .map(|kind| program_of(frameworks, &format!("{name}{kind}")))
            .into()
    }

    /// The first part that is not there. A missing one would end the whole app later.
    pub(crate) fn missing(&self, is_there: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let mut parts = vec![self.library(), self.sandbox()];
        parts.extend(self.helpers());
        parts.into_iter().find(|part| !is_there(part))
    }
}

fn program_of(frameworks: &Path, name: &str) -> PathBuf {
    frameworks
        .join(format!("{name}.app"))
        .join("Contents/MacOS")
        .join(name)
}

/// The framework's file, seen from the program of a helper.
pub(crate) fn library_of_helper(program: &Path) -> Option<PathBuf> {
    let frameworks = program.ancestors().nth(4)?;
    Some(frameworks.join(FRAMEWORK).join(FRAMEWORK_FILE))
}

/// The library with Chromium's sandbox, seen from the program of a helper.
pub(crate) fn sandbox_of_helper(program: &Path) -> Option<PathBuf> {
    Some(sandbox_beside(&library_of_helper(program)?))
}

fn sandbox_beside(library: &Path) -> PathBuf {
    library
        .with_file_name("Libraries")
        .join("libcef_sandbox.dylib")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAMEWORKS: &str = "/Applications/One Two.app/Contents/Frameworks";

    fn bundle() -> Bundle {
        Bundle::around(Path::new(
            "/Applications/One Two.app/Contents/MacOS/one-two",
        ))
        .unwrap()
    }

    #[test]
    fn the_parts_lie_where_chromium_looks_for_them() {
        let bundle = bundle();
        let frameworks = Path::new(FRAMEWORKS);
        assert_eq!(bundle.app, Path::new("/Applications/One Two.app"));
        assert_eq!(
            bundle.library(),
            frameworks.join("Chromium Embedded Framework.framework/Chromium Embedded Framework")
        );
        let expected = [
            "one-two Helper.app/Contents/MacOS/one-two Helper",
            "one-two Helper (GPU).app/Contents/MacOS/one-two Helper (GPU)",
            "one-two Helper (Renderer).app/Contents/MacOS/one-two Helper (Renderer)",
        ]
        .map(|helper| frameworks.join(helper));
        assert_eq!(bundle.helpers(), expected);
        assert_eq!(bundle.helper, expected[0]);
    }

    #[test]
    fn a_program_outside_a_bundle_has_none() {
        for program in ["/work/target/debug/one-two", "one-two", "/"] {
            assert_eq!(Bundle::around(Path::new(program)), None, "{program}");
        }
    }

    #[test]
    fn a_missing_part_is_named() {
        let bundle = bundle();
        assert_eq!(bundle.missing(|_| true), None);
        assert_eq!(bundle.missing(|_| false), Some(bundle.library()));
        let gpu = bundle.helpers()[1].clone();
        assert_eq!(bundle.missing(|part| part != gpu), Some(gpu));
        let sandbox = bundle.framework.join("Libraries/libcef_sandbox.dylib");
        assert_eq!(bundle.missing(|part| part != sandbox), Some(sandbox));
    }

    #[test]
    fn every_helper_finds_the_framework() {
        let bundle = bundle();
        for helper in bundle.helpers() {
            assert_eq!(library_of_helper(&helper), Some(bundle.library()));
            let sandbox = bundle.framework.join("Libraries/libcef_sandbox.dylib");
            assert_eq!(sandbox_of_helper(&helper), Some(sandbox));
        }
        assert_eq!(library_of_helper(Path::new("helper")), None);
    }
}

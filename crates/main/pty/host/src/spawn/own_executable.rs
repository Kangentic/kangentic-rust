//! The first half of `host-exec.ts`: which program a command starts, and whether that is this app.
//!
//! The app never starts its own program for a command, because that opens a second app.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_shared_domain::js;
use regex::Regex;

use crate::lock;
use crate::words::words;

/// What a refused start says.
pub const REFUSAL: &str = "The pty host does not launch its own executable";

/// `leadingExecutable(commandLine)`: the program a line of a shell starts.
#[must_use]
pub fn leading_executable(line: &str) -> String {
    static QUOTED: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"^(?:"([^"]*)"|'((?:[^']|'\\'')*)')"#).ok());
    let line = js::trim(line);
    if let Some(quoted) = QUOTED.as_ref().and_then(|pattern| pattern.captures(line)) {
        return match (quoted.get(1), quoted.get(2)) {
            (Some(double), _) => double.as_str().to_owned(),
            (None, single) => single
                .map_or("", |word| word.as_str())
                .replace(r"'\''", "'"),
        };
    }
    line.split(js::is_space)
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// `commandName(file, platform)`
fn command_name(file: &str, platform: Platform) -> String {
    let name = platform.basename(file).to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

words! {
    /// Which way a program is started.
    pub enum SpawnKind {
        Cli = "cli",
        Exec = "exec",
    }
}

/// `spawnSpanLabel(kind, executable, platform, caller)`: the name a slow start has in the log.
#[must_use]
pub fn spawn_span_label(
    kind: SpawnKind,
    executable: &str,
    platform: Platform,
    caller: Option<&str>,
) -> String {
    let name = command_name(executable, platform);
    let program = [".cmd", ".bat"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(&name);
    let mut label = format!("{kind}:spawn");
    for part in [Some(program), caller]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
    {
        label.push(':');
        label.push_str(part);
    }
    label
}

/// The programs that are this app: the one this process runs, and the main one when that is another.
pub struct OwnExecutables {
    candidates: Vec<String>,
    platform: Platform,
    files: Arc<dyn Files>,
    /// A program that could not be read is not kept, because an install may still write it.
    real_candidates: Mutex<HashMap<String, String>>,
}

impl OwnExecutables {
    /// `ownExecutables()`, with what `setMainExecutable` was told.
    #[must_use]
    pub fn new(
        program: String,
        main_program: Option<String>,
        platform: Platform,
        files: Arc<dyn Files>,
    ) -> Self {
        let other =
            main_program.filter(|main| !main.is_empty() && !is_same_path(main, &program, platform));
        Self {
            candidates: [Some(program), other].into_iter().flatten().collect(),
            platform,
            files,
            real_candidates: Mutex::default(),
        }
    }

    /// `launchesOwnBinary` of a program. A path is compared as a path. Without a whole path the system looks
    /// the program up, from the child's folder too, so only its name can be compared.
    #[must_use]
    pub fn is_program(&self, file: &str) -> bool {
        self.is_own(file, !self.platform.is_absolute(file))
    }

    /// `launchesOwnBinary` of a line of a shell, which is always compared by name too.
    #[must_use]
    pub fn is_started_by_line(&self, line: &str) -> bool {
        self.is_own(&leading_executable(line), true)
    }

    fn is_own(&self, file: &str, by_name: bool) -> bool {
        let real_file = OnceCell::new();
        self.candidates.iter().any(|candidate| {
            self.is_same_program(file, candidate, &real_file)
                || (by_name
                    && command_name(file, self.platform) == command_name(candidate, self.platform))
        })
    }

    /// `isSameExecutable`, which follows links as well.
    fn is_same_program(
        &self,
        file: &str,
        candidate: &str,
        real_file: &OnceCell<Option<String>>,
    ) -> bool {
        if self.normalize(file) == self.normalize(candidate) {
            return true;
        }
        let Some(real_candidate) = self.real_candidate(candidate) else {
            return false;
        };
        let real_file = real_file.get_or_init(|| {
            let is_absolute = self.platform.is_absolute(file);
            is_absolute
                .then(|| self.files.real_path(file).ok())
                .flatten()
        });
        real_file
            .as_ref()
            .is_some_and(|real| self.normalize(real) == self.normalize(&real_candidate))
    }

    fn real_candidate(&self, candidate: &str) -> Option<String> {
        let mut known = lock(&self.real_candidates);
        if let Some(real) = known.get(candidate) {
            return Some(real.clone());
        }
        let real = self.files.real_path(candidate).ok()?;
        known.insert(candidate.to_owned(), real.clone());
        Some(real)
    }

    fn normalize(&self, path: &str) -> String {
        let resolved = self.platform.resolve(&[path]);
        match self.platform {
            Platform::Windows => {
                let folded = resolved.to_lowercase();
                folded.strip_suffix(".exe").unwrap_or(&folded).to_owned()
            }
            Platform::MacOs => resolved.to_lowercase(),
            Platform::Linux => resolved,
        }
    }
}

/// The cases of `off-main-exec.test.ts` for these functions.
#[cfg(test)]
mod tests {
    use kangentic_agent_common::files::SystemFiles;

    use super::*;

    const LINUX_APP: &str = "/opt/Kangentic/kangentic";
    const WINDOWS_APP: &str = r"C:\Program Files\Kangentic\Kangentic.exe";

    fn own(app: &str, platform: Platform) -> OwnExecutables {
        OwnExecutables::new(app.to_owned(), None, platform, Arc::new(SystemFiles))
    }

    fn assert_programs(own: &OwnExecutables, cases: &[(&str, bool)]) {
        for (file, expected) in cases {
            assert_eq!(own.is_program(file), *expected, "{file}");
        }
    }

    fn assert_lines(own: &OwnExecutables, cases: &[(&str, bool)]) {
        for (line, expected) in cases {
            assert_eq!(own.is_started_by_line(line), *expected, "{line}");
        }
    }

    #[test]
    fn a_line_starts_its_first_word_or_its_first_quoted_text() {
        for (line, program) in [
            (
                r#""C:\npm\agent.cmd" -p "Kangentic.exe""#,
                r"C:\npm\agent.cmd",
            ),
            (r#"  "/usr/local/bin/agent" --flag"#, "/usr/local/bin/agent"),
            ("agent -p title", "agent"),
            (
                "'/opt/app dir/kangentic' --version",
                "/opt/app dir/kangentic",
            ),
            (
                r"'/opt/o'\''brien/Kangentic' --version",
                "/opt/o'brien/Kangentic",
            ),
            (
                r"'/opt/Kangentic/o'\''brien' --version",
                "/opt/Kangentic/o'brien",
            ),
            ("'/opt/a' 'b'", "/opt/a"),
            ("'/opt/a' '/opt/Kangentic/kangentic' --version", "/opt/a"),
        ] {
            assert_eq!(leading_executable(line), program, "{line}");
        }
    }

    #[test]
    fn a_label_names_the_program_and_who_asked() {
        let label = |kind, executable, platform, caller| {
            spawn_span_label(kind, executable, platform, caller)
        };
        let (cli, exec) = (SpawnKind::Cli, SpawnKind::Exec);
        for (actual, expected) in [
            (
                label(
                    cli,
                    r"C:\Program Files\Git\cmd\git.exe",
                    Platform::Windows,
                    None,
                ),
                "cli:spawn:git",
            ),
            (
                label(
                    cli,
                    r"C:\Users\dev\AppData\Roaming\npm\claude.cmd",
                    Platform::Windows,
                    None,
                ),
                "cli:spawn:claude",
            ),
            (
                label(exec, "/usr/bin/gh", Platform::Linux, None),
                "exec:spawn:gh",
            ),
            (label(cli, "", Platform::Linux, None), "cli:spawn"),
            (
                label(
                    exec,
                    "/usr/bin/git",
                    Platform::Linux,
                    Some("getBranchSummary<summarizeBranch"),
                ),
                "exec:spawn:git:getBranchSummary<summarizeBranch",
            ),
        ] {
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn a_program_with_no_whole_path_is_told_by_its_name() {
        assert_programs(
            &own(LINUX_APP, Platform::Linux),
            &[
                ("kangentic", true),
                ("Kangentic", true),
                ("kangentic.exe", true),
                ("codex", false),
                ("./kangentic", true),
                ("../bin/kangentic", true),
                ("bin/kangentic", true),
                ("./codex", false),
                ("./kangentic/codex", false),
            ],
        );
        assert_programs(
            &own(WINDOWS_APP, Platform::Windows),
            &[
                ("Kangentic", true),
                ("./Kangentic.exe", true),
                (r"..\Kangentic.exe", true),
                (r".\kangentic", true),
                (r".\codex.exe", false),
                (r"..\Kangentic\codex.exe", false),
            ],
        );
    }

    #[test]
    fn a_whole_path_is_told_by_the_path_alone() {
        assert_programs(
            &own(LINUX_APP, Platform::Linux),
            &[
                (LINUX_APP, true),
                ("/usr/bin/kangentic", false),
                ("/opt/kangentic/bin/kangentic", false),
                ("/opt/kangentic/bin/codex", false),
            ],
        );
        assert_programs(
            &own(WINDOWS_APP, Platform::Windows),
            &[
                (WINDOWS_APP, true),
                (r"c:\program files\kangentic\KANGENTIC.EXE", true),
                (r"C:\Program Files\Kangentic\Kangentic", true),
                (r"C:\Other\Kangentic.exe", false),
                (r"C:\Other\Kangentic", false),
            ],
        );
        assert_programs(
            &own("/opt/Kangentic/kangentic.exe", Platform::Linux),
            &[
                ("/opt/Kangentic/kangentic", false),
                ("/opt/Kangentic/kangentic.exe", true),
            ],
        );
        let app = "/Applications/Kangentic.app/Contents/MacOS/Kangentic";
        let other_case = "/applications/kangentic.app/Contents/MacOS/Kangentic";
        assert!(own(app, Platform::MacOs).is_program(other_case));
        assert!(!own(app, Platform::Linux).is_program(other_case));
    }

    #[test]
    fn a_line_is_told_by_the_name_of_its_program() {
        assert_lines(
            &own(LINUX_APP, Platform::Linux),
            &[
                (r#""/opt/kangentic/bin/codex" --version"#, false),
                ("/opt/kangentic/bin/codex --version", false),
                (r#""/opt/Kangentic/kangentic" --version"#, true),
                ("/opt/Kangentic/kangentic --version", true),
                ("kangentic --help", true),
                (r#""/usr/local/bin/Kangentic" --help"#, true),
                ("'/opt/Kangentic/kangentic' --version", true),
                ("'/opt/Kangentic app/bin/codex' --version", false),
                ("'/opt/a' '/opt/Kangentic/kangentic' --version", false),
            ],
        );
        assert_lines(
            &own(WINDOWS_APP, Platform::Windows),
            &[
                (r#""C:\Program Files\Kangentic\Kangentic" --version"#, true),
                ("Kangentic --help", true),
                (r#""C:\Program Files\Kangentic\bin\codex" --version"#, false),
            ],
        );
        let apostrophe = own("/opt/Kangentic/o'brien", Platform::Linux);
        assert_lines(
            &apostrophe,
            &[(r"'/opt/Kangentic/o'\''brien' --version", true)],
        );
    }

    #[test]
    fn the_main_program_counts_beside_the_one_that_runs() {
        let helper = "/opt/Kangentic.app/Contents/Frameworks/Kangentic Helper";
        let with_main = |main: Option<&str>| {
            let main = main.map(str::to_owned);
            OwnExecutables::new(
                helper.to_owned(),
                main,
                Platform::MacOs,
                Arc::new(SystemFiles),
            )
        };
        assert!(with_main(Some(LINUX_APP)).is_program("kangentic"));
        assert!(!with_main(None).is_program("kangentic"));
        assert_eq!(with_main(Some(LINUX_APP)).candidates, [helper, LINUX_APP]);
        assert_eq!(with_main(Some("")).candidates, [helper]);
        assert_eq!(with_main(Some(helper)).candidates, [helper]);
    }

    /// A folder is linked rather than the program, because Windows lets anyone do that.
    // runs-here: on Windows cmd makes one link between two folders of the test, and ends.
    #[test]
    fn a_link_to_the_program_is_the_program_once_it_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let real = folder.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = folder.path().join("link");
        link_folder(&real, &link);
        let app = real.join("Kangentic");
        let own = own(app.to_str().unwrap(), Platform::current());
        let requested = link.join("Kangentic");
        let requested = requested.to_str().unwrap();

        assert!(!own.is_program(requested));
        std::fs::write(&app, "").unwrap();
        std::fs::write(real.join("codex"), "").unwrap();
        assert!(own.is_program(requested));
        assert!(!own.is_program(link.join("codex").to_str().unwrap()));
    }

    #[cfg(unix)]
    fn link_folder(real: &std::path::Path, link: &std::path::Path) {
        std::os::unix::fs::symlink(real, link).unwrap();
    }

    /// Only `mklink` makes the kind of link that needs no rights.
    #[cfg(windows)]
    fn link_folder(real: &std::path::Path, link: &std::path::Path) {
        let made = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .args([link, real])
            .output()
            .unwrap();
        assert!(made.status.success());
    }
}

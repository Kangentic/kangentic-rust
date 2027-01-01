//! Linux: the package manager installs the package while the app runs, as root. The first program that can ask for the password
//! in a window does so.

use std::path::Path;

use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_startup::updater::quote_shell_path;

use super::{Ended, Programs};
use crate::fault::Fault;

/// Names another package manager, to try each of them on one computer.
const MANAGER_VARIABLE: &str = "ELECTRON_BUILDER_LINUX_PACKAGE_MANAGER";

/// The kinds of packages a release has. A package says which one it is, in the file `package-type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxPackage {
    Deb,
    Rpm,
}

impl LinuxPackage {
    /// Reads the file `package-type`. `None` for an app that no package manager installed.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        match text.trim() {
            "deb" => Some(Self::Deb),
            "rpm" => Some(Self::Rpm),
            _ => None,
        }
    }

    #[must_use]
    pub const fn ending(self) -> &'static str {
        match self {
            Self::Deb => "deb",
            Self::Rpm => "rpm",
        }
    }

    const fn managers(self) -> &'static [&'static str] {
        match self {
            Self::Deb => &["dpkg", "apt"],
            Self::Rpm => &["zypper", "dnf", "yum", "rpm"],
        }
    }
}

pub(super) fn install(
    programs: &dyn Programs,
    package: LinuxPackage,
    title: &str,
    file: &Path,
) -> Result<(), Fault> {
    if package == LinuxPackage::Deb && !programs.has("dpkg") && !programs.has("apt") {
        let message = "Neither dpkg nor apt command found. Cannot install .deb package.";
        return Err(Fault::new(message));
    }
    let manager = manager(programs, package);
    let as_root = |words: &[&str], file: Option<&Path>| run_as_root(programs, title, words, file);
    let file = Some(file);
    match &*manager {
        "dpkg" => as_root(&["dpkg", "-i"], file).or_else(|fault| {
            tracing::warn!("[UPDATER] {fault}. apt-get looks for what the package needs");
            as_root(&["apt-get", "install", "-f", "-y"], None)
        }),
        "apt" => {
            let words = [
                "apt",
                "install",
                "-y",
                "--allow-unauthenticated",
                "--allow-downgrades",
                "--allow-change-held-packages",
            ];
            as_root(&words, file)
        }
        "zypper" => {
            let words = [
                "zypper",
                "--non-interactive",
                "--no-refresh",
                "install",
                "--allow-unsigned-rpm",
                "-f",
            ];
            as_root(&words, file)
        }
        "dnf" => as_root(&["dnf", "install", "--nogpgcheck", "-y"], file),
        "yum" => as_root(&["yum", "install", "--nogpgcheck", "-y"], file),
        "rpm" => {
            let words = ["rpm", "-Uvh", "--replacepkgs", "--replacefiles", "--nodeps"];
            as_root(&words, file)
        }
        other => Err(Fault::new(format!("Package manager {other} not supported"))),
    }
}

fn manager(programs: &dyn Programs, package: LinuxPackage) -> String {
    let named = programs.variable(MANAGER_VARIABLE).unwrap_or_default();
    let named = named.trim();
    let all = package.managers();
    let is_of_name = |letter: char| letter.is_ascii_alphanumeric() || "_-".contains(letter);
    let looked_for = if named.is_empty() {
        all
    } else if named.chars().all(is_of_name) {
        &[named][..]
    } else {
        tracing::warn!("[UPDATER] {MANAGER_VARIABLE} names no program, so it is passed over");
        all
    };
    let found = looked_for.iter().find(|name| programs.has(name));
    // Without any, the first one fails and says so.
    (*found.unwrap_or(&all[0])).to_owned()
}

fn run_as_root(
    programs: &dyn Programs,
    title: &str,
    words: &[&str],
    file: Option<&Path>,
) -> Result<(), Fault> {
    let texts = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    let mut command: Vec<String> = texts(words);
    if programs.user() == 0 {
        command.extend(file.map(|file| file.to_string_lossy().into_owned()));
        let program = command.remove(0);
        return ended_by(programs, &program, &command);
    }
    command.extend(file.map(|file| quote_shell_path(&file.to_string_lossy())));
    let command = command.join(" ");
    let asks = ["gksudo", "kdesudo", "pkexec", "beesu"];
    let asks = asks.into_iter().find(|name| programs.has(name));
    let asks = asks.unwrap_or("sudo");
    let why = format!("{title} would like to update");
    let mut arguments: Vec<String> = match asks {
        "gksudo" => texts(&["--message", &why]),
        "kdesudo" => texts(&["--comment", &why, "-c"]),
        "pkexec" => texts(&["--disable-internal-agent"]),
        _ => Vec::new(),
    };
    if matches!(asks, "pkexec" | "sudo") {
        arguments.extend(texts(&["/bin/bash", "-c", &command]));
    } else {
        // These take one text, and take it apart themselves.
        arguments.push(format!("/bin/bash -c {}", quote_shell_path(&command)));
    }
    ended_by(programs, asks, &arguments)
}

fn ended_by(programs: &dyn Programs, name: &str, arguments: &[String]) -> Result<(), Fault> {
    tracing::info!("[UPDATER] Executing: {name}");
    let ended = match programs.run(name, arguments) {
        // As a shell tells it.
        Err(error) if is_not_found(&error) => Ended {
            code: Some(127),
            errors: format!("{name}: not found"),
            ..Ended::default()
        },
        ended => {
            ended.map_err(|error| Fault::of_system(&format!("Cannot start {name}"), &error))?
        }
    };
    match ended.code {
        Some(0) => Ok(()),
        Some(code) => {
            tracing::error!("[UPDATER] {}", ended.errors.trim());
            Err(Fault::new(format!(
                "Command {name} exited with code {code}"
            )))
        }
        None => Err(Fault::new(format!("Command {name} was ended by a signal"))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::fake::FakePrograms;
    use super::super::{After, Installer};
    use super::*;
    use crate::download::CheckedFile;

    const FILE: &str = "/home/dev/.cache/app-updater/pending/app_2_amd64.deb";

    fn with(names: &[&'static str]) -> FakePrograms {
        FakePrograms {
            has: names.iter().copied().collect::<HashSet<_>>(),
            user: 1000,
            ..FakePrograms::default()
        }
    }

    fn ending(name: &'static str, code: i32, programs: FakePrograms) -> FakePrograms {
        let ended = Ended {
            code: Some(code),
            ..Ended::default()
        };
        FakePrograms {
            ends: [(name, ended)].into(),
            ..programs
        }
    }

    fn installed(programs: &FakePrograms, package: LinuxPackage) -> Result<(), Fault> {
        install(programs, package, "The App", Path::new(FILE))
    }

    #[test]
    fn each_package_manager_gets_its_own_words() {
        let deb = |names: &[&'static str]| {
            let programs = with(names);
            installed(&programs, LinuxPackage::Deb).unwrap();
            programs.asked()
        };
        let pkexec = "pkexec|--disable-internal-agent|/bin/bash|-c";
        assert_eq!(
            deb(&["pkexec", "apt", "dpkg"]),
            [format!("{pkexec}|dpkg -i {FILE}")]
        );
        let apt = "apt install -y --allow-unauthenticated --allow-downgrades --allow-change-held-packages";
        assert_eq!(deb(&["pkexec", "apt"]), [format!("{pkexec}|{apt} {FILE}")]);

        for (name, command) in [
            (
                "zypper",
                "zypper --non-interactive --no-refresh install --allow-unsigned-rpm -f",
            ),
            ("dnf", "dnf install --nogpgcheck -y"),
            ("yum", "yum install --nogpgcheck -y"),
            ("rpm", "rpm -Uvh --replacepkgs --replacefiles --nodeps"),
        ] {
            let programs = with(&["pkexec", name, "rpm"]);
            installed(&programs, LinuxPackage::Rpm).unwrap();
            assert_eq!(programs.asked(), [format!("{pkexec}|{command} {FILE}")]);
        }
    }

    #[test]
    fn the_first_program_that_can_ask_for_a_password_does() {
        let asked = |names: &[&'static str], user| {
            let programs = FakePrograms {
                user,
                ..with(names)
            };
            installed(&programs, LinuxPackage::Rpm).unwrap();
            programs.asked().remove(0)
        };
        let command = format!("rpm -Uvh --replacepkgs --replacefiles --nodeps {FILE}");
        assert_eq!(
            asked(&["rpm", "beesu", "gksudo", "pkexec"], 1000),
            format!("gksudo|--message|The App would like to update|/bin/bash -c '{command}'")
        );
        assert_eq!(
            asked(&["rpm", "kdesudo", "pkexec"], 1000),
            format!("kdesudo|--comment|The App would like to update|-c|/bin/bash -c '{command}'")
        );
        assert_eq!(
            asked(&["rpm", "beesu"], 1000),
            format!("beesu|/bin/bash -c '{command}'")
        );
        assert_eq!(
            asked(&["rpm"], 1000),
            format!("sudo|/bin/bash|-c|{command}")
        );
        assert_eq!(asked(&["rpm", "pkexec"], 0), command.replace(' ', "|"));
    }

    #[test]
    fn a_folder_with_a_strange_name_stays_one_word() {
        let programs = with(&["pkexec", "dpkg"]);
        let file = Path::new("/home/dev one/it's; rm -rf ~/a.deb");
        install(&programs, LinuxPackage::Deb, "The App", file).unwrap();
        let asked = programs.asked().remove(0);
        let quoted = r"dpkg -i '/home/dev one/it'\''s; rm -rf ~/a.deb'";
        assert!(asked.ends_with(&format!("|-c|{quoted}")), "{asked}");
    }

    #[test]
    fn dpkg_that_misses_a_library_is_helped_by_apt() {
        let programs = ending("pkexec", 1, with(&["pkexec", "dpkg"]));
        let failed = installed(&programs, LinuxPackage::Deb).unwrap_err();
        assert_eq!(failed.message, "Command pkexec exited with code 1");
        let asked = programs.asked();
        assert_eq!(asked.len(), 2);
        assert!(asked[1].ends_with("|apt-get install -f -y"), "{asked:?}");

        let missing = Ended {
            code: Some(1),
            ..Ended::default()
        };
        let command = format!("dpkg -i {FILE}");
        let programs = FakePrograms {
            ends_for: Some((Box::leak(command.into_boxed_str()), missing)),
            ..with(&["pkexec", "dpkg"])
        };
        installed(&programs, LinuxPackage::Deb).unwrap();
        assert_eq!(programs.asked().len(), 2);
    }

    /// The updater knows a closed prompt by these words.
    #[test]
    fn a_closed_prompt_is_told_in_the_words_the_updater_knows() {
        let programs = ending("pkexec", 126, with(&["pkexec", "rpm"]));
        let failed = installed(&programs, LinuxPackage::Rpm).unwrap_err();
        assert_eq!(failed.message, "Command pkexec exited with code 126");
        let killed = FakePrograms {
            ends: [("pkexec", Ended::default())].into(),
            ..with(&["pkexec", "rpm"])
        };
        assert!(installed(&killed, LinuxPackage::Rpm).is_err());
        let none = installed(&with(&["pkexec"]), LinuxPackage::Deb).unwrap_err();
        assert!(
            none.message
                .starts_with("Neither dpkg nor apt command found")
        );
    }

    #[test]
    fn somebody_can_name_the_package_manager() {
        let named = |name| FakePrograms {
            variables: [(MANAGER_VARIABLE, name)].into(),
            ..with(&["dnf", "rpm", "pacman"])
        };
        assert_eq!(manager(&named(" rpm "), LinuxPackage::Rpm), "rpm");
        assert_eq!(manager(&named("a; b"), LinuxPackage::Rpm), "dnf");
        assert_eq!(manager(&with(&[]), LinuxPackage::Rpm), "zypper");
        // One that is not there is no reason to look for others.
        assert_eq!(manager(&named("yum"), LinuxPackage::Rpm), "zypper");
        assert!(installed(&named("pacman"), LinuxPackage::Rpm).is_err());
    }

    #[test]
    fn a_program_that_is_not_there_ends_as_a_shell_says_it() {
        let programs = FakePrograms {
            misses: true,
            ..with(&["dnf"])
        };
        let failed = installed(&programs, LinuxPackage::Rpm).unwrap_err();
        assert_eq!(failed.message, "Command sudo exited with code 127");
    }

    #[test]
    fn the_app_starts_itself_again() {
        let programs = with(&["pkexec", "dpkg"]);
        let installer = Installer::Linux {
            package: LinuxPackage::Deb,
            title: "The App".to_owned(),
        };
        assert_eq!(installer.ending(), "deb");
        let file = CheckedFile::of_test(Path::new(FILE));
        let ready = installer.prepare(&programs, &file).unwrap();
        let in_sight = installer.install_in_sight(&programs, &ready).unwrap_err();
        assert_eq!(
            in_sight.to_string(),
            "No update is installed at a start here"
        );
        assert!(
            programs.asked().is_empty(),
            "nobody is asked for a password"
        );
        let after = installer.install(&programs, &ready, true).unwrap();
        assert_eq!(after, After::StartsAgain);
        assert_eq!(LinuxPackage::read("deb\n"), Some(LinuxPackage::Deb));
        assert_eq!(LinuxPackage::read("rpm"), Some(LinuxPackage::Rpm));
        assert_eq!(LinuxPackage::read("AppImage"), None);
    }
}

//! The command that installs a downloaded package by hand (`updater-linux-command.ts`), for a Linux where nothing can
//! ask for the password in a window.

use kangentic_agent_common::Platform;

const BIN_FOLDERS: [&str; 5] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin", "/usr/local/bin"];

/// Whether the system has a program, by looking where the system keeps them. `is_file` follows links.
pub fn has_system_command(name: &str, is_file: impl Fn(&str) -> bool) -> bool {
    BIN_FOLDERS
        .iter()
        .any(|folder| is_file(&Platform::Linux.join(&[folder, name])))
}

/// `quoteShellPath(filePath)`
#[must_use]
pub fn quote_shell_path(path: &str) -> String {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_./+-".contains(&byte);
    if !path.is_empty() && path.bytes().all(is_plain) {
        return path.to_owned();
    }
    format!("'{}'", path.replace('\'', r"'\''"))
}

/// `linuxInstallCommand(downloadedFile, hasCommand)`: with the first program the system has for the package.
pub fn linux_install_command(
    downloaded_file: &str,
    has_command: impl Fn(&str) -> bool,
) -> Option<String> {
    let extension = Platform::Linux.extname(downloaded_file).to_lowercase();
    let installers: &[(&str, &str)] = match extension.as_str() {
        ".deb" => &[("apt", "apt install"), ("dpkg", "dpkg -i")],
        ".rpm" => &[
            ("dnf", "dnf install"),
            ("zypper", "zypper install"),
            ("yum", "yum install"),
        ],
        _ => &[],
    };
    let (_, command) = installers.iter().find(|(name, _)| has_command(name))?;
    Some(format!(
        "sudo {command} {}",
        quote_shell_path(downloaded_file)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn writes_the_command_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "linux-install-command") {
            let commands: Vec<String> = case.argument(1);
            let has_command = |name: &str| commands.iter().any(|command| command == name);
            case.assert_returns(&linux_install_command(
                &case.argument::<String>(0),
                has_command,
            ));
        }
    }

    #[test]
    fn looks_in_the_folders_of_the_system() {
        assert!(has_system_command("apt", |path| path == "/usr/local/bin/apt"));
        assert!(!has_system_command("apt", |path| path == "/opt/bin/apt"));
    }
}

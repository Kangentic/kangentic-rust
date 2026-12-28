//! Which program a crash dump may name. A program an installer put there has a public name. Any other
//! may be the user's own work, so it goes out as `user-binary`.

pub const USER_BINARY_MODULE: &str = "user-binary";
pub const UNKNOWN_MODULE: &str = "unknown";

const SYSTEM_INSTALL_ROOTS: &[&str] = &[
    "/system/",
    "/bin/",
    "/sbin/",
    "/library/",
    "/applications/",
    "/usr/",
    "/opt/",
    "/nix/store/",
    "/snap/",
    "/windows/",
    "/program files/",
    "/program files (x86)/",
];

const HOME_INSTALL_FOLDERS: &[&str] = &[
    ".cargo/bin/",
    ".rustup/",
    "go/bin/",
    ".local/bin/",
    ".local/share/",
    ".bun/",
    ".deno/",
    ".volta/",
    ".nvm/",
    ".fnm/",
    ".asdf/",
    ".pyenv/",
    ".rbenv/",
    ".sdkman/",
    ".npm/",
    ".dotnet/",
    ".nix-profile/",
    "library/pnpm/",
    ".cache/puppeteer/",
    ".cache/ms-playwright/",
    "library/caches/ms-playwright/",
    "applications/",
    "appdata/local/programs/",
];

/// The part after the last separator of either kind.
#[must_use]
pub fn module_basename(module_path: &str) -> &str {
    module_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(module_path)
}

/// Lower case with forward slashes, and no drive or long-path prefix.
fn normalize_module_path(module_path: &str) -> String {
    let path = module_path.replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let path = match path.as_bytes() {
        [drive, b':', b'/', ..] if drive.is_ascii_alphabetic() => &path[2..],
        _ => path,
    };
    path.to_lowercase()
}

/// What follows the home folder of a path inside one.
fn under_home(path: &str) -> Option<&str> {
    let in_users = |root: &str| {
        let (user, rest) = path.strip_prefix(root)?.split_once('/')?;
        (!user.is_empty()).then_some(rest)
    };
    in_users("/users/")
        .or_else(|| in_users("/home/"))
        .or_else(|| path.strip_prefix("/root/"))
        .or_else(|| path.strip_prefix("/var/root/"))
}

fn is_installed_by_installer(path: &str) -> bool {
    SYSTEM_INSTALL_ROOTS
        .iter()
        .any(|root| path.starts_with(root))
        || path.contains("/node_modules/")
        || under_home(path).is_some_and(|rest| {
            HOME_INSTALL_FOLDERS
                .iter()
                .any(|folder| rest.starts_with(folder))
        })
}

/// The name a report gives the program at this path.
#[must_use]
pub fn reportable_module_name(main_module_path: Option<&str>) -> &str {
    let Some(path) = main_module_path.filter(|path| !module_basename(path).is_empty()) else {
        return UNKNOWN_MODULE;
    };
    if is_installed_by_installer(&normalize_module_path(path)) {
        module_basename(path)
    } else {
        USER_BINARY_MODULE
    }
}

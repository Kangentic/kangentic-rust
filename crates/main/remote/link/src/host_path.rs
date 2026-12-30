//! Paths on the host, which is Linux whatever this computer is. So these are text functions, not `std::path`.

/// `path.isAbsolute`
#[must_use]
pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

/// `path.resolve(folder, path)`, for a folder that is absolute.
#[must_use]
pub fn resolve(folder: &str, path: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    let folder = if is_absolute(path) { "" } else { folder };
    for name in folder.split('/').chain(path.split('/')) {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    format!("/{}", names.join("/"))
}

/// `path.join(folder, name)`, for a resolved folder and one name in it.
#[must_use]
pub fn join(folder: &str, name: &str) -> String {
    let folder = folder.strip_suffix('/').unwrap_or(folder);
    format!("{folder}/{name}")
}

/// `path.basename`
#[must_use]
pub fn base_name(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rfind('/').map_or(path, |slash| &path[slash + 1..])
}

/// `path.dirname`
#[must_use]
pub fn folder_of(path: &str) -> &str {
    let named = path.trim_end_matches('/');
    match named.rfind('/') {
        Some(slash) => match named[..slash].trim_end_matches('/') {
            "" => "/",
            folder => folder,
        },
        None if path.starts_with('/') => "/",
        None => ".",
    }
}

/// Whether a resolved path is the folder itself or lies below it.
#[must_use]
pub fn is_beneath(folder: &str, path: &str) -> bool {
    match path.strip_prefix(folder) {
        Some(rest) => rest.is_empty() || folder == "/" || rest.starts_with('/'),
        None => false,
    }
}

#[cfg(test)]
mod bare_names {
    use super::*;

    /// As `path.posix.dirname` of Node answers.
    #[test]
    fn a_name_with_no_folder_is_in_the_one_it_stands_in() {
        assert_eq!(folder_of("notes.txt"), ".");
    }
}

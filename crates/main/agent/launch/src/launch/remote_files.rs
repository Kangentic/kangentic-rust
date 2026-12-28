//! Which files of an agent go along to a host it runs on.

/// Paths with `/` between their folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFileDeclaration {
    /// Under the user's home folder.
    pub home: &'static [&'static str],
    /// Under the project's folder.
    pub project: &'static [&'static str],
    /// Those of the paths that hold something secret.
    pub private: &'static [&'static str],
}

pub const NO_REMOTE_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
    home: &[],
    project: &[],
    private: &[],
};

/// Whether a path stays under the folder it is put on.
#[must_use]
pub fn is_plain_relative_path(relative: &str) -> bool {
    !relative.contains('\\')
        && relative
            .split('/')
            .all(|part| !part.is_empty() && part != "..")
}

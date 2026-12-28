//! `git-file-pointer.ts`

use std::sync::LazyLock;

use regex::Regex;

use crate::pattern;
use kangentic_shared_domain::js::SPACE;

/// JavaScript's line ends. The original's `^` and `$` stop at each of them.
const LINE_END: &str = r"\n\r\u{2028}\u{2029}";

static POINTER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        "(?:^|[{LINE_END}])gitdir:{SPACE}*([^{LINE_END}]+?){SPACE}*(?:$|[{LINE_END}])"
    ))
});

/// `gitDirPointerIn(gitFileText)`: the folder the `gitdir:` line of a `.git` file names.
#[must_use]
pub fn git_dir_pointer_in(git_file_text: &str) -> Option<&str> {
    let found = POINTER.captures(git_file_text)?;
    found.get(1).map(|pointer| pointer.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_line_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "git-dir-pointer-in")
        {
            case.assert_returns(&git_dir_pointer_in(&case.argument::<String>(0)));
        }
    }
}

//! Where `execvp` looks for a program. The look itself happens between `fork` and `exec`, where nothing may be
//! allocated, so the places are listed before.

use kangentic_agent_common::shared::child_env::Environment;

/// The search path of a program that has none.
const DEFAULT_PATH: &str = if cfg!(target_os = "macos") {
    "/usr/bin:/bin"
} else {
    "/bin:/usr/bin"
};

/// What stands before a program in the current folder. A script sees it as its own name.
const HERE: &str = if cfg!(target_os = "macos") { "./" } else { "" };

/// The files to try, in order. An empty folder in `PATH` is the current one.
pub fn exec_candidates(file: &str, env: &Environment) -> Vec<String> {
    if file.contains('/') {
        return vec![file.to_owned()];
    }
    let path = env.get("PATH").map_or(DEFAULT_PATH, String::as_str);
    path.split(':')
        .map(|folder| match folder {
            "" => format!("{HERE}{file}"),
            folder => format!("{folder}/{file}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_path(path: &str) -> Environment {
        [("PATH".to_owned(), path.to_owned())].into_iter().collect()
    }

    #[test]
    fn a_path_is_taken_as_it_is() {
        for file in ["/bin/zsh", "./tool", "bin/tool"] {
            assert_eq!(exec_candidates(file, &with_path("/usr/bin")), [file]);
        }
    }

    #[test]
    fn a_name_is_tried_in_each_folder_of_the_path_it_starts_with() {
        let here = if cfg!(target_os = "macos") {
            "./zsh"
        } else {
            "zsh"
        };
        assert_eq!(
            exec_candidates("zsh", &with_path("/opt/bin::/bin")),
            ["/opt/bin/zsh", here, "/bin/zsh"]
        );
        assert_eq!(exec_candidates("zsh", &Environment::default()).len(), 2);
    }
}

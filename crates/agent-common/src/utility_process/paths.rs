//! `utility-process/paths.ts`

/// `unpacked(path)`: where a packaged Electron build keeps a file that has to be a real one. `is_packaged` is
/// `app.isPackaged`.
#[must_use]
pub fn unpacked(absolute_path: &str, is_packaged: bool) -> String {
    if is_packaged {
        absolute_path.replacen("app.asar", "app.asar.unpacked", 1)
    } else {
        absolute_path.to_owned()
    }
}

/// The cases of `tests/unit/utility-process-paths.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_the_first_archive_of_a_packaged_path_only() {
        let cases = [
            (
                "C:/repo/.vite/build/dictation-worker.js",
                false,
                "C:/repo/.vite/build/dictation-worker.js",
            ),
            (
                "C:/app/resources/app.asar/dictation-worker.js",
                true,
                "C:/app/resources/app.asar.unpacked/dictation-worker.js",
            ),
            (
                "C:/app/resources/plain-dir/dictation-worker.js",
                true,
                "C:/app/resources/plain-dir/dictation-worker.js",
            ),
            (
                "C:/app.asar/nested/app.asar/worker.js",
                true,
                "C:/app.asar.unpacked/nested/app.asar/worker.js",
            ),
        ];
        for (path, is_packaged, expected) in cases {
            assert_eq!(unpacked(path, is_packaged), expected);
        }
    }
}

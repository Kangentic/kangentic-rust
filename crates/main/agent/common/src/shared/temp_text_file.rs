//! `temp-text-file.ts`

use std::io;
use std::sync::Arc;

use crate::files::Files;
use crate::{Platform, blocking};

/// Takes the folder away when the work ends, and also when its caller stops waiting for it.
struct RemovedAtTheEnd {
    files: Arc<dyn Files>,
    directory: String,
}

impl Drop for RemovedAtTheEnd {
    fn drop(&mut self) {
        // The original ignores a failure too: what is left is one small file among the temporary ones.
        let _ = self.files.remove_tree(&self.directory);
    }
}

/// `withTempTextFile(text, run)`: runs `run` with the path of a new file that holds `text`, and removes the
/// file afterwards. `temp_directory` is the system's folder for temporary files.
///
/// # Errors
/// When the file cannot be written, and with whatever `run` fails with.
pub async fn with_temp_text_file<T, E, Run>(
    files: Arc<dyn Files>,
    temp_directory: &str,
    text: &str,
    run: impl FnOnce(String) -> Run,
) -> Result<T, E>
where
    E: From<io::Error>,
    Run: Future<Output = Result<T, E>>,
{
    let platform = Platform::current();
    let prefix = platform.join(&[temp_directory, "kangentic-text-"]);
    let text = text.to_owned();
    let made = blocking(move || -> io::Result<_> {
        let folder = RemovedAtTheEnd {
            directory: files.create_temp_directory(&prefix)?,
            files,
        };
        let file_path = platform.join(&[&folder.directory, "text.txt"]);
        folder.files.write(&file_path, text.as_bytes())?;
        Ok((folder, file_path))
    });
    let (folder, file_path) = made.await?;
    let answer = run(file_path).await;
    blocking(move || drop(folder)).await;
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::SystemFiles;

    #[tokio::test]
    async fn holds_the_text_during_the_run_and_is_gone_after_it() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap();
        for fails in [false, true] {
            let mut seen = String::new();
            let result: Result<u8, io::Error> = with_temp_text_file(
                Arc::new(SystemFiles),
                root,
                "un \u{e9}t\u{e9} \u{1f600}\r\n",
                |path| {
                    seen = std::fs::read_to_string(path).unwrap();
                    async move {
                        if fails {
                            Err(io::Error::other("no"))
                        } else {
                            Ok(1)
                        }
                    }
                },
            )
            .await;
            assert_eq!(result.is_err(), fails);
            assert_eq!(seen, "un \u{e9}t\u{e9} \u{1f600}\r\n");
            assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
        }
    }
}

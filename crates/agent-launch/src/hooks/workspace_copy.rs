use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;

/// Copies the hook program to `<directory>/.kangentic/<copy_name>` and gives the copy's path, for a CLI whose
/// hook commands take only bare words: such a command names the copy from the folder the hook runs in. A copy
/// with the same bytes is left alone, so an update of the app replaces it and nothing else does.
///
/// The original has a copy for each script, and refuses a name its cleanup would not know. One copy does the
/// work of all of them, and every command says which script it means, so any name is known here.
///
/// # Errors
/// When the program cannot be read, or the copy not written.
pub fn copy_hook_program_into(
    files: &dyn Files,
    platform: Platform,
    program: &str,
    directory: &str,
    copy_name: &str,
) -> io::Result<String> {
    let copy = platform.join(&[directory, ".kangentic", copy_name]);
    if is_same_file(files, program, &copy)? {
        return Ok(copy);
    }
    files.create_directories(&platform.dirname(&copy))?;
    if let Err(error) = files.copy(program, &copy) {
        // Windows does not write over a program that runs, and a script could be replaced at any time. It lets
        // such a program move, and the hook that runs goes on from there.
        if !platform.is_windows() || files.rename(&copy, &format!("{copy}.old")).is_err() {
            return Err(error);
        }
        files.copy(program, &copy)?;
    }
    Ok(copy)
}

fn is_same_file(files: &dyn Files, program: &str, copy: &str) -> io::Result<bool> {
    let Ok(copy) = files.read(copy) else {
        return Ok(false);
    };
    files.read(program).map(|program| program == copy)
}

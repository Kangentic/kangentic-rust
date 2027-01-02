use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use uuid::Uuid;

/// Copies the hook program to `<directory>/.kangentic/<copy_name>` and gives the copy's path, for a CLI whose
/// hook commands take only bare words: such a command names the copy from the folder the hook runs in. A copy
/// with the same bytes is left alone, so an update of the app replaces it and nothing else does.
///
/// The copy may run at the time, which a script never minded. Linux does not write into a program that runs, so
/// the new copy is made beside the old one and takes its place in one step.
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
    copy_program_to(files, platform, program, &copy)?;
    Ok(copy)
}

/// Has `copy` hold the bytes of `program`, also while the copy runs. One that does already is left alone.
///
/// # Errors
/// When the program cannot be read, or the copy not written. Then a copy that was there is there still.
pub fn copy_program_to(
    files: &dyn Files,
    platform: Platform,
    program: &str,
    copy: &str,
) -> io::Result<()> {
    if is_same_file(files, program, copy)? {
        return Ok(());
    }
    files.create_directories(&platform.dirname(copy))?;
    // Two sessions of one folder may start at once.
    let fresh = format!("{copy}.{}", Uuid::new_v4().simple());
    let placed = files
        .copy(program, &fresh)
        .and_then(|()| put_in_place(files, platform, &fresh, copy));
    if let Err(error) = placed {
        // Often there is none to remove.
        let _ = files.remove_file(&fresh);
        return Err(error);
    }
    Ok(())
}

fn put_in_place(files: &dyn Files, platform: Platform, fresh: &str, copy: &str) -> io::Result<()> {
    let Err(error) = files.rename(fresh, copy) else {
        return Ok(());
    };
    // Windows does not replace a program that runs. It lets such a program move, and the hook that runs goes on
    // from there.
    let old = format!("{copy}.old");
    if !platform.is_windows() || files.rename(copy, &old).is_err() {
        return Err(error);
    }
    files.rename(fresh, copy).inspect_err(|_| {
        // The hooks of a running session name the copy, so an old one is better than none. When this fails too, the next
        // start makes a new copy, and the caller hears the first error.
        let _ = files.rename(&old, copy);
    })
}

fn is_same_file(files: &dyn Files, program: &str, copy: &str) -> io::Result<bool> {
    let Ok(copy) = files.read(copy) else {
        return Ok(false);
    };
    files.read(program).map(|program| program == copy)
}

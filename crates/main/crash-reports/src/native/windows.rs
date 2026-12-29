//! Windows: the helper opens the crashed program by its number and has the system write the dump.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::os::windows::fs::OpenOptionsExt as _;

use crash_handler::{CrashContext, ExceptionCode};
use minidump_writer::minidump_writer::MinidumpWriter;

use super::waiting::wait_for_a_crash;
use super::{CatcherError, Crashed, Helper, Raw, number};

/// The file goes when it is closed, whatever ends the helper. It has the user's texts in it.
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
/// Nobody else opens it meanwhile.
const SHARED_WITH_NOBODY: u32 = 0;

pub fn prepare(
    helper: Helper,
) -> Result<impl Fn(&CrashContext) -> bool + Send + Sync + 'static, CatcherError> {
    let tell = wait_for_a_crash(helper, |helper, context| {
        // SAFETY: the thread that crashed keeps it until this returns.
        let context = unsafe { &*context };
        let mut command = helper.command();
        command.args([
            context.thread_id.to_string(),
            context.exception_code.to_string(),
            (context.exception_pointers as usize).to_string(),
        ]);
        // A crash that cannot be written down ends like one without this crate.
        let _ = command.status();
    })?;
    Ok(move |context: &CrashContext| {
        tell(context);
        // These two are calls of the C library, which would go on when the answer is yes.
        let goes_on = [
            ExceptionCode::InvalidParameter as i32,
            ExceptionCode::Purecall as i32,
        ];
        !goes_on.contains(&context.exception_code)
    })
}

/// Rust's own never comes here. This is the one of the C library.
pub const fn is_abort(_code: i64) -> bool {
    false
}

pub fn read_crashed(
    crashed: &Crashed,
    arguments: &mut impl Iterator<Item = OsString>,
) -> Result<Raw, CatcherError> {
    let thread_id = number(arguments).ok_or(CatcherError::Arguments)?;
    let exception_code: i32 = number(arguments).ok_or(CatcherError::Arguments)?;
    let pointers: usize = number(arguments).ok_or(CatcherError::Arguments)?;
    let context = CrashContext {
        // It is read in the crashed program, and not followed here.
        exception_pointers: std::ptr::with_exposed_provenance(pointers),
        exception_code,
        process_id: crashed.process_id,
        thread_id,
    };
    Ok(Raw {
        code: exception_code.into(),
        dump: write(crashed, &context),
        let_go: Box::new(|| {}),
    })
}

fn write(crashed: &Crashed, context: &CrashContext) -> Result<Vec<u8>, CatcherError> {
    let folder = crashed.spool.folder();
    std::fs::create_dir_all(folder)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(SHARED_WITH_NOBODY)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(folder.join(format!("{}.raw", crashed.process_id)))?;
    MinidumpWriter::dump_crash_context(context, None, &mut file)
        .map_err(|error| CatcherError::Unreadable(error.to_string()))?;
    file.seek(SeekFrom::Start(0))?;
    let mut raw = Vec::new();
    file.read_to_end(&mut raw)?;
    Ok(raw)
}

//! Linux: the helper gets the registers through its input, and reads the rest of the crashed program through `ptrace`. The handler
//! allows that for as long as it runs.

use std::ffi::OsString;
use std::io::{Cursor, Read as _, Write as _};
use std::process::Stdio;

use crash_handler::CrashContext;
use minidump_writer::CrashContextExt;
use minidump_writer::minidump_writer::MinidumpWriterConfig;

use super::waiting::wait_for_a_crash;
use super::{CatcherError, Crashed, Helper, Raw};

pub fn prepare(
    helper: Helper,
) -> Result<impl Fn(&CrashContext) -> bool + Send + Sync + 'static, CatcherError> {
    let tell = wait_for_a_crash(helper, |helper, context| {
        // SAFETY: the thread that crashed keeps it until this returns.
        let context = unsafe { &*context };
        // A crash that cannot be written down ends like one without this crate.
        if let Ok(mut started) = helper.command().stdin(Stdio::piped()).spawn() {
            if let Some(mut input) = started.stdin.take() {
                // A helper that gets only a part writes no dump.
                let _ = input.write_all(context.as_bytes());
            }
            // The program ends next either way.
            let _ = started.wait();
        }
    })?;
    // The signal comes once more without the handler, so the program ends as it would have.
    Ok(move |context: &CrashContext| {
        tell(context);
        true
    })
}

pub fn is_abort(code: i64) -> bool {
    code == i64::from(libc::SIGABRT)
}

pub fn read_crashed(
    crashed: &Crashed,
    _arguments: &mut impl Iterator<Item = OsString>,
) -> Result<Raw, CatcherError> {
    let mut context = Vec::new();
    std::io::stdin().read_to_end(&mut context)?;
    let context = CrashContext::from_bytes(&context).ok_or(CatcherError::Arguments)?;
    Ok(Raw {
        code: context.siginfo.ssi_signo.into(),
        dump: write(crashed, context),
        let_go: Box::new(|| {}),
    })
}

/// The raw one stays in memory, because it has the user's texts in it.
fn write(crashed: &Crashed, context: CrashContext) -> Result<Vec<u8>, CatcherError> {
    let process_id = i32::try_from(crashed.process_id).map_err(|_| CatcherError::Arguments)?;
    let mut writer = MinidumpWriterConfig::new(process_id, context.tid);
    writer.set_crash_context(CrashContextExt { inner: context });
    writer
        .write(&mut Cursor::new(Vec::new()))
        .map_err(|error| CatcherError::Unreadable(error.to_string()))
}

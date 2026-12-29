//! macOS: a program may read another one only through a port that this one hands over. So the helper opens a mailbox under a name it
//! was told, and the crashed program sends its ports there. The handler runs on a thread of its own, so it may start programs.
//!
//! Nobody has run this yet. It compiles, and waits for somebody with a Mac.

use std::ffi::{CString, OsString};
use std::io::Cursor;
use std::thread;
use std::time::{Duration, Instant};

use crash_context::ipc::{Client, Server};
use crash_handler::CrashContext;
use minidump_writer::minidump_writer::MinidumpWriter;
use uuid::Uuid;

use super::{CatcherError, Crashed, DUMP_WITHIN, Helper, Raw};

/// `EXC_CRASH`: how the system hands over a program that called `abort`.
const EXC_CRASH: i64 = 10;
const LOOK_EVERY: Duration = Duration::from_millis(10);

pub fn prepare(
    helper: Helper,
) -> Result<impl Fn(&CrashContext) -> bool + Send + Sync + 'static, CatcherError> {
    let name = format!("kangentic-crash-{}", Uuid::new_v4().simple());
    let mailbox = CString::new(name.clone()).map_err(|_| CatcherError::Arguments)?;
    Ok(move |context: &CrashContext| {
        if let Ok(mut started) = helper.command().arg(&name).spawn() {
            let end = Instant::now() + DUMP_WITHIN;
            let client = loop {
                match Client::create(&mailbox) {
                    Ok(client) => break Some(client),
                    Err(_) if Instant::now() < end => thread::sleep(LOOK_EVERY),
                    Err(_) => break None,
                }
            };
            if let Some(client) = client {
                // A crash that cannot be written down ends like one without this crate.
                let _ = client.send_crash_context(context, Some(DUMP_WITHIN), Some(DUMP_WITHIN));
            }
            // This only takes an ended helper out of the system's list.
            let _ = started.try_wait();
        }
        false
    })
}

pub const fn is_abort(code: i64) -> bool {
    code == EXC_CRASH
}

pub fn read_crashed(
    _crashed: &Crashed,
    arguments: &mut impl Iterator<Item = OsString>,
) -> Result<Raw, CatcherError> {
    let name = arguments.next().and_then(|name| name.into_string().ok());
    let name = name
        .and_then(|name| CString::new(name).ok())
        .ok_or(CatcherError::Arguments)?;
    let unreadable = |error: crash_context::ipc::Error| CatcherError::Unreadable(error.to_string());
    let mut mailbox = Server::create(&name).map_err(unreadable)?;
    let received = mailbox
        .try_recv_crash_context(Some(DUMP_WITHIN))
        .map_err(unreadable)?;
    let mut received = received.ok_or(CatcherError::Arguments)?;
    let code = received
        .crash_context
        .exception
        .map_or(0, |exception| exception.kind.into());
    let dump = MinidumpWriter::with_crash_context(received.crash_context)
        .dump(&mut Cursor::new(Vec::new()))
        .map_err(|error| CatcherError::Unreadable(error.to_string()));
    Ok(Raw {
        code,
        dump,
        let_go: Box::new(move || {
            // It waits no longer than `DUMP_WITHIN` anyway.
            let _ = received.acker.send_ack(1, Some(DUMP_WITHIN));
        }),
    })
}

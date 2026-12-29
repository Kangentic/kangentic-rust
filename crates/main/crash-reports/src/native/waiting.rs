//! The thread that waits for a crash. See the module above.

use std::io;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::Duration;

use crash_handler::CrashContext;

use super::{DUMP_WITHIN, Helper};

const WELL: u32 = 0;
const CRASHED: u32 = 1;
const DONE: u32 = 2;
const LOOK_EVERY: Duration = Duration::from_millis(5);
/// It starts one program. The standard library would take 2 MB of addresses.
const STACK: usize = 256 * 1024;

struct Waiting {
    state: AtomicU32,
    context: AtomicPtr<CrashContext>,
    thread: OnceLock<Thread>,
}

/// Starts the thread, and gives what the crashed thread calls. `ask` starts the helper and waits for it. It gets where the context
/// of the crash is, which is good until it returns.
pub fn wait_for_a_crash(
    helper: Helper,
    ask: impl Fn(&Helper, *const CrashContext) + Send + 'static,
) -> io::Result<impl Fn(&CrashContext) + Send + Sync + 'static> {
    let waiting = Arc::new(Waiting {
        state: AtomicU32::new(WELL),
        context: AtomicPtr::default(),
        thread: OnceLock::new(),
    });
    let own = Arc::clone(&waiting);
    let sleeps = move || {
        while own.state.load(Ordering::Acquire) != CRASHED {
            thread::park();
        }
        ask(&helper, own.context.load(Ordering::Acquire));
        own.state.store(DONE, Ordering::Release);
    };
    let started = thread::Builder::new()
        .name("crash-catcher".to_owned())
        .stack_size(STACK)
        .spawn(sleeps)?;
    // Nothing set it before.
    let _ = waiting.thread.set(started.thread().clone());
    Ok(move |context: &CrashContext| {
        waiting
            .context
            .store(std::ptr::from_ref(context).cast_mut(), Ordering::Release);
        waiting.state.store(CRASHED, Ordering::Release);
        if let Some(thread) = waiting.thread.get() {
            thread.unpark();
        }
        let looks = DUMP_WITHIN.as_millis() / LOOK_EVERY.as_millis();
        for _ in 0..looks {
            if waiting.state.load(Ordering::Acquire) == DONE {
                break;
            }
            thread::sleep(LOOK_EVERY);
        }
    })
}

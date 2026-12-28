//! The stream to a host: the input and output of one `ssh` that runs the relay there.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc};
use tokio::time::sleep;

use super::ssh_run::SshTarget;
use crate::connection::{Connection, StreamEvent};
use crate::process::{
    ProgramEnv, ProgramEvent, ProgramExit, ProgramInput, ProgramStarter, ProgramStop,
    ProgramWriter, RunningProgram, StopMode,
};
use crate::protocol::resume_endpoint::LinkStream;
use crate::text::Complaints;

/// How much of what `ssh` prints on its error output is kept for the reason of its end, in UTF-16 units.
const ERROR_TAIL_UNITS: usize = 4096;

/// Pieces of output nobody has read yet. With more than these waiting, `ssh` waits too.
const UNREAD_EVENTS: usize = 64;

/// Start `ssh` and give its stream. It needs a Tokio runtime.
///
/// An `ssh` that cannot be started is a stream that fails at once, as it is in the original.
#[must_use]
pub fn open_ssh_stream(
    programs: &dyn ProgramStarter,
    target: &SshTarget,
    remote_command: &str,
    env: &ProgramEnv,
) -> Connection {
    let (events, input) = mpsc::channel(UNREAD_EVENTS);
    let runtime = Handle::current();
    let cut = Arc::new(Cut::default());
    let started =
        programs.start(target.start(target.args_for(remote_command), env, ProgramInput::Written));
    let (writer, stop) = match started {
        Ok(program) => {
            let kept = (program.input.clone(), Some(Arc::clone(&program.stop)));
            runtime.spawn(carry(program, events, Arc::clone(&cut)));
            kept
        }
        Err(error) => {
            // The channel is new, so there is room for both.
            let _ = events.try_send(StreamEvent::Failed(error.message));
            let _ = events.try_send(StreamEvent::Closed);
            (None, None)
        }
    };
    let output = SshOutput {
        writer,
        stop,
        cut,
        runtime,
    };
    Connection {
        output: Box::new(output),
        input,
    }
}

/// Tells the reading side that the stream was cut from this one.
#[derive(Default)]
struct Cut(Notify);

struct SshOutput {
    writer: Option<ProgramWriter>,
    stop: Option<Arc<dyn ProgramStop>>,
    cut: Arc<Cut>,
    runtime: Handle,
}

impl LinkStream for SshOutput {
    fn write(&mut self, bytes: Bytes) {
        if let Some(writer) = &self.writer {
            writer.write(bytes);
        }
    }

    fn queued_bytes(&self) -> usize {
        self.writer.as_ref().map_or(0, ProgramWriter::waiting_bytes)
    }

    fn end(&mut self, destroy_after: Duration) {
        if let Some(writer) = &self.writer {
            writer.end();
        }
        let (stop, cut) = (self.stop.clone(), Arc::clone(&self.cut));
        self.runtime.spawn(async move {
            sleep(destroy_after).await;
            destroy(stop.as_deref(), &cut);
        });
    }

    fn destroy(&mut self) {
        destroy(self.stop.as_deref(), &self.cut);
    }
}

fn destroy(stop: Option<&dyn ProgramStop>, cut: &Cut) {
    if let Some(stop) = stop {
        stop.stop(StopMode::TreeNow);
    }
    cut.0.notify_one();
}

/// Hand on what `ssh` prints, until it ends or the stream is cut. A reader that is gone misses the rest.
async fn carry(mut program: RunningProgram, events: mpsc::Sender<StreamEvent>, cut: Arc<Cut>) {
    let mut complaints = Complaints::new(ERROR_TAIL_UNITS);
    let reason = loop {
        let event = tokio::select! {
            biased;
            () = cut.0.notified() => break None,
            event = program.events.recv() => event,
        };
        match event {
            Some(ProgramEvent::Output(bytes)) => {
                let _ = events.send(StreamEvent::Data(bytes)).await;
            }
            Some(ProgramEvent::ErrorOutput(bytes)) => complaints.push(&bytes),
            Some(ProgramEvent::OutputEnded) => {
                let _ = events.send(StreamEvent::Ended).await;
            }
            Some(ProgramEvent::ErrorOutputEnded | ProgramEvent::Exited(_)) => {}
            Some(ProgramEvent::Closed(exit)) => {
                let how = how_it_ended(&exit);
                break Some(match complaints.end() {
                    Some(said) => format!("{how}: {said}"),
                    None => how,
                });
            }
            Some(ProgramEvent::Failed(error)) => {
                program.stop.stop(StopMode::TreeNow);
                break Some(error.message);
            }
            None => break None,
        }
    };
    if let Some(reason) = reason {
        let _ = events.send(StreamEvent::Failed(reason)).await;
    }
    let _ = events.send(StreamEvent::Closed).await;
}

pub(super) fn how_it_ended(exit: &ProgramExit) -> String {
    match exit {
        ProgramExit::Code(code) => format!("ssh exited with code {code}"),
        ProgramExit::Signal(signal) => format!("ssh was ended by {signal}"),
    }
}

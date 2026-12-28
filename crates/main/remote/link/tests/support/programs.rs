//! Programs that are never started: a test plays the program's part.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::process::{
    ProgramEvent, ProgramInput, ProgramStart, ProgramStarter, ProgramStop, ProgramWrite,
    ProgramWriter, ProgramWrites, RunningProgram, StopMode,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// A program the code under test thinks it started.
pub struct Played {
    pub start: ProgramStart,
    events: Option<mpsc::Sender<ProgramEvent>>,
    writes: Option<ProgramWrites>,
    stops: Stops,
}

#[derive(Clone, Default)]
struct Stops(Arc<Mutex<Vec<(StopMode, Instant)>>>);

impl ProgramStop for Stops {
    fn stop(&self, mode: StopMode) {
        let mut stops = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        stops.push((mode, Instant::now()));
    }
}

impl Played {
    /// The program does this. What nobody listens for any more is lost.
    pub async fn does(&self, event: ProgramEvent) {
        if let Some(events) = &self.events {
            let _ = events.send(event).await;
        }
        settle().await;
    }

    pub async fn prints(&self, text: impl AsRef<[u8]>) {
        self.does(ProgramEvent::Output(Bytes::copy_from_slice(text.as_ref())))
            .await;
    }

    pub async fn complains(&self, text: impl AsRef<[u8]>) {
        self.does(ProgramEvent::ErrorOutput(Bytes::copy_from_slice(
            text.as_ref(),
        )))
        .await;
    }

    /// What it was given to read since the last look: the text, and whether its input ended.
    pub fn read(&mut self) -> (String, bool) {
        let mut bytes = Vec::new();
        let mut ended = false;
        while let Some(write) = self.writes.as_mut().and_then(ProgramWrites::try_next) {
            match write {
                ProgramWrite::Bytes(piece) => {
                    if let Some(writes) = &self.writes {
                        writes.taken(piece.len());
                    }
                    bytes.extend_from_slice(&piece);
                }
                ProgramWrite::End => ended = true,
            }
        }
        (String::from_utf8_lossy(&bytes).into_owned(), ended)
    }

    pub fn stops(&self) -> Vec<StopMode> {
        self.timed_stops()
            .into_iter()
            .map(|(mode, _)| mode)
            .collect()
    }

    /// Each stop, and when it came.
    pub fn timed_stops(&self) -> Vec<(StopMode, Instant)> {
        self.stops
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Let every task that can go on do so.
pub async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

#[derive(Default)]
struct State {
    started: VecDeque<Played>,
    refusals: VecDeque<RemoteError>,
}

#[derive(Clone, Default)]
pub struct FakePrograms(Arc<Mutex<State>>);

impl FakePrograms {
    /// The next start fails.
    pub fn refuse(&self, error: RemoteError) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.refusals.push_back(error);
    }

    /// The program that was started first and not looked at yet.
    pub fn started(&self) -> Option<Played> {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.started.pop_front()
    }
}

impl ProgramStarter for FakePrograms {
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(error) = state.refusals.pop_front() {
            return Err(error);
        }
        let (events, receiver) = mpsc::channel(16);
        let (input, writes) = if start.input == ProgramInput::Written {
            let (input, writes) = ProgramWriter::new();
            (Some(input), Some(writes))
        } else {
            (None, None)
        };
        let stops = Stops::default();
        state.started.push_back(Played {
            start,
            events: Some(events),
            writes,
            stops: stops.clone(),
        });
        Ok(RunningProgram {
            events: receiver,
            input,
            stop: Arc::new(stops),
        })
    }
}

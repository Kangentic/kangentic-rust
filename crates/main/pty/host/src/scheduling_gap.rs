//! `host-scheduling-gap.ts`: whether the operating system left the host unscheduled while something waited.

use std::sync::{Arc, Mutex};

use tokio::time::sleep;

use crate::lock;
use crate::request_errors::HOST_STDERR_SETTLE;
use crate::words::words;

words! {
    /// `HostSchedulingGap`
    pub enum SchedulingGap {
        Yes = "yes",
        No = "no",
        Unknown = "unknown",
    }
}

/// `HostSchedulingGapMark`: how many of the host's lines about it had been seen at some moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapMark {
    /// Which run of the host the lines are of. `None` when there was no host to read from.
    pub host_run: Option<u64>,
    pub seen: usize,
}

const NO_HOST_MARK: GapMark = GapMark {
    host_run: None,
    seen: 0,
};

/// `HostSchedulingGapSource`: who reads the host's lines.
pub trait GapSource: Send + Sync {
    fn mark(&self) -> GapMark;
    /// Whether the host wrote such a line since.
    fn since(&self, mark: &GapMark) -> SchedulingGap;
}

/// `hostSchedulingGap`: asks the transport of the moment. The app has one.
#[derive(Default)]
pub struct HostSchedulingGap {
    source: Mutex<Option<Arc<dyn GapSource>>>,
}

impl HostSchedulingGap {
    /// `setHostSchedulingGapSource(next)`
    pub fn set_source(&self, next: Option<Arc<dyn GapSource>>) {
        *lock(&self.source) = next;
    }

    fn source(&self) -> Option<Arc<dyn GapSource>> {
        lock(&self.source).clone()
    }

    /// `settledHostGapSince(mark)`: the host writes its line only once it runs again, so a no is asked twice.
    pub async fn settled_since(&self, mark: Option<&GapMark>) -> SchedulingGap {
        let Some(mark) = mark.filter(|mark| mark.host_run.is_some()) else {
            return SchedulingGap::Unknown;
        };
        if self.since(mark) == SchedulingGap::Yes {
            return SchedulingGap::Yes;
        }
        sleep(HOST_STDERR_SETTLE).await;
        self.since(mark)
    }
}

impl GapSource for HostSchedulingGap {
    fn mark(&self) -> GapMark {
        self.source().map_or(NO_HOST_MARK, |source| source.mark())
    }

    fn since(&self, mark: &GapMark) -> SchedulingGap {
        match self.source() {
            Some(source) if mark.host_run.is_some() => source.since(mark),
            _ => SchedulingGap::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::Instant;

    use super::*;

    const MARK: GapMark = GapMark {
        host_run: Some(1),
        seen: 2,
    };

    struct Source {
        gap: Mutex<SchedulingGap>,
        asked: Mutex<Vec<GapMark>>,
    }

    impl GapSource for Source {
        fn mark(&self) -> GapMark {
            MARK
        }

        fn since(&self, mark: &GapMark) -> SchedulingGap {
            lock(&self.asked).push(*mark);
            *lock(&self.gap)
        }
    }

    fn gap_with(gap: SchedulingGap) -> (HostSchedulingGap, Arc<Source>) {
        let source = Arc::new(Source {
            gap: Mutex::new(gap),
            asked: Mutex::default(),
        });
        let scheduling = HostSchedulingGap::default();
        scheduling.set_source(Some(source.clone()));
        (scheduling, source)
    }

    #[test]
    fn asks_the_source_that_is_set_with_the_mark_it_gave() {
        let (scheduling, source) = gap_with(SchedulingGap::Yes);
        assert_eq!(scheduling.since(&scheduling.mark()), SchedulingGap::Yes);
        assert_eq!(*lock(&source.asked), [MARK]);
    }

    #[test]
    fn is_unknown_without_a_source_and_for_a_mark_from_before_one() {
        let (scheduling, source) = gap_with(SchedulingGap::Yes);
        scheduling.set_source(None);
        let mark = scheduling.mark();
        assert_eq!(scheduling.since(&mark), SchedulingGap::Unknown);
        scheduling.set_source(Some(source));
        assert_eq!(scheduling.since(&mark), SchedulingGap::Unknown);
    }

    #[tokio::test(start_paused = true)]
    async fn a_yes_and_a_missing_mark_are_answered_at_once() {
        let (scheduling, _) = gap_with(SchedulingGap::Yes);
        let started = Instant::now();
        assert_eq!(
            scheduling.settled_since(Some(&MARK)).await,
            SchedulingGap::Yes
        );
        assert_eq!(scheduling.settled_since(None).await, SchedulingGap::Unknown);
        assert_eq!(
            scheduling.settled_since(Some(&NO_HOST_MARK)).await,
            SchedulingGap::Unknown
        );
        assert_eq!(started.elapsed().as_millis(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_no_is_asked_again_when_the_lines_have_settled() {
        let (scheduling, source) = gap_with(SchedulingGap::No);
        let started = Instant::now();
        assert_eq!(
            scheduling.settled_since(Some(&MARK)).await,
            SchedulingGap::No
        );
        assert_eq!(started.elapsed(), HOST_STDERR_SETTLE);

        let later = async {
            sleep(HOST_STDERR_SETTLE / 2).await;
            *lock(&source.gap) = SchedulingGap::Yes;
        };
        let (answer, ()) = tokio::join!(scheduling.settled_since(Some(&MARK)), later);
        assert_eq!(answer, SchedulingGap::Yes);
    }
}

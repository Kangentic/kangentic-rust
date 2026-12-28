//! `commit-ceiling.ts`: how much memory a worker that holds a model may commit before it is let go.

/// A worker over this is stopped once it is idle.
pub const WORKER_COMMIT_CEILING_BYTES: u64 = 3 * 512 * 1024 * 1024;

/// How long such a worker may sit idle.
pub const HEAVY_IDLE_SHUTDOWN_MS: u64 = 2 * 60_000;

/// `app.getAppMetrics()`, as far as this file reads it.
pub trait ProcessMemory: Send + Sync {
    /// The private memory of one of the app's own processes, in kilobytes. `None` for a process that is not
    /// one of them, and on macOS and Linux, where Electron does not say.
    fn private_kilobytes(&self, pid: u32) -> Option<u64>;
}

/// `readProcessCommitBytes(pid)`
#[must_use]
pub fn read_process_commit_bytes(processes: &dyn ProcessMemory, pid: u32) -> Option<u64> {
    Some(processes.private_kilobytes(pid)? * 1024)
}

/// The cases of `tests/unit/commit-ceiling.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;

    struct Table(Vec<(u32, Option<u64>)>);

    impl ProcessMemory for Table {
        fn private_kilobytes(&self, pid: u32) -> Option<u64> {
            self.0.iter().find(|(id, _)| *id == pid)?.1
        }
    }

    #[test]
    fn reads_the_bytes_of_the_process_asked_for() {
        let table = Table(vec![(111, Some(999)), (4242, Some(1234)), (5, None)]);
        assert_eq!(read_process_commit_bytes(&table, 4242), Some(1_263_616));
        assert_eq!(read_process_commit_bytes(&table, 222), None);
        assert_eq!(read_process_commit_bytes(&table, 5), None);
        assert_eq!(WORKER_COMMIT_CEILING_BYTES, 1_610_612_736);
        assert_eq!(HEAVY_IDLE_SHUTDOWN_MS, 120_000);
    }
}

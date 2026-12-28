//! The processor time of this whole process, in microseconds.
//!
//! Windows' own processor time moves in steps of 15.6 ms, so this counts the cycles the process ran, as
//! `port-bench` and the original's half do.

#[cfg(windows)]
pub fn processor_time() -> f64 {
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

    static CYCLES_PER_MICROSECOND: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let per_microsecond = CYCLES_PER_MICROSECOND.get_or_init(|| {
        let told = std::env::var("PORT_SPEED_CYCLES").ok();
        told.and_then(|cycles| cycles.parse().ok())
            .unwrap_or(1000.0)
    });
    let mut cycles = 0_u64;
    // SAFETY: the handle is this process's own and always good, and `cycles` outlives the call.
    let read = unsafe { QueryProcessCycleTime(GetCurrentProcess(), &raw mut cycles) };
    #[expect(clippy::cast_precision_loss, reason = "2^53 cycles are 24 days")]
    if read.is_ok() {
        cycles as f64 / per_microsecond
    } else {
        0.0
    }
}

/// Elsewhere the clock on the wall has to do.
#[cfg(not(windows))]
pub fn processor_time() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1e6
}

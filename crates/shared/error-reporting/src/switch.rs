//! Whether errors are reported. Every program of the app asks here.

/// Whether to report errors: `KANGENTIC_TELEMETRY` and `KANGENTIC_ERROR_REPORTING` first, and else only in
/// a packaged app.
#[must_use]
pub fn resolve_error_reporting_enabled(
    telemetry: Option<&str>,
    error_reporting: Option<&str>,
    is_packaged: bool,
) -> bool {
    let is_off = |value| matches!(value, Some("0" | "false"));
    let is_on = |value| matches!(value, Some("1" | "true"));
    if is_off(telemetry) || is_off(error_reporting) {
        return false;
    }
    is_on(error_reporting) || is_on(telemetry) || is_packaged
}

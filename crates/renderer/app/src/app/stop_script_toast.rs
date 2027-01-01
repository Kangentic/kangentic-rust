//! What a toast says of a Stop script that failed: `lib/stop-script-toast.ts`.

use kangentic_i18n::t;
use kangentic_shared_domain::js::round;
use kangentic_shared_types::StopScriptFailure;

use kangentic_ui_hooks::ipc_error::as_sentence;

#[must_use]
pub fn stop_script_failure_body(task_title: &str, failure: &StopScriptFailure) -> String {
    match failure {
        StopScriptFailure::ExitCode { exit_code, detail } => {
            let line = t!(
                "\"{taskTitle}\": exited with code {exitCode}.",
                taskTitle = task_title,
                exitCode = exit_code.get()
            );
            if detail.is_empty() {
                line
            } else {
                format!("{line} {}", as_sentence(detail))
            }
        }
        StopScriptFailure::Timeout { timeout_ms } => {
            let seconds = round(timeout_ms.get() / 1000.0);
            if seconds < 60.0 {
                return t!(
                    "\"{taskTitle}\": timed out after {seconds, plural, one {# second} other {# seconds}}.",
                    taskTitle = task_title,
                    seconds = seconds
                );
            }
            t!(
                "\"{taskTitle}\": timed out after {minutes, plural, one {# minute} other {# minutes}}.",
                taskTitle = task_title,
                minutes = round(seconds / 60.0)
            )
        }
        StopScriptFailure::Error { detail } => t!(
            "\"{taskTitle}\": {detail}",
            taskTitle = task_title,
            detail = as_sentence(detail)
        ),
    }
}

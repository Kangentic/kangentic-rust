//! Starting the app again (`app-relaunch.ts`).

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::Timestamp;
use kangentic_shared_domain::js;
use serde::Serialize;

use crate::start::DEV_RESTART_BACKGROUND_LINE;

/// The argument with the file that asks the script of a build for developers for a restart.
pub const DEV_RESTART_FILE_FLAG: &str = "--dev-restart-file=";

/// `devRestartFileFrom(argv)`. Only the first such argument counts, and an empty one names no file.
#[must_use]
pub fn dev_restart_file_from<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    arguments
        .into_iter()
        .find_map(|argument| argument.strip_prefix(DEV_RESTART_FILE_FLAG))
        .filter(|file| !file.is_empty())
}

/// How the app came to start again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelaunchRoute {
    SkippedInTest,
    DevRestart,
    /// The installer of a waiting update starts the app.
    UpdateInstall,
    Relaunch,
}

/// What a restart asks of the app.
pub trait RelaunchApp {
    /// Installs the update that is downloaded and starts that. False when there is none.
    fn install_pending_update_and_relaunch(&self) -> bool;

    /// Has the system start the app once this process is gone.
    fn relaunch(&self);

    fn quit(&self);

    /// # Errors
    /// When the disk refuses.
    fn write_file(&self, path: &str, contents: &str) -> io::Result<()>;
}

/// The process this app runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelaunchContext<'a> {
    pub is_test: bool,
    pub dev_restart_file: Option<&'a str>,
    pub dev_restart_in_background: bool,
    pub now: Timestamp,
}

/// Whether this quit is one half of a restart. The quit then keeps what the next start needs.
#[derive(Debug, Default)]
pub struct Restart(AtomicBool);

impl Restart {
    /// `isRestartRequested()`
    #[must_use]
    pub fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// `relaunchApp(dependencies)`
    ///
    /// # Errors
    /// When the restart file cannot be written. The app then goes on.
    pub fn relaunch(
        &self,
        app: &dyn RelaunchApp,
        context: RelaunchContext<'_>,
    ) -> io::Result<RelaunchRoute> {
        if context.is_test {
            tracing::info!("[APP] Restart requested; skipped under NODE_ENV=test.");
            return Ok(RelaunchRoute::SkippedInTest);
        }
        if let Some(file) = context.dev_restart_file.filter(|file| !file.is_empty()) {
            let requested_at = js::to_iso_string(context.now);
            let contents = if context.dev_restart_in_background {
                format!("{requested_at}\n{DEV_RESTART_BACKGROUND_LINE}\n")
            } else {
                requested_at
            };
            app.write_file(file, &contents)?;
            self.0.store(true, Ordering::SeqCst);
            app.quit();
            return Ok(RelaunchRoute::DevRestart);
        }
        self.0.store(true, Ordering::SeqCst);
        if app.install_pending_update_and_relaunch() {
            return Ok(RelaunchRoute::UpdateInstall);
        }
        app.relaunch();
        app.quit();
        Ok(RelaunchRoute::Relaunch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    struct App {
        has_update: bool,
        refuses: bool,
        done: RefCell<Vec<Value>>,
    }

    impl App {
        fn note(&self, what: Value) {
            self.done.borrow_mut().push(what);
        }
    }

    impl RelaunchApp for App {
        fn install_pending_update_and_relaunch(&self) -> bool {
            self.note(json!("update"));
            self.has_update
        }

        fn relaunch(&self) {
            self.note(json!("relaunch"));
        }

        fn quit(&self) {
            self.note(json!("quit"));
        }

        fn write_file(&self, path: &str, contents: &str) -> io::Result<()> {
            self.note(json!(["write", path, contents]));
            if self.refuses {
                return Err(io::Error::other("EACCES"));
            }
            Ok(())
        }
    }

    #[test]
    fn starts_again_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "relaunch") {
            let options: Value = case.argument(0);
            let app = App {
                has_update: options["hasUpdate"] == true,
                refuses: options["refuses"] == true,
                done: RefCell::default(),
            };
            let restart = Restart::default();
            let context = RelaunchContext {
                is_test: options["isTest"] == true,
                dev_restart_file: options["file"].as_str(),
                dev_restart_in_background: options["inBackground"] == true,
                now: "2026-08-01T10:00:00Z".parse().unwrap(),
            };
            let route = match restart.relaunch(&app, context) {
                Ok(route) => json!(route),
                Err(error) => json!({ "failed": error.to_string() }),
            };
            case.assert_returns(&json!({
                "route": route,
                "done": app.done.into_inner(),
                "requested": restart.is_requested(),
            }));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "dev-restart-file") {
            let arguments: Vec<String> = case.argument(0);
            case.assert_returns(&dev_restart_file_from(arguments.iter().map(String::as_str)));
        }
    }
}

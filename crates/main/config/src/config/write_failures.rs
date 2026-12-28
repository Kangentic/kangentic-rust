//! Telling the user, once, that a change was not written to disk (`write-failure-notice.ts`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_i18n::{Message, msg};

use crate::disk::{DiskError, Syscall};
use crate::outside::{ErrorReports, HandledReport, ReportTags};

/// Shows the user a message. False when it reached nobody, which keeps the notice for the next failure.
pub type SyncWriteFailureNotifier = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// What the notifier asks of a window.
pub trait NoticeWindow {
    fn is_destroyed(&self) -> bool;
    /// A page that is still loading hears nothing.
    fn is_loading(&self) -> bool;
}

/// The notifier of the running app. `window` is asked at the time of each notice, because the window is made
/// after the notifier.
pub fn window_notifier<Window: NoticeWindow>(
    window: impl Fn() -> Option<Window> + Send + Sync + 'static,
    is_shutting_down: impl Fn() -> bool + Send + Sync + 'static,
    send: impl Fn(&Window, &str) + Send + Sync + 'static,
) -> SyncWriteFailureNotifier {
    Arc::new(move |message| {
        if is_shutting_down() {
            return false;
        }
        match window() {
            Some(window) if !window.is_destroyed() && !window.is_loading() => {
                send(&window, message);
                true
            }
            _ => false,
        }
    })
}

/// Whether Windows refused to put a file in the place of one that another program holds open, or that is
/// read-only, which looks the same. The writer tries again after it, and the notice names it.
#[must_use]
pub fn is_rename_onto_held_file(error: &DiskError) -> bool {
    held_file(error.syscall, error.code(), cfg!(windows))
}

fn held_file(syscall: Syscall, code: &str, windows: bool) -> bool {
    windows && syscall == Syscall::Rename && matches!(code, "EPERM" | "EACCES" | "EBUSY")
}

/// What went wrong and what it costs, in one sentence. The notice's title says that a change was not saved.
fn user_message(syscall: Syscall, code: &str, windows: bool) -> Message {
    if held_file(syscall, code, windows) {
        return msg!("The file is in use or read-only, so it may be lost on restart.");
    }
    match code {
        "ENOSPC" => msg!("The disk is full, so it may be lost on restart."),
        "EACCES" | "EPERM" => {
            msg!("Kangentic does not have permission, so it may be lost on restart.")
        }
        "EROFS" => msg!("The volume is read-only, so it may be lost on restart."),
        "EBADF" | "ENODEV" | "ENXIO" | "EIO" => {
            msg!("The drive is unavailable, so it may be lost on restart.")
        }
        _ => msg!("It may be lost on restart."),
    }
}

/// The sources that are failing now. Each is reported once and shown once until it works again, so a window that
/// is dragged while a drive is gone does not fill the screen. A source has its own turn, because one drive can
/// work while another does not.
pub struct WriteFailureNotices {
    reports: Arc<dyn ErrorReports>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    notifier: Option<SyncWriteFailureNotifier>,
    reported: HashSet<String>,
    /// Apart from `reported`, because a write can fail before there is a window to say so.
    noticed: HashSet<String>,
}

impl WriteFailureNotices {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            reports,
            state: Mutex::new(State::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_notifier(&self, notifier: SyncWriteFailureNotifier) {
        self.state().notifier = Some(notifier);
    }

    /// A write failed (`reportSyncWriteFailure`). `extra_tags` are fixed words, never a path.
    pub fn failed(&self, error: &DiskError, source: &str, extra_tags: ReportTags) {
        let code = error.code();
        let syscall = error.syscall.name();
        if self.state().reported.insert(source.to_owned()) {
            let mut tags = extra_tags;
            tags.insert("source", source.to_owned());
            tags.insert("errno", code.to_owned());
            tags.insert("syscall", syscall.to_owned());
            self.reports.send(HandledReport {
                // The error's own text names the paths, so it is not sent.
                message: format!("{code}: {syscall} failed"),
                tags,
                fingerprint: vec![
                    "sync-write-failure".to_owned(),
                    source.to_owned(),
                    code.to_owned(),
                ],
            });
        }
        let notifier = {
            let mut state = self.state();
            let Some(notifier) = state.notifier.clone() else {
                return;
            };
            if !state.noticed.insert(source.to_owned()) {
                return;
            }
            notifier
        };
        if !notifier(&user_message(error.syscall, code, cfg!(windows)).show()) {
            self.state().noticed.remove(source);
        }
    }

    /// A write worked, so the source's next failure is told again.
    pub fn worked(&self, source: &str) {
        let mut state = self.state();
        state.reported.remove(source);
        state.noticed.remove(source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::ReportLevel;
    use kangentic_port_fixtures::load;
    use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
    use std::io;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Sent(Mutex<Vec<HandledReport>>);

    impl ErrorReports for Sent {
        fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}

        fn send(&self, report: HandledReport) {
            self.0.lock().unwrap().push(report);
        }
    }

    fn syscall(name: &str) -> Syscall {
        [
            Syscall::Mkdir,
            Syscall::Open,
            Syscall::Rename,
            Syscall::Write,
        ]
        .into_iter()
        .find(|syscall| syscall.name() == name)
        .unwrap()
    }

    #[test]
    fn words_a_failure_as_the_original_does() {
        for (recording, windows) in [
            ("write-failure-windows", true),
            ("write-failure-linux", false),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
                let (code, call): (String, String) = (case.argument(0), case.argument(1));
                let call = syscall(&call);
                case.assert_returns(&(
                    user_message(call, &code, windows).english(),
                    held_file(call, &code, windows),
                    format!("{code}: {} failed", call.name()),
                ));
            }
        }
    }

    fn disk_full() -> DiskError {
        DiskError {
            syscall: Syscall::Open,
            path: PathBuf::from("/secret/config.json.tmp.1"),
            target: None,
            source: io::ErrorKind::StorageFull.into(),
        }
    }

    struct Setup {
        sent: Arc<Sent>,
        shown: Arc<Mutex<Vec<String>>>,
        reachable: Arc<AtomicBool>,
        notices: WriteFailureNotices,
    }

    fn setup() -> Setup {
        let sent = Arc::new(Sent::default());
        Setup {
            notices: WriteFailureNotices::new(sent.clone()),
            sent,
            shown: Arc::default(),
            reachable: Arc::new(AtomicBool::new(true)),
        }
    }

    impl Setup {
        fn listen(&self) {
            let (shown, reachable) = (Arc::clone(&self.shown), Arc::clone(&self.reachable));
            self.notices.set_notifier(Arc::new(move |message| {
                if reachable.load(Ordering::Relaxed) {
                    shown.lock().unwrap().push(message.to_owned());
                    return true;
                }
                false
            }));
        }

        fn counts(&self) -> (usize, usize) {
            (
                self.sent.0.lock().unwrap().len(),
                self.shown.lock().unwrap().len(),
            )
        }
    }

    #[test]
    fn a_source_is_told_once_until_it_works_again() {
        let setup = setup();
        setup.listen();
        for _ in 0..3 {
            setup
                .notices
                .failed(&disk_full(), "config", ReportTags::new());
        }
        assert_eq!(setup.counts(), (1, 1));
        setup
            .notices
            .failed(&disk_full(), "other", ReportTags::new());
        assert_eq!(setup.counts(), (2, 2));
        setup.notices.worked("other");
        setup
            .notices
            .failed(&disk_full(), "config", ReportTags::new());
        assert_eq!(setup.counts(), (2, 2));
        setup.notices.worked("config");
        setup
            .notices
            .failed(&disk_full(), "config", ReportTags::new());
        assert_eq!(setup.counts(), (3, 3));
        assert_eq!(
            setup.shown.lock().unwrap()[0],
            "The disk is full, so it may be lost on restart."
        );
    }

    #[test]
    fn a_notice_that_reached_nobody_is_kept_without_a_second_report() {
        let setup = setup();
        setup
            .notices
            .failed(&disk_full(), "config", ReportTags::new());
        assert_eq!(setup.counts(), (1, 0));
        setup.listen();
        setup.reachable.store(false, Ordering::Relaxed);
        setup
            .notices
            .failed(&disk_full(), "config", ReportTags::new());
        assert_eq!(setup.counts(), (1, 0));
        setup.reachable.store(true, Ordering::Relaxed);
        setup
            .notices
            .failed(&disk_full(), "config", ReportTags::new());
        assert_eq!(setup.counts(), (1, 1));
    }

    #[test]
    fn a_report_names_no_path_and_keeps_its_own_words() {
        let setup = setup();
        let extra = ReportTags::from([
            ("config_dir", "config".to_owned()),
            ("source", "replaced".to_owned()),
        ]);
        setup.notices.failed(&disk_full(), "config_dirs", extra);
        let sent = setup.sent.0.lock().unwrap();
        assert_eq!(sent[0].message, "ENOSPC: open failed");
        assert_eq!(
            sent[0].fingerprint,
            ["sync-write-failure", "config_dirs", "ENOSPC"]
        );
        assert_eq!(sent[0].tags["config_dir"], "config");
        assert_eq!(sent[0].tags["source"], "config_dirs");
        assert!(!format!("{sent:?}").contains("secret"));
    }

    struct Page {
        destroyed: bool,
        loading: bool,
    }

    impl NoticeWindow for Page {
        fn is_destroyed(&self) -> bool {
            self.destroyed
        }

        fn is_loading(&self) -> bool {
            self.loading
        }
    }

    #[test]
    fn a_window_hears_only_when_it_is_there_and_ready() {
        for (page, quitting, told) in [
            (Some((false, false)), false, true),
            (Some((true, false)), false, false),
            (Some((false, true)), false, false),
            (Some((false, false)), true, false),
            (None, false, false),
        ] {
            let sent = Arc::new(AtomicBool::new(false));
            let log = Arc::clone(&sent);
            let notifier = window_notifier(
                move || page.map(|(destroyed, loading)| Page { destroyed, loading }),
                move || quitting,
                move |_, message| log.store(message == "lost", Ordering::Relaxed),
            );
            assert_eq!(notifier("lost"), told);
            assert_eq!(sent.load(Ordering::Relaxed), told);
        }
    }
}

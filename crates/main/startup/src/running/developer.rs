//! The developer tools of the running app: the real [`DeveloperTools`] over the ones of `devtools-screens`. Only a build
//! for developers makes one.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_config::config::{ConfigManager, Values};
use kangentic_devtools_screens::install::{Devtools, DevtoolsContext, Machinery};
use kangentic_ipc_handlers::app::OpenProject;
use tokio::runtime::Handle;

use super::outside::DeveloperTools;
use crate::lock;
use crate::program::{Program, ProgramFacts};
use crate::quit::clean_up::StepError;
use crate::start::DeveloperFlagKey;

/// In the order of the original, which the journal keeps.
const DEVELOPER_FLAGS: [DeveloperFlagKey; 6] = [
    DeveloperFlagKey::ActivityDebugOverlay,
    DeveloperFlagKey::PersistConsoleLogs,
    DeveloperFlagKey::RecordIpcTraffic,
    DeveloperFlagKey::PreviewInspectionServer,
    DeveloperFlagKey::PreviewEvalEnabled,
    DeveloperFlagKey::StallProfiler,
];

#[derive(Default)]
struct Shown {
    id: Option<String>,
    path: Option<String>,
}

/// `DevtoolsContext`: what the tools ask the app, from any thread.
struct AppForTools {
    facts: ProgramFacts,
    settings: Box<dyn Fn() -> Arc<Values> + Send + Sync>,
    /// The open project, as it was at the last refresh. The tools ask for it only then.
    shown: Mutex<Shown>,
}

impl AppForTools {
    fn flag(&self, key: DeveloperFlagKey) -> bool {
        self.facts.developer_flag(&(self.settings)(), key)
    }

    /// The folder the app was started for stands before the open project, which is a copy in a preview.
    fn folder(&self) -> Option<String> {
        let folder = self.facts.launch.folder.clone();
        folder.or_else(|| lock(&self.shown).path.clone())
    }
}

impl DevtoolsContext for AppForTools {
    fn project_root(&self) -> Option<String> {
        self.folder()
    }

    fn project_id(&self) -> Option<String> {
        lock(&self.shown).id.clone()
    }

    fn worktree_path(&self) -> Option<String> {
        self.folder()
    }

    fn is_inspection_server_enabled(&self) -> bool {
        self.flag(DeveloperFlagKey::PreviewInspectionServer)
    }

    fn is_stall_profiler_enabled(&self) -> bool {
        self.flag(DeveloperFlagKey::StallProfiler)
    }

    fn is_ephemeral_preview(&self) -> bool {
        self.facts.launch.is_ephemeral
    }

    fn developer_flags(&self) -> IndexMap<String, bool> {
        let flags = DEVELOPER_FLAGS.iter();
        flags
            .map(|&key| (key.as_str().to_owned(), self.flag(key)))
            .collect()
    }
}

/// Registers the messages that fill a preview with made-up data, for the folder of the preview.
pub type RegisterPreviewTools = Box<dyn Fn(&str) -> Result<(), StepError>>;

/// The one [`DeveloperTools`] of a build for developers.
pub struct ToolsForDevelopers {
    devtools: Devtools,
    app: Arc<AppForTools>,
    machinery: Arc<dyn Machinery>,
    runtime: Handle,
    register_preview: RegisterPreviewTools,
}

impl ToolsForDevelopers {
    /// `machinery` is [`SystemMachinery`](kangentic_devtools_screens::install::SystemMachinery) in the app.
    #[must_use]
    pub fn new(
        facts: ProgramFacts,
        settings: ConfigManager,
        machinery: Arc<dyn Machinery>,
        runtime: Handle,
        register_preview: RegisterPreviewTools,
    ) -> Rc<Self> {
        let app = AppForTools {
            facts,
            settings: Box::new(move || settings.load()),
            shown: Mutex::default(),
        };
        Rc::new(Self::over(app, machinery, runtime, register_preview))
    }

    fn over(
        app: AppForTools,
        machinery: Arc<dyn Machinery>,
        runtime: Handle,
        register_preview: RegisterPreviewTools,
    ) -> Self {
        Self {
            devtools: Devtools::default(),
            app: Arc::new(app),
            machinery,
            runtime,
            register_preview,
        }
    }

    /// `notifyDevtoolsRefresh`, for `notify_devtools_refresh` of `config`: a project opened or a setting changed.
    /// `open` is None before the app is registered.
    pub fn refresh(&self, open: Option<&dyn OpenProject>) {
        *lock(&self.app.shown) = open.map_or_else(Shown::default, |open| Shown {
            id: open.id(),
            path: open.path(),
        });
        self.devtools.refresh();
    }
}

impl DeveloperTools for ToolsForDevelopers {
    fn install(&self, _program: &Rc<Program>) -> Result<(), StepError> {
        self.devtools
            .install(self.app.clone(), self.machinery.clone(), &self.runtime);
        Ok(())
    }

    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError> {
        (self.register_preview)(folder)
    }

    fn quit(&self) {
        self.devtools.quit();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use jiff::Timestamp;
    use kangentic_agent_common::Platform;
    use kangentic_devtools_screens::install::Bridge;
    use serde_json::{Value, json};

    use crate::program::LaunchArguments;

    #[derive(Default)]
    pub(crate) struct Machine(Mutex<Vec<String>>);

    impl Machine {
        fn note(&self, note: impl Into<String>) {
            lock(&self.0).push(note.into());
        }

        pub(crate) fn done(&self) -> Vec<String> {
            std::mem::take(&mut *lock(&self.0))
        }
    }

    impl Machinery for Machine {
        fn listen_to_terminals(&self) {
            self.note("listen");
        }
        fn stop_sampling(&self) {
            self.note("stopSampling");
        }
        fn start_journal(&self, _: bool, _: IndexMap<String, bool>) {
            self.note("startJournal");
        }
        fn stop_journal(&self, reason: &str) {
            self.note(format!("stopJournal {reason}"));
        }
        fn is_profiling(&self) -> bool {
            false
        }
        fn start_profiler(&self) {
            self.note("startProfiler");
        }
        fn stop_profiler(&self) {
            self.note("stopProfiler");
        }
        fn start_server(&self) -> Option<u16> {
            Some(4000)
        }
        fn stop_server(&self) {
            self.note("stopServer");
        }
        fn write_lockfile(&self, bridge: &Bridge) {
            let Bridge {
                project_root,
                worktree_path,
                project_id,
                ..
            } = bridge;
            self.note(format!(
                "lockfile {project_root} {worktree_path} {project_id}"
            ));
        }
        fn remove_lockfile(&self, project_root: &str) {
            self.note(format!("unlock {project_root}"));
        }
        fn attach_page(&self) {
            self.note("attach");
        }
        fn detach_page(&self) {
            self.note("detach");
        }
    }

    pub(crate) struct Open;

    impl OpenProject for Open {
        fn id(&self) -> Option<String> {
            Some("p".to_owned())
        }
        fn path(&self) -> Option<String> {
            Some("/clone".to_owned())
        }
        fn close(&self) {}
    }

    fn facts(arguments: &[&str]) -> ProgramFacts {
        let arguments: Vec<String> = arguments.iter().map(ToString::to_string).collect();
        ProgramFacts {
            platform: Platform::Windows,
            arch: "x64".to_owned(),
            version: "0.74.0".to_owned(),
            is_packaged: false,
            is_dev: true,
            is_test: false,
            launch: LaunchArguments::parse(&arguments),
            settings_file_existed: true,
            global_database_existed: true,
            started_at: Timestamp::UNIX_EPOCH,
        }
    }

    fn app(arguments: &[&str], settings: Value) -> AppForTools {
        let settings = Arc::new(settings.as_object().unwrap().clone());
        AppForTools {
            facts: facts(arguments),
            settings: Box::new(move || settings.clone()),
            shown: Mutex::default(),
        }
    }

    fn tools(app: AppForTools, runtime: Handle) -> (ToolsForDevelopers, Arc<Machine>) {
        let machine = Arc::new(Machine::default());
        let tools = ToolsForDevelopers::over(app, machine.clone(), runtime, Box::new(|_| Ok(())));
        tools
            .devtools
            .install(tools.app.clone(), tools.machinery.clone(), &tools.runtime);
        machine.done();
        (tools, machine)
    }

    #[tokio::test]
    async fn the_server_says_where_the_app_was_started_and_not_where_the_copy_is() {
        let settings = json!({ "developer": { "stallProfiler": false } });
        let (tools, machine) = tools(app(&["--cwd=/worktree"], settings), Handle::current());
        // Nobody knows the project yet.
        tools.refresh(None);
        assert!(machine.done().is_empty());
        tools.refresh(Some(&Open));
        assert_eq!(machine.done(), ["lockfile /worktree /worktree p", "attach"]);
        tools.quit();
        assert!(machine.done().contains(&"unlock /worktree".to_owned()));
    }

    #[tokio::test]
    async fn without_a_folder_it_is_the_open_project() {
        let settings = json!({ "developer": { "stallProfiler": false } });
        let (tools, machine) = tools(app(&[], settings), Handle::current());
        tools.refresh(Some(&Open));
        assert_eq!(machine.done(), ["lockfile /clone /clone p", "attach"]);
    }

    #[tokio::test]
    async fn hands_the_folder_of_a_preview_to_what_registers_its_tools() {
        let folders = Arc::new(Mutex::new(Vec::new()));
        let kept = folders.clone();
        let tools = ToolsForDevelopers::over(
            app(&[], json!({})),
            Arc::new(Machine::default()),
            Handle::current(),
            Box::new(move |folder| {
                lock(&kept).push(folder.to_owned());
                Err("no preview".into())
            }),
        );
        let told = tools.register_preview_tools("/preview");
        assert_eq!(
            told.err().map(|error| error.to_string()).as_deref(),
            Some("no preview")
        );
        assert_eq!(*lock(&folders), ["/preview"]);
    }

    #[test]
    fn the_journal_gets_each_switch_in_its_order() {
        let app = app(
            &["--ephemeral"],
            json!({ "developer": { "previewEvalEnabled": false } }),
        );
        assert!(app.is_ephemeral_preview());
        let flags: Vec<(String, bool)> = app.developer_flags().into_iter().collect();
        let expected = [
            ("activityDebugOverlay", false),
            ("persistConsoleLogs", true),
            ("recordIpcTraffic", true),
            ("previewInspectionServer", true),
            ("previewEvalEnabled", false),
            ("stallProfiler", true),
        ];
        assert_eq!(
            flags,
            expected.map(|(name, is_on)| (name.to_owned(), is_on))
        );
    }
}

//! `link-path-service.ts`: which of the paths in a terminal are there, and showing one in the file manager.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{BoxFuture, join_all};

use super::resolve_link_path::{
    LinkPathPlace, ResolveLinkPathInput, SessionLinkFacts, link_place_of_session, resolve_link_path,
};
use crate::agent::cli::cli_target::WslTags;
use crate::agent::wsl_distro::WslDistros;
use crate::files::Files;
use crate::shared::child_env::child_process_env;
use crate::shared::paths::parse_wsl_unc_path;
use crate::utility_process::off_main_cli::OffMain;
use crate::utility_process::off_main_exec::ExecOptions;
use crate::{Platform, SharedAnswer, blocking, lock, share};
use kangentic_shared_domain::terminal::MAX_LINK_PATHS_PER_ROW;

/// How long a look at the disk may take.
pub const LINK_STAT_TIMEOUT: Duration = Duration::from_secs(1);

/// `LinkPathDependencies`
pub trait LinkPathDependencies: Send + Sync {
    fn stat_is_present(&self, host_path: &str) -> BoxFuture<'static, bool>;
    fn is_distro_running<'a>(&'a self, distro: &'a str) -> BoxFuture<'a, bool>;
    fn default_distro(&self) -> BoxFuture<'static, Option<String>>;
    /// Shows the file in the file manager.
    fn reveal(&self, host_path: &str);
    fn home_directory(&self) -> &str;
    fn platform(&self) -> Platform;
    fn tags(&self) -> &dyn WslTags;
}

/// `withStatTimeout(stat, timeoutMs)`: a look that takes too long is a file that is not there.
pub async fn with_stat_timeout(stat: impl Future<Output = bool>, timeout: Duration) -> bool {
    tokio::time::timeout(timeout, stat).await.unwrap_or(false)
}

/// `shell.showItemInFolder(path)`
pub type RevealFile = Arc<dyn Fn(&str) + Send + Sync>;

type DefaultDistro = Arc<Mutex<Option<SharedAnswer<Option<String>>>>>;

/// `liveLinkPathDependencies`
pub struct LiveLinkPaths {
    pub files: Arc<dyn Files>,
    pub off_main: Arc<OffMain>,
    pub distros: Arc<WslDistros>,
    pub tags: Arc<dyn WslTags>,
    pub reveal_file: RevealFile,
    pub home: String,
    pub platform: Platform,
    /// The answer to which distro is the default one, once it was found.
    pub default_distro: DefaultDistro,
}

impl LinkPathDependencies for LiveLinkPaths {
    fn stat_is_present(&self, host_path: &str) -> BoxFuture<'static, bool> {
        let (files, path) = (Arc::clone(&self.files), host_path.to_owned());
        let stat = blocking(move || files.link_stat(&path).is_ok());
        Box::pin(with_stat_timeout(stat, LINK_STAT_TIMEOUT))
    }

    fn is_distro_running<'a>(&'a self, distro: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(self.distros.is_running(distro))
    }

    /// `readDefaultDistro()`: asked once, and again after an answer that named none.
    fn default_distro(&self) -> BoxFuture<'static, Option<String>> {
        let mut kept = lock(&self.default_distro);
        let read = kept.get_or_insert_with(|| {
            let off_main = Arc::clone(&self.off_main);
            let tags = Arc::clone(&self.tags);
            let answer = Arc::clone(&self.default_distro);
            share(async move {
                let options = ExecOptions {
                    env: Some(child_process_env([("WSL_UTF8", Some("1"))])),
                    timeout: Some(Duration::from_secs(3)),
                    ..ExecOptions::default()
                };
                let args = ["-l", "-v"].map(str::to_owned);
                let output = off_main
                    .exec_file_async("wsl.exe", &args, options)
                    .await
                    .ok();
                let distro = output.and_then(|output| tags.parse_default_distro(&output.stdout));
                if distro.is_none() {
                    *lock(&answer) = None;
                }
                distro
            })
        });
        Box::pin(read.clone())
    }

    fn reveal(&self, host_path: &str) {
        (self.reveal_file)(host_path);
    }

    fn home_directory(&self) -> &str {
        &self.home
    }

    fn platform(&self) -> Platform {
        self.platform
    }

    fn tags(&self) -> &dyn WslTags {
        &*self.tags
    }
}

/// `hostPathIfPresent(printedPath, facts, dependencies)`. A distro that is stopped is not touched, because a
/// look at its files would start it.
async fn host_path_if_present(
    printed_path: &str,
    facts: &SessionLinkFacts,
    dependencies: &dyn LinkPathDependencies,
) -> Option<String> {
    let mut place = link_place_of_session(facts, dependencies.tags())?;
    if let LinkPathPlace::Wsl { distro } = &mut place
        && distro.as_ref().is_none_or(String::is_empty)
    {
        *distro = dependencies.default_distro().await;
    }
    let input = ResolveLinkPathInput {
        place: &place,
        cwd: &facts.command_cwd,
        home_directory: dependencies.home_directory(),
        platform: dependencies.platform(),
    };
    let host_path = resolve_link_path(printed_path, input)?;
    if let Some(inside) = parse_wsl_unc_path(&host_path)
        && !dependencies.is_distro_running(&inside.distro).await
    {
        return None;
    }
    let is_present = dependencies.stat_is_present(&host_path).await;
    is_present.then_some(host_path)
}

/// `presentLinkPaths(printedPaths, facts, dependencies)`: whether each is there, for one row at most.
pub async fn present_link_paths(
    printed_paths: &[String],
    facts: &SessionLinkFacts,
    dependencies: &dyn LinkPathDependencies,
) -> Vec<bool> {
    let asked = printed_paths.iter().take(MAX_LINK_PATHS_PER_ROW);
    let present = asked.map(async |path| {
        host_path_if_present(path, facts, dependencies)
            .await
            .is_some()
    });
    join_all(present).await
}

/// `revealLinkPath(printedPath, facts, dependencies)`
pub async fn reveal_link_path(
    printed_path: &str,
    facts: &SessionLinkFacts,
    dependencies: &dyn LinkPathDependencies,
) -> bool {
    let host_path = host_path_if_present(printed_path, facts, dependencies).await;
    if let Some(host_path) = &host_path {
        dependencies.reveal(host_path);
    }
    host_path.is_some()
}

/// The cases of `tests/unit/terminal-link-paths.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::fake_wsl::{TestTags, wsl_distros_with};
    use crate::agent::wsl_distro::{NetworkingMode, WslDistroFacts};
    use crate::files::MemoryFiles;
    use crate::process::fake::FakeProcesses;
    use std::collections::BTreeMap;

    struct Stubs {
        is_running: bool,
        is_present: fn(&str) -> bool,
        seen: Mutex<Vec<String>>,
        revealed: Mutex<Vec<String>>,
    }

    impl Default for Stubs {
        fn default() -> Self {
            Self {
                is_running: true,
                is_present: |_| true,
                seen: Mutex::default(),
                revealed: Mutex::default(),
            }
        }
    }

    impl LinkPathDependencies for Stubs {
        fn stat_is_present(&self, host_path: &str) -> BoxFuture<'static, bool> {
            lock(&self.seen).push(host_path.to_owned());
            Box::pin(std::future::ready((self.is_present)(host_path)))
        }
        fn is_distro_running<'a>(&'a self, _distro: &'a str) -> BoxFuture<'a, bool> {
            Box::pin(std::future::ready(self.is_running))
        }
        fn default_distro(&self) -> BoxFuture<'static, Option<String>> {
            Box::pin(std::future::ready(Some("Ubuntu".to_owned())))
        }
        fn reveal(&self, host_path: &str) {
            lock(&self.revealed).push(host_path.to_owned());
        }
        fn home_directory(&self) -> &str {
            r"C:\Users\dev"
        }
        fn platform(&self) -> Platform {
            Platform::Windows
        }
        fn tags(&self) -> &dyn WslTags {
            &TestTags
        }
    }

    fn facts(shell: &str) -> SessionLinkFacts {
        SessionLinkFacts {
            shell: shell.to_owned(),
            command_cwd: r"C:\project".to_owned(),
            cli_target: None,
            runs_on_remote_server: false,
        }
    }

    async fn present(paths: &[&str], facts: &SessionLinkFacts, stubs: &Stubs) -> Vec<bool> {
        let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        present_link_paths(&paths, facts, stubs).await
    }

    #[tokio::test]
    async fn never_looks_at_another_computer() {
        let stubs = Stubs::default();
        let shares = [r"\\fileserver\share\a.txt", "//fileserver/share/a.txt"];
        assert_eq!(
            present(&shares, &facts("powershell"), &stubs).await,
            [false, false]
        );
        assert!(!reveal_link_path(shares[0], &facts("powershell"), &stubs).await);
        let remote = SessionLinkFacts {
            runs_on_remote_server: true,
            ..facts("powershell")
        };
        assert_eq!(present(&["src/a.ts"], &remote, &stubs).await, [false]);
        assert!(lock(&stubs.seen).is_empty() && lock(&stubs.revealed).is_empty());
    }

    #[tokio::test]
    async fn answers_in_the_order_asked_and_for_one_row() {
        let stubs = Stubs {
            is_present: |path| path.ends_with("a.ts"),
            ..Stubs::default()
        };
        let paths = ["src/a.ts", "src/b.ts"].repeat(25);
        let answers = present(&paths, &facts("powershell"), &stubs).await;
        assert_eq!(answers, [true, false].repeat(6));
        assert!(!reveal_link_path("src/b.ts", &facts("powershell"), &stubs).await);
        assert!(lock(&stubs.revealed).is_empty());
        assert!(reveal_link_path("src/a.ts", &facts("powershell"), &stubs).await);
        assert_eq!(*lock(&stubs.revealed), [r"C:\project\src\a.ts"]);
    }

    #[tokio::test]
    async fn leaves_a_stopped_distro_alone_and_still_reaches_a_drive() {
        let stubs = Stubs {
            is_running: false,
            ..Stubs::default()
        };
        let paths = ["/home/dev/a.ts", "/mnt/c/a.ts"];
        assert_eq!(
            present(&paths, &facts("wsl -d Ubuntu"), &stubs).await,
            [false, true]
        );
        assert_eq!(*lock(&stubs.seen), [r"C:\a.ts"]);
    }

    #[tokio::test]
    async fn names_the_default_distro_for_a_bare_shell() {
        let stubs = Stubs::default();
        assert_eq!(
            present(&["/home/dev/a.ts"], &facts("wsl"), &stubs).await,
            [true]
        );
        assert_eq!(
            *lock(&stubs.seen),
            [r"\\wsl.localhost\Ubuntu\home\dev\a.ts"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waits_one_second_for_the_disk() {
        let started = tokio::time::Instant::now();
        assert!(!with_stat_timeout(std::future::pending(), LINK_STAT_TIMEOUT).await);
        assert_eq!(started.elapsed(), LINK_STAT_TIMEOUT);
        assert!(with_stat_timeout(std::future::ready(true), LINK_STAT_TIMEOUT).await);
        assert_eq!(started.elapsed(), LINK_STAT_TIMEOUT);
    }

    #[tokio::test]
    async fn asks_for_the_default_distro_until_it_is_told() {
        let processes = Arc::new(FakeProcesses::default());
        let files = BTreeMap::from([("C:/a.ts".to_owned(), String::new())]);
        let distro = WslDistroFacts {
            distro: String::new(),
            home_linux: String::new(),
            home_unc: String::new(),
            unc_root: String::new(),
            interactive_path: String::new(),
            env: indexmap::IndexMap::new(),
            networking_mode: NetworkingMode::Nat,
        };
        let live = LiveLinkPaths {
            files: Arc::new(MemoryFiles::new(&files)),
            off_main: Arc::new(OffMain::new(processes.clone(), Platform::Windows, None)),
            distros: Arc::new(wsl_distros_with(distro)),
            tags: Arc::new(TestTags),
            reveal_file: Arc::new(|_| {}),
            home: r"C:\Users\dev".to_owned(),
            platform: Platform::Windows,
            default_distro: DefaultDistro::default(),
        };
        let answer_with = async |code: i64, text: &str| {
            let started = processes.started().len();
            let answer = live.default_distro();
            while processes.started().len() == started {
                tokio::task::yield_now().await;
            }
            processes.last().prints(text);
            processes.last().exits(code);
            answer.await
        };
        assert_eq!(answer_with(1, "").await, None);
        let listing = "  NAME      STATE           VERSION\r\n* Ubuntu    Running         2\r\n";
        assert_eq!(answer_with(0, listing).await.as_deref(), Some("Ubuntu"));
        assert_eq!(live.default_distro().await.as_deref(), Some("Ubuntu"));
        assert_eq!(processes.lines(), ["wsl.exe -l -v", "wsl.exe -l -v"]);
        assert!(live.stat_is_present(r"C:\a.ts").await);
        assert!(!live.stat_is_present(r"C:\b.ts").await);
    }

    /// A look at the files of a stopped distro would start it, so the live parts ask which run first.
    #[tokio::test]
    async fn finds_nothing_in_a_distro_that_does_not_run() {
        const IN_DISTRO: &str = r"\\wsl.localhost\Ubuntu\home\dev\a.ts";
        let files = BTreeMap::from([(IN_DISTRO.replace('\\', "/"), String::new())]);
        let distro = WslDistroFacts {
            distro: "Ubuntu".to_owned(),
            home_linux: "/home/dev".to_owned(),
            home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
            unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
            interactive_path: "/usr/bin".to_owned(),
            env: indexmap::IndexMap::new(),
            networking_mode: NetworkingMode::Nat,
        };
        let processes = Arc::new(FakeProcesses::default());
        let live = LiveLinkPaths {
            files: Arc::new(MemoryFiles::new(&files)),
            off_main: Arc::new(OffMain::new(processes, Platform::Windows, None)),
            distros: Arc::new(wsl_distros_with(distro)),
            tags: Arc::new(TestTags),
            reveal_file: Arc::new(|path| panic!("revealed {path}")),
            home: r"C:\Users\dev".to_owned(),
            platform: Platform::Windows,
            default_distro: DefaultDistro::default(),
        };
        // The file is there for whoever looks.
        assert!(live.stat_is_present(IN_DISTRO).await);
        let paths = ["/home/dev/a.ts".to_owned()];
        let answers = present_link_paths(&paths, &facts("wsl -d Ubuntu"), &live).await;
        assert_eq!(answers, [false]);
    }
}

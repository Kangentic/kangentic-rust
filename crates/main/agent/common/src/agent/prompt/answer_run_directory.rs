//! `answer-run-directory.ts`: the folders a one-shot run of an agent works in, so that it finds no project.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::agent::cli::cli_target::CliPlace;
use crate::clock::Clock;
use crate::files::{EntryKind, Files};
use crate::{Platform, SharedAnswer, blocking, lock, share};

/// `ANSWER_RUN_DIRECTORY_PREFIX`
pub const ANSWER_RUN_DIRECTORY_PREFIX: &str = "kangentic-answer-";
/// `ANSWER_HOME_DIRECTORY_NAME`
pub const ANSWER_HOME_DIRECTORY_NAME: &str = "kangentic-ask-home";
/// `STALE_ANSWER_RUN_DIRECTORY_MS`
pub const STALE_ANSWER_RUN_DIRECTORY_MS: i64 = 24 * 60 * 60 * 1000;

/// `fs.promises.rm` is told to try again this often, and to wait this much longer before each.
const REMOVE_RETRIES: u32 = 3;
const REMOVE_RETRY_DELAY: Duration = Duration::from_millis(100);

/// The disk refused a folder. Every caller that waited for it is told.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct AnswerDirectoryError(#[from] Arc<io::Error>);

impl From<io::Error> for AnswerDirectoryError {
    fn from(error: io::Error) -> Self {
        Self(Arc::new(error))
    }
}

/// `answerHomeForPlace(answerHome, place)`: a home for each place, because an agent keeps its state there.
#[must_use]
pub fn answer_home_for_place(answer_home: &str, place: Option<&CliPlace>) -> String {
    match place {
        None => answer_home.to_owned(),
        Some(CliPlace::Ssh(place)) => format!("{answer_home}-ssh-{}", plain_name(&place.host_id)),
        Some(CliPlace::Wsl(place)) => format!("{answer_home}-wsl-{}", plain_name(&place.distro)),
    }
}

/// `name.replace(/[^\w.-]/g, '_')`, which takes the two halves of an emoji one by one.
fn plain_name(name: &str) -> String {
    let mut plain = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || "_.-".contains(character) {
            plain.push(character);
        } else {
            plain.push_str(&"_".repeat(character.len_utf16()));
        }
    }
    plain
}

/// The functions of the file, over one folder for temporary files.
pub struct AnswerDirectories {
    files: Arc<dyn Files>,
    clock: Arc<dyn Clock>,
    platform: Platform,
    /// `process.getuid()`. Windows has none.
    user_id: Option<u32>,
    temp_directory: String,
    /// The private home that stands in for one others can reach.
    fallback_homes: Arc<Mutex<HashMap<String, FallbackHome>>>,
}

type FallbackHome = SharedAnswer<Result<String, AnswerDirectoryError>>;

impl AnswerDirectories {
    /// `user_id` is [`crate::files::current_user_id`], and `temp_directory` the system's.
    #[must_use]
    pub fn new(
        files: Arc<dyn Files>,
        clock: Arc<dyn Clock>,
        platform: Platform,
        user_id: Option<u32>,
        temp_directory: impl Into<String>,
    ) -> Self {
        Self {
            files,
            clock,
            platform,
            user_id,
            temp_directory: temp_directory.into(),
            fallback_homes: Arc::default(),
        }
    }

    /// `answerHomeDirectory()`
    #[must_use]
    pub fn answer_home_directory(&self) -> String {
        let name = self.user_id.map_or_else(
            || ANSWER_HOME_DIRECTORY_NAME.to_owned(),
            |user| format!("{ANSWER_HOME_DIRECTORY_NAME}-{user}"),
        );
        self.platform.join(&[&self.temp_directory, &name])
    }

    async fn disk<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Files) -> io::Result<T> + Send + 'static,
    ) -> Result<T, AnswerDirectoryError> {
        let files = Arc::clone(&self.files);
        Ok(blocking(move || work(&*files)).await?)
    }

    /// `ensureAnswerHomeDirectory()`: a home only this user can write to. Where another user may have made
    /// the usual one, that is a new folder, and the same one on every call.
    ///
    /// # Errors
    /// When the disk refuses. The next call tries again.
    pub async fn ensure_answer_home_directory(&self) -> Result<String, AnswerDirectoryError> {
        let directory = self.answer_home_directory();
        let home = directory.clone();
        let Some(user) = self.user_id else {
            return self
                .disk(move |files| {
                    files.create_directories(&home)?;
                    files.real_path(&home)
                })
                .await;
        };
        let checked = home.clone();
        if self
            .disk(move |files| Ok(is_private_to_user(files, &checked, user)))
            .await?
        {
            return self.disk(move |files| files.real_path(&home)).await;
        }
        self.fallback_home(&directory).await
    }

    fn fallback_home(&self, directory: &str) -> FallbackHome {
        let mut homes = lock(&self.fallback_homes);
        if let Some(home) = homes.get(directory) {
            return home.clone();
        }
        let (files, prefix) = (Arc::clone(&self.files), format!("{directory}-"));
        let (kept, key) = (Arc::clone(&self.fallback_homes), directory.to_owned());
        let home = share(async move {
            let made =
                blocking(move || files.real_path(&files.create_temp_directory(&prefix)?)).await;
            if made.is_err() {
                // Here and not at the caller, which may have stopped waiting. The next call tries again.
                lock(&kept).remove(&key);
            }
            made.map_err(AnswerDirectoryError::from)
        });
        homes.insert(directory.to_owned(), home.clone());
        home
    }

    /// `sweepStaleAnswerRunDirectories()`: removes the folders of runs that ended without doing so, and
    /// answers how many.
    pub async fn sweep_stale_answer_run_directories(&self) -> usize {
        let files = Arc::clone(&self.files);
        let (now_ms, platform, user_id) = (self.clock.now_ms(), self.platform, self.user_id);
        let root = self.temp_directory.clone();
        blocking(move || {
            let names = files.names_in(&root).unwrap_or_default();
            let ours = names
                .iter()
                .filter(|name| name.starts_with(ANSWER_RUN_DIRECTORY_PREFIX));
            ours.filter(|name| {
                let directory = platform.join(&[&root, name]);
                // One that cannot be read or removed waits for the next sweep.
                files.link_stat(&directory).is_ok_and(|stat| {
                    let age_ns = i128::from(now_ms) * 1_000_000 - stat.modified_ns;
                    stat.kind == EntryKind::Directory
                        && user_id.is_none_or(|user| stat.owner == Some(user))
                        && age_ns >= i128::from(STALE_ANSWER_RUN_DIRECTORY_MS) * 1_000_000
                }) && files.remove_tree(&directory).is_ok()
            })
            .count()
        })
        .await
    }

    /// `withAnswerRunDirectory(work)`: runs `work` with a new folder, and removes the folder afterwards.
    ///
    /// When the caller stops waiting, a CLI may still be running in the folder, so it is left to the sweep.
    ///
    /// # Errors
    /// When the folder cannot be made, and with whatever `work` fails with.
    pub async fn with_answer_run_directory<T, E, Work>(
        &self,
        work: impl FnOnce(String) -> Work,
    ) -> Result<T, E>
    where
        E: From<AnswerDirectoryError>,
        Work: Future<Output = Result<T, E>>,
    {
        let prefix = self
            .platform
            .join(&[&self.temp_directory, ANSWER_RUN_DIRECTORY_PREFIX]);
        let directory = self
            .disk(move |files| files.real_path(&files.create_temp_directory(&prefix)?))
            .await?;
        let answer = work(directory.clone()).await;
        let mut delay = REMOVE_RETRY_DELAY;
        for _ in 0..REMOVE_RETRIES {
            let removed = directory.clone();
            if self
                .disk(move |files| files.remove_tree(&removed))
                .await
                .is_ok()
            {
                return answer;
            }
            tokio::time::sleep(delay).await;
            delay += REMOVE_RETRY_DELAY;
        }
        // The sweep gets what is left even now.
        let _ = self.disk(move |files| files.remove_tree(&directory)).await;
        answer
    }
}

/// `isPrivateToThisUser(directory)`: makes the folder, or closes it to others when this user made it.
fn is_private_to_user(files: &dyn Files, directory: &str, user: u32) -> bool {
    match files.create_private_directory(directory) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return false,
        _ => {}
    }
    let Ok(stat) = files.link_stat(directory) else {
        return false;
    };
    let mode = stat.mode.unwrap_or(0);
    if stat.kind != EntryKind::Directory || stat.owner != Some(user) || mode & 0o022 != 0 {
        return false;
    }
    mode & 0o077 == 0 || files.make_private(directory).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::cli::cli_print::tests::facts;
    use crate::agent::cli::cli_target::{SshCliPlace, WslCliPlace};
    use crate::files::{MemoryFiles, SystemFiles};
    use kangentic_port_fixtures::{Case, load};
    use std::collections::BTreeMap;

    /// The recorder's clock gives every file this time.
    const FILE_TIME_MS: i64 = 1_767_225_600_000;

    struct At(i64);

    impl Clock for At {
        fn now_ms(&self) -> i64 {
            self.0
        }
    }

    fn cases(name: &str) -> impl Iterator<Item = Case> {
        load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
    }

    fn directories(files: &Arc<MemoryFiles>, user: Option<u32>, root: &str) -> AnswerDirectories {
        let platform = user.map_or(Platform::Windows, |_| Platform::Linux);
        let clock = At(FILE_TIME_MS + STALE_ANSWER_RUN_DIRECTORY_MS);
        AnswerDirectories::new(files.clone(), Arc::new(clock), platform, user, root)
    }

    fn disk() -> Arc<MemoryFiles> {
        let files = BTreeMap::from([("/tmp/keep.txt".to_owned(), String::new())]);
        Arc::new(MemoryFiles::new(&files))
    }

    #[test]
    fn names_each_home_as_the_original() {
        for case in cases("answer-home-win32") {
            let home = directories(&disk(), None, &case.argument::<String>(0));
            case.assert_returns(&home.answer_home_directory());
        }
        for case in cases("answer-home-linux") {
            let home = directories(&disk(), Some(case.argument(1)), &case.argument::<String>(0));
            case.assert_returns(&home.answer_home_directory());
        }
        for case in cases("answer-home-for-place") {
            let place: serde_json::Value = case.argument(1);
            let text = |key: &str| place[key].as_str().map(str::to_owned);
            let distro = text("distro").map(|distro| {
                CliPlace::Wsl(WslCliPlace {
                    distro,
                    facts: facts(),
                    linux_cli_path: None,
                })
            });
            let host = text("hostId").map(|host_id| {
                CliPlace::Ssh(SshCliPlace {
                    host_id,
                    home: String::new(),
                    shell_name: String::new(),
                    local_home: String::new(),
                    roots: Vec::new(),
                    linux_cli_path: None,
                    files: None,
                })
            });
            let place = distro.or(host);
            case.assert_returns(&answer_home_for_place(
                &case.argument::<String>(0),
                place.as_ref(),
            ));
        }
    }

    #[tokio::test]
    async fn makes_the_home_private_and_finds_it_again() {
        let files = disk();
        let homes = directories(&files, Some(1000), "/tmp");
        files.act_as(1000);
        let home = homes.ensure_answer_home_directory().await.unwrap();
        assert_eq!(home, "/tmp/kangentic-ask-home-1000");
        assert_eq!(files.link_stat(&home).unwrap().mode, Some(0o700));
        files.set_owner(&home, 1000, 0o755);
        assert_eq!(homes.ensure_answer_home_directory().await.unwrap(), home);
        assert_eq!(files.link_stat(&home).unwrap().mode, Some(0o700));
    }

    #[tokio::test]
    async fn keeps_one_other_home_when_the_usual_one_is_not_safe() {
        type Plant = fn(&MemoryFiles, &str);
        let plants: [Plant; 3] = [
            |files, home| {
                files.create_directories(home).unwrap();
                files.set_owner(home, 1000, 0o777);
            },
            |files, home| {
                files.create_directories(home).unwrap();
                files.set_owner(home, 1001, 0o700);
            },
            |files, home| {
                files.create_directories("/tmp/planted").unwrap();
                files.link(home, "/tmp/planted");
            },
        ];
        for plant in plants {
            let files = disk();
            files.act_as(1000);
            plant(&files, "/tmp/kangentic-ask-home-1000");
            let homes = directories(&files, Some(1000), "/tmp");
            let used = homes.ensure_answer_home_directory().await.unwrap();
            assert_eq!(used, "/tmp/kangentic-ask-home-1000-000001");
            assert_eq!(homes.ensure_answer_home_directory().await.unwrap(), used);
        }
    }

    #[tokio::test]
    async fn tries_again_when_no_other_home_could_be_made() {
        let files = disk();
        files.act_as(1000);
        files
            .create_directories("/tmp/kangentic-ask-home-1000")
            .unwrap();
        files.set_owner("/tmp/kangentic-ask-home-1000", 1, 0o700);
        let homes = directories(&files, Some(1000), "/tmp");
        files.refuse_temp_directories(1);
        assert!(homes.ensure_answer_home_directory().await.is_err());
        // Nobody waits for this one to its end.
        files.refuse_temp_directories(1);
        let failing = homes.fallback_home("/tmp/kangentic-ask-home-1000");
        while failing.peek().is_none() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let used = homes.ensure_answer_home_directory().await.unwrap();
        assert_eq!(homes.ensure_answer_home_directory().await.unwrap(), used);
    }

    #[tokio::test]
    async fn sweeps_only_old_run_folders_of_this_user() {
        let files = disk();
        for (name, owner) in [
            ("answer-old", 1000),
            ("answer-theirs", 1),
            ("ask-home", 1000),
        ] {
            let path = format!("/tmp/kangentic-{name}");
            files.create_directories(&path).unwrap();
            files.set_owner(&path, owner, 0o700);
        }
        files.create_directories("/tmp/elsewhere").unwrap();
        files.link("/tmp/kangentic-answer-planted", "/tmp/elsewhere");
        files.write("/tmp/kangentic-answer-file", b"").unwrap();
        let mut homes = directories(&files, Some(1000), "/tmp");
        homes.clock = Arc::new(At(FILE_TIME_MS + STALE_ANSWER_RUN_DIRECTORY_MS - 1));
        assert_eq!(homes.sweep_stale_answer_run_directories().await, 0);
        homes.clock = Arc::new(At(FILE_TIME_MS + STALE_ANSWER_RUN_DIRECTORY_MS));
        assert_eq!(homes.sweep_stale_answer_run_directories().await, 1);
        assert!(!files.exists("/tmp/kangentic-answer-old"));
        assert!(files.exists("/tmp/kangentic-answer-theirs") && files.exists("/tmp/elsewhere"));
        let nowhere = directories(&files, Some(1000), "/missing");
        assert_eq!(nowhere.sweep_stale_answer_run_directories().await, 0);
    }

    #[tokio::test]
    async fn gives_a_run_a_folder_and_takes_it_away_on_the_real_disk() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap();
        let clock = Arc::new(crate::clock::SystemClock);
        let user = crate::files::current_user_id();
        let homes = AnswerDirectories::new(
            Arc::new(SystemFiles),
            clock,
            Platform::current(),
            user,
            root,
        );
        for fails in [false, true] {
            let answer: Result<bool, AnswerDirectoryError> = homes
                .with_answer_run_directory(|directory| async move {
                    std::fs::write(std::path::Path::new(&directory).join("a"), "x")?;
                    if fails {
                        return Err(io::Error::other("no").into());
                    }
                    Ok(directory.contains(ANSWER_RUN_DIRECTORY_PREFIX))
                })
                .await;
            assert_eq!(answer.ok(), (!fails).then_some(true));
            assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
        }
        let home = homes.ensure_answer_home_directory().await.unwrap();
        assert!(std::fs::metadata(&home).unwrap().is_dir());
        assert_eq!(homes.ensure_answer_home_directory().await.unwrap(), home);
    }

    /// A CLI that was just ended may still hold its folder, and its answer counts all the same.
    #[tokio::test(start_paused = true)]
    async fn asks_again_to_remove_a_run_folder_that_is_held_and_keeps_the_answer() {
        // Refused twice it goes on the next try. Refused every time it is left for the sweep.
        for (refused, is_left) in [(2, false), (u32::MAX, true)] {
            let files = disk();
            let homes = directories(&files, None, "/tmp");
            files.refuse_removals(refused);
            let answer: Result<String, AnswerDirectoryError> = homes
                .with_answer_run_directory(|directory| async move { Ok(directory) })
                .await;
            let directory = answer.unwrap();
            assert_eq!(files.exists(&directory), is_left, "{refused}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn gives_no_home_when_the_temporary_folder_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("missing");
        let homes = AnswerDirectories::new(
            Arc::new(SystemFiles),
            Arc::new(crate::clock::SystemClock),
            Platform::current(),
            crate::files::current_user_id(),
            root.to_str().unwrap(),
        );
        assert!(homes.ensure_answer_home_directory().await.is_err());
        assert!(!root.exists());
    }
}

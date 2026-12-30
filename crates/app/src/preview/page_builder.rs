//! The page of a preview: which one its window shows, and `dx`, which builds the next one behind it.
//!
//! The window never waits for `dx`. It gets the page that an earlier preview kept, at once, whether that is the newest or not.
//! `dx` starts beside it. Once it has built the page, the window either shows that very page and goes on, or loads the new one.

use std::fs::{self, File};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use super::children::{Builder, Pace};
use super::core_updates::named_in;
use super::front::{Front, Heard, Page};
use super::kept_page::{Contents, MadeFrom, built_page, is_code, name_code, parts_of};
use super::shelf::Shelf;
use super::state::{Screen, words_of_compiler};
use crate::error::AppError;
use crate::live::{Styles, Tools, page_server, tools_of_page};
use crate::page_step::{self, KeptFor};

/// How long a server of the page that did not start is left alone. Whoever broke it is about to mend it.
const SERVER_AGAIN: Duration = Duration::from_secs(15);

/// In the live folder, the page of this worktree.
pub const KEPT: &str = "kept";

/// What a file that was saved is to the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPage {
    Yes,
    No,
    /// `dx` has to start again: it reads what a crate depends on only then.
    StartsAgain,
    /// The first page is still built, and only then somebody knows what it is made from.
    NotKnownYet,
}

/// The page of the window and its builder, as `updates.rs` sees them.
pub trait Pages {
    /// Starts the builder, in place of the one that runs. The window stays as it is.
    fn start(&mut self);
    /// Goes on with what has come about, and says it to the `screen`. Called again and again.
    fn look(&mut self, screen: &mut Screen, say: &dyn Fn(&str));
    /// Whether a change of this file, by its path in the checkout, can change the page.
    fn concerns(&self, name: &str, in_program: bool) -> InPage;
    /// Whether `dx` has built its first page. Before that it answers no save.
    fn takes_updates(&self) -> bool;
    fn has_page(&self) -> bool;
    /// Whether a window runs the page that is served now.
    fn is_on_screen(&self) -> bool;
    /// `None` when the page is that of the last save.
    fn why_earlier(&self) -> Option<&str>;
    /// Whether a new page is ready, and nobody wants to lose what the window shows.
    fn waits_for_the_restart(&self) -> bool;
    /// The next window opens with the newest page that is there.
    fn window_is_gone(&mut self);
}

/// What it takes to start `dx`, for a thread of its own.
struct How {
    checkout: PathBuf,
    /// What the builds of the page keep from one preview to the next.
    folder: PathBuf,
    tools: Tools,
    /// The tools and what they are told, as the key of a page names them.
    words: String,
    log: PathBuf,
    pace: Pace,
}

impl How {
    fn say_to(&self) -> std::io::Result<File> {
        File::options().append(true).create(true).open(&self.log)
    }

    fn start(&self) -> Result<Running, AppError> {
        let failed = |what: &'static str| AppError::io(format!("{what} did not start"));
        let log = self
            .say_to()
            .map_err(AppError::io("cannot write the log of the preview"))?;
        // Before the server, so the page has its styles.
        let styles = self.tools.tailwind(&self.checkout, Styles::Once);
        finish_quietly(Builder::start(styles, &log, self.pace).map_err(failed("tailwindcss"))?)?;
        // Held until `dx` takes it, so no other program gets it in between.
        let reserved = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(AppError::io("cannot find a free port"))?;
        let address = reserved
            .local_addr()
            .map_err(AppError::io("cannot find a free port"))?;
        let since = SystemTime::now();
        let mut server = page_server(
            &self.tools,
            &self.checkout,
            &self.folder,
            &self.log,
            address.port(),
            None,
        )?;
        let kept_for = KeptFor {
            kept: self.folder.join(KEPT),
            checkout: self.checkout.clone(),
            tools: self.words.clone(),
            since,
        };
        server.command.env(page_step::KEPT, kept_for.text());
        drop(reserved);
        let builder = Builder::start(server.command, &log, self.pace).map_err(failed("dx"))?;
        let styles = self.tools.tailwind(&self.checkout, Styles::Always);
        Ok(Running {
            builder,
            _styles: Builder::start(styles, &log, self.pace).map_err(failed("tailwindcss"))?,
            address,
            public: server.public,
            sources: server.sources,
            since,
        })
    }
}

/// The programs that build the page while somebody edits it.
struct Running {
    builder: Builder,
    _styles: Builder,
    address: SocketAddr,
    /// Where `dx` puts the finished page.
    public: PathBuf,
    /// Where Cargo lists what it read for the page.
    sources: PathBuf,
    since: SystemTime,
}

/// What `dx` does with the page that waits for the restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    /// All that it was told is in the page.
    Done,
    Runs,
    /// The last build did not work, and that stands until the next one does.
    Failed,
}

impl Work {
    fn after(self, heard: &Heard) -> Self {
        match heard {
            Heard::Building => Self::Runs,
            Heard::Failed => Self::Failed,
            Heard::Built | Heard::Patch => Self::Done,
            _ => self,
        }
    }

    /// What the screen hears of something that went to the page that waits, which the window gets with it. `None` when nothing is
    /// finished by it: Tailwind writes its styles during a build too.
    fn heard_of_waiting(self, heard: &Heard) -> Option<Heard> {
        match (heard, self) {
            (Heard::Patch, _) | (_, Self::Done) => Some(Heard::Built),
            (_, Self::Runs) => None,
            (_, Self::Failed) => Some(Heard::Failed),
        }
    }
}

pub struct PageBuilder {
    how: Arc<How>,
    front: Front,
    heard: Receiver<(Heard, SystemTime)>,
    shelf: Shelf,
    starting: Option<JoinHandle<Result<Running, AppError>>>,
    running: Option<Running>,
    again: Option<Instant>,
    /// What the page that is shown was made from.
    made_from: Option<MadeFrom>,
    /// What differs, while the window shows no page yet or one of an earlier build.
    why_earlier: Option<String>,
    takes_updates: bool,
    /// A new page waits until the window opens again, because somebody works in the one that it shows.
    waits: bool,
    /// The page that waits, and where its builder is.
    held: Option<(Page, SocketAddr)>,
    work: Work,
    /// How long the log was when the last build began. What the compiler says comes after it.
    said_before: u64,
}

impl PageBuilder {
    /// Shows the page that was kept, when there is one. `folder` is what the builds of the page keep from one preview to the next.
    pub fn open(
        listener: TcpListener,
        checkout: &Path,
        (folder, shelf): (&Path, Shelf),
        tools: Tools,
        log: &Path,
        (pace, waits): (Pace, bool),
    ) -> Result<Self, AppError> {
        let words = tools_of_page(checkout)?;
        let (tell, heard) = channel();
        let front = Front::start(listener, tell).map_err(AppError::io("cannot serve the page"))?;
        let found = shelf.best(checkout, &words);
        let why_earlier = match &found {
            None => Some("no page was kept".to_owned()),
            Some(found) => found
                .differs
                .first()
                .map(|name| format!("{name} differs in it")),
        };
        let made_from = found.map(|found| {
            front.show(Page {
                id: found.id,
                folder: found.folder,
            });
            found.made_from
        });
        Ok(Self {
            how: Arc::new(How {
                checkout: checkout.to_owned(),
                folder: folder.to_owned(),
                tools,
                words,
                log: log.to_owned(),
                pace,
            }),
            front,
            heard,
            shelf,
            starting: None,
            running: None,
            again: None,
            made_from,
            why_earlier,
            takes_updates: false,
            waits,
            held: None,
            work: Work::Done,
            said_before: 0,
        })
    }

    fn failed(&mut self, why: &str, screen: &mut Screen, say: &dyn Fn(&str)) {
        say(&format!("{why}. The window waits, and it is tried again."));
        self.again = Some(Instant::now() + SERVER_AGAIN);
        let words = words_since(&self.how.log, self.said_before);
        screen.page_failed(format!("{why}.\n{words}"));
    }

    /// `dx` has a whole page. The window goes on with its own when that is the same. False when no page is taken.
    fn take_built(&mut self, screen: &mut Screen, say: &dyn Fn(&str)) -> bool {
        // The last word of one that was stopped.
        let Some(running) = &self.running else {
            return false;
        };
        let (address, since) = (running.address, running.since);
        let sources: Vec<PathBuf> = named_in(&running.sources).collect();
        let built = match name_code(&running.public).and_then(|()| built_page(&running.public)) {
            Ok(built) => built,
            Err(error) => {
                self.failed(
                    &format!("the page that dx built cannot be read: {error}"),
                    screen,
                    say,
                );
                return false;
            }
        };
        let id = built.id.clone();
        let made_from = MadeFrom::read(
            &mut Contents::of(&self.how.checkout),
            &sources,
            &self.how.words,
        );
        let is_shown = self.front.shows().is_some_and(|shown| shown.id == id);
        // Without the list of the compiler nobody could tell later whether it is an old one.
        let is_whole = !sources.is_empty() && !made_from.changed_since(&self.how.checkout, since);
        let is_held = self.waits && !is_shown && self.is_on_screen();
        // From the folder of `dx`, because the patches and the new styles come there.
        if is_held {
            say("The new page is built. The window gets it when the app starts again.");
        } else if is_shown {
            say("The page of the window is the newest one, and takes live updates now.");
        } else if self.has_page() {
            say("The new page is built, and the window loads it.");
        } else {
            say("The page is built.");
        }
        if is_held {
            self.front.part();
            self.held = Some((built.clone(), address));
        } else {
            self.held = None;
            self.front.show(built.clone());
            self.front.join(address, id);
        }
        // The one that was shown already came from there.
        if is_whole && !is_shown {
            let kept = parts_of(&built.folder, is_code)
                .and_then(|parts| self.shelf.keep(&built.id, &parts, &made_from));
            if let Err(error) = kept {
                say(&format!(
                    "the next preview has to wait for its page, because this one was not kept: {error}"
                ));
            }
        }
        self.made_from = Some(made_from);
        self.why_earlier = is_held.then(|| "the new one waits for a restart".to_owned());
        self.takes_updates = !is_held;
        true
    }

    /// Tells the window what it would get from a restart.
    pub fn say_stale(&self, names: &[&str]) {
        self.front.say_stale(names);
    }

    fn log_length(&self) -> u64 {
        fs::metadata(&self.how.log).map_or(0, |about| about.len())
    }
}

/// What this file is to a page that was made from these.
fn place_in(made_from: &MadeFrom, name: &str, in_program: bool) -> InPage {
    let is_known = made_from.has(name);
    if name.ends_with("Cargo.toml") || name == "Cargo.lock" || name.ends_with("Dioxus.toml") {
        return if is_known {
            InPage::StartsAgain
        } else {
            InPage::No
        };
    }
    // A module that is new. When the page has nothing from it, the builder says nothing either.
    let is_new = || {
        let lib = name
            .split_once("/src/")
            .map(|(folder, _)| format!("{folder}/src/lib.rs"));
        name.ends_with(".rs") && lib.is_some_and(|lib| made_from.has(&lib))
    };
    if is_known || (!in_program && is_new()) {
        InPage::Yes
    } else {
        InPage::No
    }
}

impl Pages for PageBuilder {
    fn takes_updates(&self) -> bool {
        self.takes_updates
    }

    fn has_page(&self) -> bool {
        self.front.shows().is_some()
    }

    fn is_on_screen(&self) -> bool {
        self.front.is_on_screen()
    }

    fn why_earlier(&self) -> Option<&str> {
        self.why_earlier.as_deref()
    }

    fn waits_for_the_restart(&self) -> bool {
        self.held.is_some()
    }

    fn window_is_gone(&mut self) {
        if let Some((page, address)) = self.held.take() {
            let id = page.id.clone();
            self.front.show(page);
            self.front.join(address, id);
            self.why_earlier = None;
            self.takes_updates = true;
        }
    }

    fn start(&mut self) {
        self.takes_updates = false;
        self.front.leave();
        // What the last one said is not about the next one.
        while self.heard.try_recv().is_ok() {}
        self.running = None;
        self.again = None;
        // Its builder is gone, and no other one could patch it. The next page is offered in its place.
        self.held = None;
        self.work = Work::Done;
        self.said_before = self.log_length();
        let how = Arc::clone(&self.how);
        self.starting = Some(thread::spawn(move || how.start()));
    }

    fn concerns(&self, name: &str, in_program: bool) -> InPage {
        let made_from = self.made_from.as_ref();
        made_from.map_or(InPage::NotKnownYet, |made_from| {
            place_in(made_from, name, in_program)
        })
    }

    fn look(&mut self, screen: &mut Screen, say: &dyn Fn(&str)) {
        if self.starting.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(started) = self.starting.take()
        {
            match started.join() {
                Ok(Ok(running)) => {
                    // Whoever edits a screen wants its patch at once, and not one more build for each.
                    let compiles = self.waits.then(|| self.how.checkout.clone());
                    self.front.follow(running.address, compiles);
                    self.running = Some(running);
                }
                Ok(Err(error)) => self.failed(&error.to_string(), screen, say),
                Err(_) => self.failed("the start of the page's server did not end", screen, say),
            }
        }
        if self
            .running
            .as_mut()
            .is_some_and(|running| !running.builder.runs())
        {
            self.running = None;
            self.front.leave();
            self.failed("dx has ended", screen, say);
        }
        if self.again.is_some_and(|again| again <= Instant::now()) {
            say("Starting the page's server again.");
            self.start();
        }
        while let Ok((heard, at)) = self.heard.try_recv() {
            self.work = self.work.after(&heard);
            let (log, from) = (self.how.log.clone(), self.said_before);
            match heard {
                Heard::Building => {
                    self.said_before = self.log_length();
                    screen.began(at);
                }
                Heard::Built if !self.take_built(screen, say) => continue,
                Heard::Markup | Heard::Styles | Heard::Patch | Heard::PatchAgain
                    if self.held.is_some() =>
                {
                    if let Some(heard) = self.work.heard_of_waiting(&heard) {
                        screen.heard(&heard, Instant::now(), || words_since(&log, from));
                    }
                    continue;
                }
                // Nobody has got it. A window that opens gets it then, and it is heard once more.
                Heard::Markup | Heard::Styles if !self.is_on_screen() => continue,
                Heard::Markup | Heard::Styles => screen.went_out(&heard, at),
                _ => {}
            }
            screen.heard(&heard, Instant::now(), || {
                words_since(&log, self.said_before)
            });
        }
    }
}

fn finish_quietly(mut styles: Builder) -> Result<(), AppError> {
    loop {
        match styles
            .ended()
            .map_err(AppError::io("cannot wait for tailwindcss"))?
        {
            Some(ended) if ended.success() => return Ok(()),
            Some(_) => {
                return Err(AppError::ToolFailed {
                    program: "tailwindcss",
                });
            }
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// What was written to the log from there on.
pub fn words_since(log: &Path, from: u64) -> String {
    let text = fs::read(log).unwrap_or_default();
    let from = usize::try_from(from).unwrap_or(usize::MAX).min(text.len());
    words_of_compiler(&String::from_utf8_lossy(
        text.get(from..).unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_sorted_by_what_the_page_is_made_from() {
        let checkout = tempfile::tempdir().unwrap();
        for name in ["lib.rs", "card.rs"] {
            let file = checkout.path().join("crates/screen/src").join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        let sources =
            ["lib.rs", "card.rs"].map(|name| checkout.path().join("crates/screen/src").join(name));
        let made_from = MadeFrom::read(&mut Contents::of(checkout.path()), &sources, "");
        for (name, in_program, place) in [
            ("crates/screen/src/card.rs", true, InPage::Yes),
            ("crates/screen/src/new.rs", false, InPage::Yes),
            // The compiler of the page did not read it, and that of the program did.
            ("crates/screen/src/core.rs", true, InPage::No),
            ("crates/other/src/new.rs", false, InPage::No),
            ("crates/screen/Cargo.toml", true, InPage::StartsAgain),
            ("Cargo.lock", true, InPage::StartsAgain),
            ("crates/other/Cargo.toml", true, InPage::No),
        ] {
            assert_eq!(place_in(&made_from, name, in_program), place, "{name}");
        }
    }

    /// Else half a merge would be offered, or one that does not build.
    #[test]
    fn styles_finish_no_page_that_waits_while_it_is_built() {
        let heard = |before: &[Heard], heard: Heard| {
            let work = before.iter().fold(Work::Done, Work::after);
            work.after(&heard).heard_of_waiting(&heard)
        };
        let small = || [Heard::Styles, Heard::Markup, Heard::PatchAgain];
        for word in small() {
            assert_eq!(heard(&[], word), Some(Heard::Built), "it is all there is");
        }
        for word in small() {
            assert_eq!(heard(&[Heard::Building], word), None);
        }
        for word in small() {
            let failed = [Heard::Building, Heard::Failed, Heard::Styles];
            assert_eq!(heard(&failed, word), Some(Heard::Failed));
        }
        let built = Some(Heard::Built);
        assert_eq!(heard(&[Heard::Building], Heard::Patch), built);
        let mended = [
            Heard::Building,
            Heard::Failed,
            Heard::Building,
            Heard::Patch,
        ];
        assert_eq!(heard(&mended, Heard::Styles), built);
    }

    #[test]
    fn the_words_begin_where_the_build_began() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        assert_eq!(words_since(&log, 7), "");
        fs::write(&log, "error: old\nerror: new\n").unwrap();
        assert_eq!(words_since(&log, 11), "error: new");
        assert_eq!(words_since(&log, 99), "", "the log was started over");
    }
}

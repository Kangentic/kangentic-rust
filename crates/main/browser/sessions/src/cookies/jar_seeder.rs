//! Shares a project's sign-ins between its tasks, and keeps each task's own dev server apart.
//!
//! What a page signs in to is copied to the project's identity jar, and from there into each jar before its
//! page loads. Cookies of this computer's servers go in neither direction. Signing out is not shared.
//!
//! The original copies a cookie out as it changes. This browser does not tell when one does. So a jar is
//! compared with what it held before, after each load and every two seconds while its page is there
//! ([`JarSeeder::follow`]), when that page has closed, and before any jar of the project takes from the identity jar.
//! Only that taking reads the identity jar, so a page gets the same cookies either way.
//!
//! The browser needs a page to read a jar, and making one takes it longer than all else that a new pane waits for. No page
//! is ever in the identity jar, so only this module changes it, and what it holds is remembered.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use kangentic_browser_cdp::{Machine, Subscription};
use kangentic_shared_domain::browser::{BROWSER_PARTITION, browser_partition_for_project_identity};
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;
use tokio::time::timeout;

use crate::cookies::{
    Cookie, CookieCopyFilter, CookieJar, CookieJarError, cookie_to_set_details,
    is_local_cookie_domain, write_cookies,
};
use crate::registry::guests::Guest;
use crate::sync::lock;

/// How long after the last copy the identity jar is written to disk.
pub const IDENTITY_FLUSH_DELAY: Duration = Duration::from_secs(2);

/// How often the jar of an open page is looked at. A page can sign in and load no document after it, and the app can
/// quit then. The original has the sign-in on disk two seconds later.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Finds a jar by its partition name, `persist:kng-<project>-<task>`.
pub trait CookieJars: Send + Sync {
    fn jar(&self, partition: &str) -> Arc<dyn CookieJar>;
}

/// A jar this run has filled from the identity jar.
#[derive(Default)]
struct KnownJar {
    identity: String,
    /// What it held at the last look. `None` until it could be read once. The lock keeps looks and copies of
    /// one jar apart.
    seen: Arc<tokio::sync::Mutex<Option<Vec<Cookie>>>>,
    /// A page used it since the last look, so it can hold a sign-in nobody has seen.
    was_used: AtomicBool,
    running: Mutex<Option<watch::Receiver<bool>>>,
    flush: Mutex<Option<AbortHandle>>,
}

struct Seeder {
    jars: Arc<dyn CookieJars>,
    machine: Arc<dyn Machine>,
    runtime: Handle,
    known: Mutex<BTreeMap<String, Arc<KnownJar>>>,
    remembered: Mutex<HashMap<String, Arc<Remembered>>>,
}

#[derive(Default)]
struct Remembered {
    /// The cookies of an identity jar. `None` until they were read. The lock is held while the jar changes. Whoever takes
    /// [`KnownJar::seen`] too takes that first.
    cookies: tokio::sync::Mutex<Option<Vec<Cookie>>>,
    /// How often the jar was emptied. A sign-in that was read before the last time does not go back into it.
    times_emptied: AtomicU64,
}

pub struct JarSeeder(Arc<Seeder>);

impl JarSeeder {
    #[must_use]
    pub fn new(jars: Arc<dyn CookieJars>, machine: Arc<dyn Machine>, runtime: Handle) -> Self {
        Self(Arc::new(Seeder {
            jars,
            machine,
            runtime,
            known: Mutex::default(),
            remembered: Mutex::default(),
        }))
    }

    /// Copies the project's sign-ins into a jar. Wait for it before the jar's page loads. It starts at the
    /// call, never fails, and callers that come meanwhile share one copy.
    pub fn sync_from_identity(
        &self,
        partition: &str,
        project: Option<&str>,
    ) -> impl Future<Output = ()> + Send + use<> {
        let mut done = self.start_sync(partition, project);
        async move {
            if let Some(done) = &mut done {
                // It is dropped only when the app closes.
                let _ = done.wait_for(|is_done| *is_done).await;
            }
        }
    }

    fn start_sync(&self, partition: &str, project: Option<&str>) -> Option<watch::Receiver<bool>> {
        let project = project.filter(|project| !project.is_empty())?;
        let identity = browser_partition_for_project_identity(Some(project));
        if partition == identity || partition == BROWSER_PARTITION {
            return None;
        }
        let known = Arc::clone(
            lock(&self.0.known)
                .entry(partition.to_owned())
                .or_insert_with(|| {
                    Arc::new(KnownJar {
                        identity,
                        ..KnownJar::default()
                    })
                }),
        );
        let (finish, done) = watch::channel(false);
        {
            let mut running = lock(&known.running);
            if let Some(running) = &*running {
                return Some(running.clone());
            }
            *running = Some(done.clone());
        }
        let (seeder, partition) = (Arc::clone(&self.0), partition.to_owned());
        self.0.runtime.spawn(async move {
            if let Err(error) = seeder.sync(&partition, &known).await {
                tracing::warn!("[browser-pane] jar sync failed for {partition}: {error}");
            }
            *lock(&known.running) = None;
            finish.send_replace(true);
        });
        Some(done)
    }

    /// Copies what a page signed in to since the last look to the identity jar. Does nothing for a jar that was
    /// never filled in this run.
    pub async fn write_back(&self, partition: &str) {
        self.0.write_back_known(partition).await;
    }

    /// The page that a jar was filled for has closed, and no address was ever opened in it. So there is no news in the jar,
    /// and the next page of the project need not wait until somebody looked.
    pub fn nobody_used(&self, partition: &str) {
        if let Some(known) = lock(&self.0.known).get(partition) {
            known.was_used.store(false, Ordering::SeqCst);
        }
    }

    /// Empties a jar with this. No task gets what an identity jar held before. Begin `emptying` only when it is waited for,
    /// or a copy that runs still writes what it read before.
    pub async fn empty<Output>(
        &self,
        partition: &str,
        emptying: impl Future<Output = Output>,
    ) -> Output {
        let remembered = self.0.remembered(partition);
        let mut cookies = remembered.cookies.lock().await;
        *cookies = None;
        let output = emptying.await;
        remembered.times_emptied.fetch_add(1, Ordering::SeqCst);
        output
    }

    /// Does [`JarSeeder::write_back`] after each document of this page and every [`LOOK_EVERY`], for as long as the
    /// page is there, and once more when it has closed. Call it before the page's first load.
    pub fn follow(&self, guest: &Guest) {
        // A look at the page before this one can still be running, and takes the jar for one that no page uses.
        if let Some(known) = lock(&self.0.known).get(&guest.jar) {
            known.was_used.store(true, Ordering::SeqCst);
        }
        let (seeder, partition) = (Arc::clone(&self.0), guest.jar.clone());
        guest.keep(guest.page.on_dom_ready(Box::new(move || {
            let (seeder, partition) = (Arc::clone(&seeder), partition.clone());
            let runtime = seeder.runtime.clone();
            runtime.spawn(async move { seeder.write_back_known(&partition).await });
        })));
        let is_over = Arc::new(Notify::new());
        let gone = Arc::clone(&is_over);
        guest.keep(guest.page.on_gone(Box::new(move || gone.notify_one())));
        guest.keep(Subscription::new(EndsLooks(Arc::clone(&is_over))));
        let (seeder, partition) = (Arc::clone(&self.0), guest.jar.clone());
        self.0.runtime.spawn(async move {
            // It ends between two looks only. One that is stopped can have copied half of a sign-in.
            while timeout(LOOK_EVERY, is_over.notified()).await.is_err() {
                // A look at a jar with no page would open one.
                if seeder.jars.jar(&partition).is_open() {
                    seeder.write_back_known(&partition).await;
                }
            }
            // Or the next pane of the project would have to wait for this one.
            seeder.write_back_known(&partition).await;
        });
    }
}

/// Ends the looks at a page that nobody holds any more.
struct EndsLooks(Arc<Notify>);

impl Drop for EndsLooks {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

/// The cookies that are not in `before` just like that. By name, because a jar can hold thousands and is looked at after
/// each document.
fn not_among(before: &[Cookie], cookies: &[Cookie]) -> Vec<Cookie> {
    let mut by_name: HashMap<&str, Vec<&Cookie>> = HashMap::with_capacity(before.len());
    for cookie in before {
        by_name.entry(&cookie.name).or_default().push(cookie);
    }
    let is_known = |cookie: &&Cookie| {
        by_name
            .get(cookie.name.as_str())
            .is_some_and(|same| same.contains(cookie))
    };
    cookies
        .iter()
        .filter(|cookie| !is_known(cookie))
        .cloned()
        .collect()
}

impl Seeder {
    fn now_seconds(&self) -> i64 {
        self.machine.now().as_millisecond().div_euclid(1000)
    }

    fn remembered(&self, identity: &str) -> Arc<Remembered> {
        Arc::clone(
            lock(&self.remembered)
                .entry(identity.to_owned())
                .or_default(),
        )
    }

    async fn identity_cookies(&self, identity: &str) -> Result<Vec<Cookie>, CookieJarError> {
        let remembered = self.remembered(identity);
        let mut remembered = remembered.cookies.lock().await;
        if let Some(cookies) = &*remembered {
            return Ok(cookies.clone());
        }
        let cookies = self.jars.jar(identity).cookies().await?;
        Ok(remembered.insert(cookies).clone())
    }

    async fn sync(&self, partition: &str, known: &Arc<KnownJar>) -> Result<(), CookieJarError> {
        let others: Vec<_> = lock(&self.known)
            .iter()
            .filter(|(_, other)| other.identity == known.identity)
            .map(|(partition, other)| (partition.clone(), Arc::clone(other)))
            .collect();
        let jar = self.jars.jar(partition);
        // A page can have closed right after a sign-in, before anybody looked.
        let bring_news = join_all(others.iter().map(|(other_partition, other)| async move {
            let is_open = || self.jars.jar(other_partition).is_open();
            if other.was_used.load(Ordering::SeqCst) || (other_partition != partition && is_open())
            {
                self.write_back(other_partition, other).await;
            }
        }));
        // The first read of the identity jar takes long, so it is made meanwhile. What it holds is taken below, after the news
        // has come, and a read that failed is made again there.
        let _ = tokio::join!(bring_news, self.identity_cookies(&known.identity));
        let mut seen = Arc::clone(&known.seen).lock_owned().await;
        // By the page this copy is for, also when the copy fails.
        known.was_used.store(true, Ordering::SeqCst);
        let copied = match self.identity_cookies(&known.identity).await {
            Ok(cookies) => {
                let filter = CookieCopyFilter::default();
                write_cookies(cookies, &*jar, &filter, self.now_seconds()).await;
                Ok(())
            }
            Err(error) => Err(error),
        };
        // What the jar holds before the page loads is no news, also after a copy that failed. The page does not wait for
        // the answer, because the first question about a new jar takes the browser longer than a page.
        let asked = jar.ask_cookies().await;
        self.runtime.spawn(async move {
            let mut cookies = match asked {
                Ok(answer) => answer.await,
                Err(error) => Err(error),
            };
            if cookies.is_err() {
                // At once, or a sign-in until the next look would pass for one that was there before.
                cookies = jar.cookies().await;
            }
            if let Ok(cookies) = cookies {
                *seen = Some(cookies);
            }
        });
        copied
    }

    async fn write_back_known(&self, partition: &str) {
        let known = lock(&self.known).get(partition).cloned();
        if let Some(known) = known {
            self.write_back(partition, &known).await;
        }
    }

    async fn write_back(&self, partition: &str, known: &Arc<KnownJar>) {
        let mut seen = known.seen.lock().await;
        let jar = self.jars.jar(partition);
        let remembered = self.remembered(&known.identity);
        let times_emptied = remembered.times_emptied.load(Ordering::SeqCst);
        // Asked before the look: a page that closes during it leaves the jar to be looked at once more.
        known.was_used.store(jar.is_open(), Ordering::SeqCst);
        let Ok(cookies) = jar.cookies().await else {
            known.was_used.store(true, Ordering::SeqCst);
            return;
        };
        let news = seen.as_deref().map(|before| not_among(before, &cookies));
        *seen = Some(cookies);
        let Some(news) = news.filter(|news| !news.is_empty()) else {
            return;
        };
        let identity = self.jars.jar(&known.identity);
        let mut identity_cookies = remembered.cookies.lock().await;
        if remembered.times_emptied.load(Ordering::SeqCst) != times_emptied {
            // The person cleared these.
            return;
        }
        let mut has_copied = false;
        for cookie in &news {
            if is_local_cookie_domain(cookie.domain.as_deref().unwrap_or_default()) {
                continue;
            }
            if let Ok(details) = cookie_to_set_details(cookie, self.now_seconds()) {
                // One that fails is copied when it changes again.
                has_copied |= identity.set(details).await.is_ok();
            }
        }
        if has_copied {
            // As the browser has them. A read that fails is made again when a task takes them.
            *identity_cookies = identity.cookies().await.ok();
            self.flush_later(known, identity);
        }
    }

    fn flush_later(&self, known: &KnownJar, identity: Arc<dyn CookieJar>) {
        let flush = self.runtime.spawn(async move {
            tokio::time::sleep(IDENTITY_FLUSH_DELAY).await;
            // The copies serve this run either way.
            let _ = identity.flush().await;
        });
        if let Some(earlier) = lock(&known.flush).replace(flush.abort_handle()) {
            earlier.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cookies::CookieSameSite;

    #[test]
    fn finds_the_cookies_that_changed_among_many() {
        let cookie = |number: usize, value: &str| Cookie {
            name: format!("name-{}", number % 40),
            value: value.to_owned(),
            domain: Some(format!("host-{number}.example.com")),
            path: Some("/".to_owned()),
            secure: true,
            http_only: false,
            host_only: true,
            same_site: CookieSameSite::default(),
            expiration_date: Some(2_000_000_000.5),
        };
        let before: Vec<_> = (0..400).map(|number| cookie(number, "old")).collect();
        let mut after = before.clone();
        after.reverse();
        after[7].value = "new".to_owned();
        after[9].expiration_date = None;
        after.push(cookie(400, "old"));
        let one_by_one: Vec<_> = after
            .iter()
            .filter(|cookie| !before.contains(cookie))
            .cloned()
            .collect();
        assert_eq!(one_by_one.len(), 3);
        assert_eq!(not_among(&before, &after), one_by_one);
        assert_eq!(not_among(&before, &before), []);
    }
}

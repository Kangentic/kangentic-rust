//! Copying cookies, sharing a project's sign-ins, and deleting jars nobody owns.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kangentic_browser_sessions::cookies::jar_seeder::{CookieJars, JarSeeder, LOOK_EVERY};
use kangentic_browser_sessions::cookies::jar_sweep::{
    JarOwners, JarSweepSummary, SavedJar, SavedJars, project_partitions, read_task_ids,
    sweep_orphaned_jars,
};
use kangentic_browser_sessions::cookies::{
    Cookie, CookieCopyFilter, CookieDetails, CookieJar, CookieJarError, CookieSameSite, JarReply,
    cookie_domain_matches, cookie_to_set_details, copy_cookies, is_local_cookie_domain,
};
use kangentic_shared_domain::browser::{BROWSER_PARTITION, browser_partition_for_project_identity};
use serde::Deserialize;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::time::sleep;

use crate::cases;
use crate::fakes::World;

/// How long a new jar takes to answer a question that nobody has to wait for.
const ANSWERS_AFTER: Duration = Duration::from_millis(50);

/// A clone is the same jar.
#[derive(Clone, Default)]
struct FakeJar(Arc<Mutex<JarState>>);

#[derive(Default)]
struct JarState {
    cookies: Vec<Cookie>,
    written: Vec<CookieDetails>,
    reads: usize,
    flushes: usize,
    is_open: bool,
    unreadable: bool,
    refuses: Vec<String>,
    refuses_flush: bool,
    /// The question itself fails, and not only its answer.
    refuses_question: bool,
}

impl FakeJar {
    fn lock(&self) -> MutexGuard<'_, JarState> {
        self.0.lock().unwrap()
    }

    fn written_names(&self) -> Vec<String> {
        let state = self.lock();
        state
            .written
            .iter()
            .map(|details| details.name.clone())
            .collect()
    }

    /// What a page's own sign-in does.
    fn sign_in(&self, cookie: Cookie) {
        self.lock().cookies.push(cookie);
    }
}

impl CookieJar for FakeJar {
    fn is_open(&self) -> bool {
        self.lock().is_open
    }
    fn cookies(&self) -> JarReply<Vec<Cookie>> {
        let jar = self.clone();
        Box::pin(async move {
            sleep(Duration::from_millis(1)).await;
            let mut state = jar.lock();
            state.reads += 1;
            if state.unreadable {
                return Err(CookieJarError("jar read failed".to_owned()));
            }
            Ok(state.cookies.clone())
        })
    }
    /// What it holds at the question, and not when the answer comes.
    fn ask_cookies(&self) -> JarReply<JarReply<Vec<Cookie>>> {
        let jar = self.clone();
        Box::pin(async move {
            let mut state = jar.lock();
            state.reads += 1;
            if state.refuses_question {
                return Err(CookieJarError("jar read failed".to_owned()));
            }
            let cookies = state.cookies.clone();
            let is_unreadable = state.unreadable;
            Ok(Box::pin(async move {
                sleep(ANSWERS_AFTER).await;
                if is_unreadable {
                    return Err(CookieJarError("jar read failed".to_owned()));
                }
                Ok(cookies)
            }) as JarReply<_>)
        })
    }
    fn set(&self, details: CookieDetails) -> JarReply<()> {
        let mut state = self.lock();
        if state.refuses.contains(&details.name) {
            return Box::pin(async { Err(CookieJarError("Failed to set cookie".to_owned())) });
        }
        let host = details.url.split('/').nth(2).unwrap().to_owned();
        state.cookies.retain(|cookie| cookie.name != details.name);
        state.cookies.push(Cookie {
            name: details.name.clone(),
            value: details.value.clone(),
            host_only: details.domain.is_none(),
            domain: Some(details.domain.clone().unwrap_or(host)),
            path: Some(details.path.clone()),
            secure: details.secure,
            http_only: details.http_only,
            same_site: details.same_site,
            expiration_date: details.expiration_date,
        });
        state.written.push(details);
        Box::pin(async {
            sleep(Duration::from_millis(1)).await;
            Ok(())
        })
    }
    fn flush(&self) -> JarReply<()> {
        let mut state = self.lock();
        state.flushes += 1;
        let refuses = state.refuses_flush;
        Box::pin(async move {
            if refuses {
                Err(CookieJarError("no store".to_owned()))
            } else {
                Ok(())
            }
        })
    }
}

#[test]
fn knows_the_cookies_of_this_computer() {
    for case in cases("cookie-is-local") {
        case.assert_returns(&is_local_cookie_domain(&case.argument::<String>(0)));
    }
}

#[test]
fn matches_a_domain_and_what_is_below_it() {
    for case in cases("cookie-domain-matches") {
        let has_filter = case
            .raw_argument(1)
            .is_some_and(serde_json::Value::is_array);
        let domains = if has_filter {
            case.argument::<Vec<String>>(1)
        } else {
            Vec::new()
        };
        case.assert_returns(&cookie_domain_matches(
            &case.argument::<String>(0),
            &domains,
        ));
    }
}

#[test]
fn writes_a_cookie_as_the_same_cookie() {
    for case in cases("cookie-to-set-details") {
        case.assert_returns(
            &match cookie_to_set_details(&case.argument(0), case.argument(1)) {
                Ok(details) => json!({ "details": details }),
                Err(reason) => json!({ "skipReason": reason }),
            },
        );
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedFilter {
    include_domains: Option<Vec<String>>,
    exclude_local: Option<bool>,
}

#[tokio::test(start_paused = true)]
async fn copies_a_jar() {
    // The recording's clock, 2026-01-01T00:00:00.900Z, in whole seconds.
    const NOW: i64 = 1_767_225_600;
    for case in cases("copy-cookies") {
        let (source, target) = (FakeJar::default(), FakeJar::default());
        source.lock().cookies = case.argument(0);
        let filter = case.argument::<RecordedFilter>(1);
        target.lock().refuses = case.argument(2);
        target.lock().refuses_flush = case.argument(3);
        let filter = CookieCopyFilter {
            include_domains: filter.include_domains.unwrap_or_default(),
            include_local: filter.exclude_local == Some(false),
        };
        let result = copy_cookies(&source, &target, &filter, NOW).await.unwrap();
        let state = target.lock();
        case.assert_returns(
            &json!({ "result": result, "written": state.written, "flushes": state.flushes }),
        );
    }
}

/// One at a time, the sign-ins of a project held its page back for most of a second.
#[tokio::test(start_paused = true)]
async fn copies_many_cookies_at_once_and_in_their_order() {
    let (source, target) = (FakeJar::default(), FakeJar::default());
    let names: Vec<_> = (0..200).map(|number| format!("sign-in-{number}")).collect();
    source.lock().cookies = names
        .iter()
        .map(|name| cookie(name, ".example.com"))
        .collect();
    let began = tokio::time::Instant::now();
    let result = copy_cookies(&source, &target, &CookieCopyFilter::default(), 0)
        .await
        .unwrap();
    assert!(
        began.elapsed() < Duration::from_millis(20),
        "{:?}",
        began.elapsed()
    );
    assert_eq!((result.copied, target.written_names()), (200, names));
}

const PROJECT: &str = "11111111-1111-1111-1111-111111111111";
const OWN: &str = "11111111111111111111111111111111";
const GONE: &str = "99999999999999999999999999999999";
const LIVE_TASK: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const GONE_TASK: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[derive(Default)]
struct FakeJars(Mutex<BTreeMap<String, FakeJar>>);

impl FakeJars {
    fn at(&self, partition: &str) -> FakeJar {
        self.0
            .lock()
            .unwrap()
            .entry(partition.to_owned())
            .or_default()
            .clone()
    }
}

impl CookieJars for FakeJars {
    fn jar(&self, partition: &str) -> Arc<dyn CookieJar> {
        Arc::new(self.at(partition))
    }
}

struct Seeding {
    jars: Arc<FakeJars>,
    seeder: JarSeeder,
    identity: FakeJar,
    task: FakeJar,
    task_partition: String,
}

fn seeding() -> Seeding {
    let jars = Arc::new(FakeJars::default());
    let task_partition = format!("persist:kng-{OWN}-{LIVE_TASK}");
    Seeding {
        seeder: JarSeeder::new(
            Arc::clone(&jars) as _,
            World::new().computer,
            Handle::current(),
        ),
        identity: jars.at(&browser_partition_for_project_identity(Some(PROJECT))),
        task: jars.at(&task_partition),
        task_partition,
        jars,
    }
}

fn cookie(name: &str, domain: &str) -> Cookie {
    Cookie {
        name: name.to_owned(),
        value: "v".to_owned(),
        domain: Some(domain.to_owned()),
        path: Some("/".to_owned()),
        secure: true,
        http_only: true,
        host_only: false,
        same_site: CookieSameSite::Unspecified,
        expiration_date: Some(1_900_000_000.0),
    }
}

#[tokio::test(start_paused = true)]
async fn gives_a_task_the_sign_ins_of_its_project() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com"), cookie("devsid", "localhost")];
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    assert_eq!(to.task.written_names(), ["SID"]);
}

#[tokio::test(start_paused = true)]
async fn fills_no_shared_jar_and_none_without_a_project() {
    let to = seeding();
    let identity = browser_partition_for_project_identity(Some(PROJECT));
    to.seeder.sync_from_identity(&identity, Some(PROJECT)).await;
    to.seeder
        .sync_from_identity(BROWSER_PARTITION, Some(PROJECT))
        .await;
    to.seeder.sync_from_identity(&to.task_partition, None).await;
    to.seeder.write_back(&identity).await;
    assert_eq!((to.identity.lock().reads, to.task.lock().reads), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn copies_once_for_callers_at_the_same_time() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    let first = to
        .seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT));
    let second = to
        .seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT));
    tokio::join!(first, second);
    assert_eq!(to.task.written_names(), ["SID"]);
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    assert_eq!(to.task.written_names(), ["SID", "SID"]);
}

/// Reading the shared jar takes a page of its own, and every new page of the project waited for that.
#[tokio::test(start_paused = true)]
async fn reads_the_shared_jar_again_only_after_it_changed() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    let fill = async |task: &str| {
        let partition = format!("persist:kng-{OWN}-{task}");
        to.seeder
            .sync_from_identity(&partition, Some(PROJECT))
            .await;
        to.jars.at(&partition).written_names()
    };
    assert_eq!(fill(LIVE_TASK).await, ["SID"]);
    assert_eq!(fill(GONE_TASK).await, ["SID"]);
    assert_eq!(to.identity.lock().reads, 1);

    // The browser says what the jar holds after a sign-in, and not this program.
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.lock().reads, 2);
    assert_eq!(fill(GONE).await, ["SID", "later"]);
    assert_eq!(to.identity.lock().reads, 2);

    // Nobody gets a sign-in that the person has cleared.
    let identity = browser_partition_for_project_identity(Some(PROJECT));
    let jar = to.identity.clone();
    let emptying = async move { jar.lock().cookies.clear() };
    to.seeder.empty(&identity, emptying).await;
    assert_eq!(fill("cccccccccccccccccccccccccccccccc").await, [""; 0]);
}

/// The first question about a new jar takes the browser longer than a page. The page loads without its answer, and what the
/// page signs in to is news all the same.
#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_until_its_new_jar_was_read() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    let began = tokio::time::Instant::now();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    assert!(began.elapsed() < ANSWERS_AFTER, "{:?}", began.elapsed());
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["later"]);
}

/// Or the next page of the project would have to wait for that look.
#[tokio::test(start_paused = true)]
async fn looks_at_a_jar_when_its_page_has_closed() {
    let to = seeding();
    let (guest, page) = World::new().page_in(&to.task_partition, "https://example.com/");
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.lock().is_open = true;
    to.seeder.follow(&guest);
    to.task.sign_in(cookie("SID", ".example.com"));
    to.task.lock().is_open = false;
    page.go();
    sleep(ANSWERS_AFTER + Duration::from_millis(10)).await;
    assert_eq!(to.identity.written_names(), ["SID"]);

    let reads = to.task.lock().reads;
    let other_partition = format!("persist:kng-{OWN}-{GONE_TASK}");
    to.seeder
        .sync_from_identity(&other_partition, Some(PROJECT))
        .await;
    assert_eq!(to.jars.at(&other_partition).written_names(), ["SID"]);
    assert_eq!(to.task.lock().reads, reads);
}

/// A page made ahead that nobody asked for. Reading its jar would take a page of its own, and the next pane would wait for it.
#[tokio::test(start_paused = true)]
async fn looks_at_no_jar_that_nobody_used() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    sleep(ANSWERS_AFTER * 2).await;
    to.seeder.nobody_used(&to.task_partition);
    let reads = to.task.lock().reads;
    let other_partition = format!("persist:kng-{OWN}-{GONE_TASK}");
    to.seeder
        .sync_from_identity(&other_partition, Some(PROJECT))
        .await;
    assert_eq!(to.jars.at(&other_partition).written_names(), ["SID"]);
    assert_eq!(to.task.lock().reads, reads);

    // Once a page is there, what it signs in to is news.
    let (guest, _page) = World::new().page_in(&to.task_partition, "https://example.com/");
    to.seeder.follow(&guest);
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder
        .sync_from_identity(&other_partition, Some(PROJECT))
        .await;
    assert_eq!(to.identity.written_names(), ["later"]);
}

/// The caller may stop waiting. The copy still ends, and the next one is not left waiting for it.
#[tokio::test(start_paused = true)]
async fn finishes_a_copy_nobody_waits_for() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    drop(
        to.seeder
            .sync_from_identity(&to.task_partition, Some(PROJECT)),
    );
    sleep(Duration::from_millis(20)).await;
    assert_eq!(to.task.written_names(), ["SID"]);
}

#[tokio::test(start_paused = true)]
async fn shares_a_later_sign_in_and_nothing_else() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    to.task.lock().cookies = vec![cookie("mine", ".example.com")];
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(
        to.identity.written_names(),
        [""; 0],
        "what the copy wrote does not come back"
    );

    to.task.sign_in(cookie("later", ".example.com"));
    to.task.sign_in(cookie("devsid", "localhost"));
    to.task.lock().cookies.retain(|cookie| cookie.name != "SID");
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["later"]);
    assert_eq!(
        to.identity.lock().cookies.len(),
        2,
        "a sign-out is not shared"
    );
}

#[tokio::test(start_paused = true)]
async fn shares_a_sign_in_after_a_copy_that_failed() {
    let to = seeding();
    to.identity.lock().unreadable = true;
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.identity.lock().unreadable = false;
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["later"]);
}

/// A script signs in and the page stays. The app can quit then, so nothing later may be needed.
#[tokio::test(start_paused = true)]
async fn shares_a_sign_in_that_no_document_follows() {
    let to = seeding();
    let (guest, _page) = World::new().page_in(&to.task_partition, "https://example.com/");
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.lock().is_open = true;
    to.seeder.follow(&guest);
    to.task.sign_in(cookie("SID", ".example.com"));
    sleep(LOOK_EVERY + Duration::from_millis(100)).await;
    assert_eq!(to.identity.written_names(), ["SID"]);

    // A look at the jar of a page that is gone would open one.
    to.task.lock().is_open = false;
    let reads = to.task.lock().reads;
    sleep(LOOK_EVERY * 3).await;
    assert_eq!(to.task.lock().reads, reads);
}

/// The app can hold a page long after it closed, and another page of the jar can be open then.
#[tokio::test(start_paused = true)]
async fn the_looks_end_with_the_page_also_when_somebody_still_holds_it() {
    let to = seeding();
    let (guest, page) = World::new().page_in(&to.task_partition, "https://example.com/");
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.lock().is_open = true;
    to.seeder.follow(&guest);
    page.go();
    sleep(LOOK_EVERY).await;
    let reads = to.task.lock().reads;
    sleep(LOOK_EVERY * 5).await;
    assert_eq!(to.task.lock().reads, reads);
    drop(guest);
}

/// The page goes while its sign-in is on its way to the other tasks.
#[tokio::test(start_paused = true)]
async fn a_page_that_goes_during_a_look_does_not_stop_the_copy() {
    let to = seeding();
    let (guest, _page) = World::new().page_in(&to.task_partition, "https://example.com/");
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    sleep(ANSWERS_AFTER * 2).await;
    to.task.lock().is_open = true;
    to.seeder.follow(&guest);
    for name in ["one", "two", "three"] {
        to.task.sign_in(cookie(name, ".example.com"));
    }
    // By a tenth of a millisecond, less than one cookie takes.
    while to.identity.written_names().is_empty() {
        sleep(Duration::from_micros(100)).await;
    }
    assert_eq!(
        to.identity.written_names().len(),
        1,
        "the look is under way"
    );
    drop(guest);
    sleep(Duration::from_millis(100)).await;
    assert_eq!(to.identity.written_names(), ["one", "two", "three"]);
}

/// The person clears the sign-ins while a new one is on its way to them.
#[tokio::test(start_paused = true)]
async fn a_look_that_began_before_the_shared_jar_was_emptied_writes_nothing_into_it() {
    let to = seeding();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    sleep(ANSWERS_AFTER * 2).await;
    to.task.sign_in(cookie("later", ".example.com"));
    let identity = browser_partition_for_project_identity(Some(PROJECT));
    let jar = to.identity.clone();
    let emptying = async move {
        sleep(Duration::from_millis(20)).await;
        jar.lock().cookies.clear();
    };
    let looks = async {
        sleep(Duration::from_millis(5)).await;
        to.seeder.write_back(&to.task_partition).await;
    };
    tokio::join!(to.seeder.empty(&identity, emptying), looks);
    assert_eq!(to.identity.written_names(), [""; 0]);

    to.task.sign_in(cookie("after", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["after"]);
}

/// Or what the page signs in to until the next look would pass for a cookie that was there before.
#[tokio::test(start_paused = true)]
async fn a_new_jar_is_read_again_at_once_when_its_first_read_failed() {
    let to = seeding();
    to.task.lock().unreadable = true;
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.lock().unreadable = false;
    sleep(ANSWERS_AFTER * 2).await;
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["later"]);
}

/// The page closed before anybody looked. The next page of the same task must not lose the sign-in either.
#[tokio::test(start_paused = true)]
async fn finds_a_sign_in_of_a_page_that_closed_at_once() {
    let to = seeding();
    to.identity.lock().cookies = vec![cookie("SID", ".example.com")];
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.lock().cookies = vec![Cookie {
        value: "newer".to_owned(),
        ..cookie("SID", ".example.com")
    }];
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    assert_eq!(to.identity.lock().cookies[0].value, "newer");
    assert_eq!(to.task.lock().cookies[0].value, "newer");
}

/// The original copies a sign-in the moment it happens, so the next task has it whatever the first page
/// does.
#[tokio::test(start_paused = true)]
async fn looks_at_the_open_jars_before_it_fills_another() {
    let to = seeding();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.lock().is_open = true;
    to.task.sign_in(cookie("later", ".example.com"));
    let other_partition = format!("persist:kng-{OWN}-{GONE_TASK}");
    to.seeder
        .sync_from_identity(&other_partition, Some(PROJECT))
        .await;
    assert_eq!(to.jars.at(&other_partition).written_names(), ["later"]);

    let of_another_project = format!("persist:kng-{GONE}-{LIVE_TASK}");
    to.seeder
        .sync_from_identity(&of_another_project, Some(GONE))
        .await;
    assert_eq!(to.jars.at(&of_another_project).written_names(), [""; 0]);
}

/// Its page signed in and closed, and nobody looked in between.
#[tokio::test(start_paused = true)]
async fn looks_once_more_at_a_jar_whose_page_is_gone() {
    let to = seeding();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.sign_in(cookie("later", ".example.com"));
    let other_partition = format!("persist:kng-{OWN}-{GONE_TASK}");
    let fill_other = || {
        to.seeder
            .sync_from_identity(&other_partition, Some(PROJECT))
    };
    fill_other().await;
    assert_eq!(to.jars.at(&other_partition).written_names(), ["later"]);
    let reads = to.task.lock().reads;
    fill_other().await;
    assert_eq!(
        to.task.lock().reads,
        reads,
        "a closed jar holds nothing new"
    );
}

#[tokio::test(start_paused = true)]
async fn writes_the_shared_jar_to_disk_two_seconds_after_the_last_copy() {
    let to = seeding();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    to.task.sign_in(cookie("one", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    sleep(Duration::from_millis(1_900)).await;
    to.task.sign_in(cookie("two", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    sleep(Duration::from_millis(1_990)).await;
    assert_eq!(to.identity.lock().flushes, 0);
    sleep(Duration::from_millis(20)).await;
    assert_eq!(to.identity.lock().flushes, 1);
}

#[test]
fn names_the_jars_clear_browser_data_empties() {
    for case in cases("project-partitions") {
        let folder = format!("{}/Partitions/", case.argument::<String>(1));
        let files = case.files();
        let mut saved: Vec<_> = files
            .keys()
            .filter_map(|path| path.strip_prefix(&folder)?.split('/').next())
            .map(ToOwned::to_owned)
            .collect();
        saved.dedup();
        let project = case.argument::<Option<String>>(0);
        case.assert_returns(&project_partitions(project.as_deref(), &saved));
    }
}

const NOW: i64 = 1_767_225_600_000;

struct Disk {
    jars: Option<Vec<SavedJar>>,
    refuses: Option<String>,
}

impl SavedJars for Disk {
    fn saved(&self) -> Result<Vec<SavedJar>, CookieJarError> {
        self.jars
            .clone()
            .ok_or_else(|| CookieJarError("no access".to_owned()))
    }
    fn delete(&self, name: &str) -> JarReply<()> {
        let refuses = self.refuses.as_deref() == Some(name);
        Box::pin(async move {
            if refuses {
                Err(CookieJarError("busy".to_owned()))
            } else {
                Ok(())
            }
        })
    }
}

struct Databases {
    projects: Result<Vec<String>, String>,
    tasks: Option<Vec<String>>,
}

impl JarOwners for Databases {
    fn projects(&self) -> Result<Vec<String>, String> {
        self.projects.clone()
    }
    fn task_ids(&self, project: &str) -> Option<Vec<String>> {
        assert_eq!(project, PROJECT, "asked by the project's own id");
        self.tasks.clone()
    }
}

fn databases() -> Databases {
    Databases {
        projects: Ok(vec![PROJECT.to_owned()]),
        tasks: Some(vec!["AAAAAAAA-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_owned()]),
    }
}

fn old(name: &str) -> SavedJar {
    SavedJar {
        name: name.to_owned(),
        modified_at: Some(0),
    }
}

async fn sweep(names: &[String], owners: Databases) -> JarSweepSummary {
    let jars = Some(names.iter().map(|name| old(name)).collect());
    sweep_orphaned_jars(
        Arc::new(Disk {
            jars,
            refuses: None,
        }),
        Arc::new(owners),
        NOW,
    )
    .await
}

fn task_jar(project: &str, task: &str) -> String {
    format!("kng-{project}-{task}")
}

#[tokio::test]
async fn deletes_the_jars_whose_project_or_task_is_gone() {
    let orphans = [
        task_jar(OWN, GONE_TASK),
        task_jar(GONE, LIVE_TASK),
        task_jar(GONE, "identity"),
        task_jar(GONE, "terminals"),
        "kngbrowser-abcd1234".to_owned(),
    ];
    let kept = [
        task_jar(OWN, LIVE_TASK),
        task_jar(OWN, "identity"),
        task_jar(OWN, "terminals"),
        "kangentic-browser".to_owned(),
        "some-other-consumer".to_owned(),
    ];
    let all = [&orphans[..], &kept[..]].concat();
    let summary = sweep(&all, databases()).await;
    assert_eq!(summary.removed, orphans);
    assert!(!summary.abstained);
}

#[tokio::test]
async fn keeps_a_jar_when_a_database_does_not_answer() {
    let jars = [task_jar(OWN, GONE_TASK), task_jar(GONE, GONE_TASK)];
    let no_tasks = Databases {
        tasks: None,
        ..databases()
    };
    assert_eq!(sweep(&jars, no_tasks).await.removed, jars[1..]);
    let empty = Databases {
        tasks: Some(Vec::new()),
        ..databases()
    };
    assert_eq!(sweep(&jars, empty).await.removed, jars);
    let no_projects = Databases {
        projects: Err("locked".to_owned()),
        ..databases()
    };
    let summary = sweep(&jars, no_projects).await;
    assert!(summary.abstained && summary.removed.is_empty());
}

#[tokio::test]
async fn keeps_a_jar_just_used_and_one_with_no_time() {
    let ten_minutes = 10 * 60 * 1000;
    let times = [
        Some(NOW - ten_minutes),
        Some(NOW - ten_minutes + 1),
        None,
        Some(0),
        Some(0),
    ];
    let jars: Vec<_> = (0..)
        .zip(times)
        .map(|(number, modified_at)| SavedJar {
            name: format!("kngbrowser-0000000{number}"),
            modified_at,
        })
        .collect();
    let disk = Disk {
        jars: Some(jars),
        refuses: Some("kngbrowser-00000003".to_owned()),
    };
    let summary = sweep_orphaned_jars(Arc::new(disk), Arc::new(databases()), NOW).await;
    assert_eq!(
        summary.removed,
        ["kngbrowser-00000000", "kngbrowser-00000004"]
    );
    assert_eq!(summary.skipped_recent, 1);

    let unreadable = Disk {
        jars: None,
        refuses: None,
    };
    let summary = sweep_orphaned_jars(Arc::new(unreadable), Arc::new(databases()), NOW).await;
    assert_eq!(summary, JarSweepSummary::default());
}

#[test]
fn reads_the_tasks_without_touching_the_database() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("project.db");
    assert_eq!(read_task_ids(&path), Some(Vec::new()));
    assert!(!path.exists());

    let database = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(read_task_ids(&path), None, "no such table");
    let rows = "CREATE TABLE tasks (id TEXT); INSERT INTO tasks VALUES ('one'), ('two')";
    database.execute_batch(rows).unwrap();
    assert_eq!(
        read_task_ids(&path),
        Some(vec!["one".to_owned(), "two".to_owned()])
    );
}

/// Or what the jar held before would pass for a new sign-in, and go to every other task.
#[tokio::test(start_paused = true)]
async fn what_a_jar_held_is_no_news_when_the_question_about_it_failed() {
    let to = seeding();
    to.task.lock().cookies = vec![cookie("mine", ".example.com")];
    to.task.lock().refuses_question = true;
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    sleep(ANSWERS_AFTER * 2).await;
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["later"]);
}

#[tokio::test(start_paused = true)]
async fn an_expired_cookie_of_a_task_is_not_shared() {
    let to = seeding();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    sleep(ANSWERS_AFTER * 2).await;
    to.task.sign_in(Cookie {
        expiration_date: Some(1.0),
        ..cookie("stale", ".example.com")
    });
    to.task.sign_in(cookie("later", ".example.com"));
    to.seeder.write_back(&to.task_partition).await;
    assert_eq!(to.identity.written_names(), ["later"]);
}

#[tokio::test(start_paused = true)]
async fn the_shared_jar_is_left_alone_when_there_was_nothing_to_share() {
    let to = seeding();
    to.seeder
        .sync_from_identity(&to.task_partition, Some(PROJECT))
        .await;
    sleep(ANSWERS_AFTER * 2).await;
    to.task.sign_in(cookie("devsid", "localhost"));
    to.seeder.write_back(&to.task_partition).await;
    sleep(Duration::from_secs(5)).await;
    assert_eq!(to.identity.lock().flushes, 0);
}

/// A look that breaks off, as when the app closes, takes no jar away.
#[tokio::test]
async fn deletes_no_jar_when_the_look_for_owners_breaks_off() {
    struct Broken;
    impl JarOwners for Broken {
        fn projects(&self) -> Result<Vec<String>, String> {
            panic!("the look breaks off")
        }
        fn task_ids(&self, _project: &str) -> Option<Vec<String>> {
            None
        }
    }
    let disk = Disk {
        jars: Some(vec![old(&task_jar(GONE, LIVE_TASK))]),
        refuses: None,
    };
    let summary = sweep_orphaned_jars(Arc::new(disk), Arc::new(Broken), NOW).await;
    assert_eq!(summary, JarSweepSummary::default());
}

//! The cases of `loopback-sign-in.test.ts`, on a real port of this computer.

use super::*;
use crate::testing::FakeBrowser;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

type Ended = Result<LoopbackSignInResult<String>, BoardError>;
type Finish = Box<dyn FnOnce(String) -> BoxFuture<'static, Result<String, BoardError>> + Send>;

struct Started {
    port: oneshot::Receiver<u16>,
    ended: JoinHandle<Ended>,
    browser: Arc<FakeBrowser>,
}

struct Setup {
    finish: Finish,
    time_limit: Duration,
    browser: FakeBrowser,
    done_page: &'static str,
    ports: LoopbackPorts,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            finish: Box::new(|value| Box::pin(async move { Ok(format!("finished:{value}")) })),
            time_limit: Duration::from_secs(10),
            browser: FakeBrowser::default(),
            done_page: "done page",
            ports: LoopbackPorts::Ephemeral,
        }
    }
}

fn start(sign_ins: &LoopbackSignIns, provider: LoopbackProvider, setup: Setup) -> Started {
    let (bound, port) = oneshot::channel();
    let browser = Arc::new(setup.browser);
    let ended = tokio::spawn(sign_ins.run(LoopbackSignInOptions {
        provider,
        path: "/test/callback",
        ports: setup.ports,
        build_authorize_url: Box::new(|port| {
            let _ = bound.send(port);
            Ok(format!("https://approve.example/?port={port}"))
        }),
        handle_callback: Box::new(|query| match (query.get("ok"), query.get("fail")) {
            (Some(value), _) => LoopbackAnswer::Done(value.to_owned()),
            (None, Some(message)) => LoopbackAnswer::Error(message.to_owned()),
            (None, None) => LoopbackAnswer::Ignore,
        }),
        finish: setup.finish,
        pages: LoopbackPages {
            done: setup.done_page.to_owned(),
            failed: "failed page".to_owned(),
        },
        messages: LoopbackMessages {
            no_free_port: "no port".to_owned(),
            timed_out: "timed out".to_owned(),
            browser_not_opened: "no browser".to_owned(),
        },
        browser: browser.clone(),
        time_limit: setup.time_limit,
        log_prefix: "[test]",
    }));
    Started {
        port,
        ended,
        browser,
    }
}

/// The whole answer to a GET, or `None` when nobody listens.
async fn get(port: u16, target: &str) -> Option<String> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.ok()?;
    let request = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok()?;
    Some(answer)
}

/// Whether the sign-in still answers. Its port is free afterwards, and a test beside this one can get it.
async fn still_answers(port: u16) -> bool {
    let answer = get(port, "/test/callback?ok=x").await;
    answer.is_some_and(|answer| answer.contains("done page"))
}

async fn status(port: u16, target: &str) -> String {
    let answer = get(port, target).await.unwrap();
    answer.split(' ').nth(1).unwrap().to_owned()
}

fn done(value: &str) -> Ended {
    Ok(LoopbackSignInResult::Done(value.to_owned()))
}

fn failed(message: &str) -> Ended {
    Ok(LoopbackSignInResult::Failed(message.to_owned()))
}

// runs-here: it listens on a port of this computer and asks itself.
#[tokio::test]
async fn waits_for_the_right_answer_and_finishes() {
    let sign_ins = LoopbackSignIns::default();
    let Started {
        port,
        ended,
        browser,
    } = start(&sign_ins, LoopbackProvider::Jira, Setup::default());
    let port = port.await.unwrap();
    assert!(port >= LOWEST_SERVICE_PORT);
    assert_eq!(status(port, "/test/callback?nonce=forged").await, "400");
    assert_eq!(status(port, "/elsewhere").await, "404");
    assert_eq!(status(port, "//").await, "400");
    assert_eq!(status(port, "/test/callback?ok=a+b%20c").await, "200");
    assert_eq!(ended.await.unwrap(), done("finished:a b c"));
    assert_eq!(
        browser.opened(),
        [format!("https://approve.example/?port={port}")]
    );
    assert!(!still_answers(port).await, "the port is free again");
}

// runs-here: it listens on a port of this computer and asks itself.
#[tokio::test]
async fn ends_with_what_the_service_or_the_finish_says() {
    let sign_ins = LoopbackSignIns::default();
    let declined = start(&sign_ins, LoopbackProvider::Trello, Setup::default());
    let port = declined.port.await.unwrap();
    assert_eq!(status(port, "/test/callback?fail=declined").await, "200");
    assert_eq!(declined.ended.await.unwrap(), failed("declined"));

    let defect = BoardError::unexpected_shape("unexpected defect");
    for (error, expected) in [
        (
            BoardError::SignInFailed("can't open the site".to_owned()),
            failed("can't open the site"),
        ),
        (defect.clone(), Err(defect)),
    ] {
        let setup = Setup {
            finish: Box::new(|_| Box::pin(async { Err(error) })),
            ..Setup::default()
        };
        let broken = start(&sign_ins, LoopbackProvider::Jira, setup);
        get(broken.port.await.unwrap(), "/test/callback?ok=x").await;
        assert_eq!(broken.ended.await.unwrap(), expected);
    }
}

// runs-here: it listens on a port of this computer and asks itself.
#[tokio::test]
async fn a_cancel_while_it_finishes_wins() {
    for outcome in [
        Ok("late".to_owned()),
        Err(BoardError::SignInFailed("site unreachable".to_owned())),
    ] {
        let sign_ins = LoopbackSignIns::default();
        let (entered, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (has_entered, may_end) = (entered.clone(), release.clone());
        let setup = Setup {
            finish: Box::new(move |_| {
                Box::pin(async move {
                    has_entered.notify_one();
                    may_end.notified().await;
                    outcome
                })
            }),
            ..Setup::default()
        };
        let held = start(&sign_ins, LoopbackProvider::Jira, setup);
        get(held.port.await.unwrap(), "/test/callback?ok=x").await;
        entered.notified().await;
        sign_ins.cancel(LoopbackProvider::Jira);
        release.notify_one();
        assert_eq!(
            held.ended.await.unwrap(),
            Ok(LoopbackSignInResult::Cancelled)
        );
    }
}

// runs-here: it listens on a port of this computer and asks itself.
#[tokio::test]
async fn a_service_has_one_sign_in_at_a_time() {
    let sign_ins = LoopbackSignIns::default();
    let linear = start(&sign_ins, LoopbackProvider::Linear, Setup::default());
    let first = start(&sign_ins, LoopbackProvider::Trello, Setup::default());
    let first_port = first.port.await.unwrap();
    let second = start(&sign_ins, LoopbackProvider::Trello, Setup::default());
    assert_eq!(
        first.ended.await.unwrap(),
        Ok(LoopbackSignInResult::Cancelled)
    );
    assert!(!still_answers(first_port).await);
    get(second.port.await.unwrap(), "/test/callback?ok=second").await;
    assert_eq!(second.ended.await.unwrap(), done("finished:second"));
    get(linear.port.await.unwrap(), "/test/callback?ok=linear").await;
    assert_eq!(linear.ended.await.unwrap(), done("finished:linear"));
}

// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn a_cancel_before_there_is_a_port_never_opens_the_browser() {
    let sign_ins = LoopbackSignIns::default();
    let first = start(&sign_ins, LoopbackProvider::Linear, Setup::default());
    assert_eq!(sign_ins.reopen(LoopbackProvider::Linear).await, Ok(false));
    let second = start(&sign_ins, LoopbackProvider::Linear, Setup::default());
    sign_ins.cancel(LoopbackProvider::Linear);
    for started in [first, second] {
        assert_eq!(
            started.ended.await.unwrap(),
            Ok(LoopbackSignInResult::Cancelled)
        );
        assert!(started.browser.opened().is_empty());
    }
}

// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn opens_the_page_again_only_while_it_waits() {
    let sign_ins = LoopbackSignIns::default();
    let started = start(&sign_ins, LoopbackProvider::Jira, Setup::default());
    started.port.await.unwrap();
    while started.browser.opened().is_empty() {
        tokio::task::yield_now().await;
    }
    assert_eq!(sign_ins.reopen(LoopbackProvider::Jira).await, Ok(true));
    let opened = started.browser.opened();
    assert_eq!((opened.len(), &opened[0]), (2, &opened[1]));
    assert_eq!(sign_ins.reopen(LoopbackProvider::Trello).await, Ok(false));
    sign_ins.cancel(LoopbackProvider::Jira);
    assert_eq!(
        started.ended.await.unwrap(),
        Ok(LoopbackSignInResult::Cancelled)
    );
    assert_eq!(sign_ins.reopen(LoopbackProvider::Jira).await, Ok(false));
}

// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn gives_up_in_time_and_without_a_browser() {
    let sign_ins = LoopbackSignIns::default();
    let slow = Setup {
        time_limit: Duration::from_millis(50),
        ..Setup::default()
    };
    let slow = start(&sign_ins, LoopbackProvider::Jira, slow);
    assert_eq!(slow.ended.await.unwrap(), failed("timed out"));
    let none = Setup {
        browser: FakeBrowser::missing(),
        ..Setup::default()
    };
    let log = kangentic_port_fixtures::Log::listen();
    let none = start(&sign_ins, LoopbackProvider::Trello, none);
    assert_eq!(none.ended.await.unwrap(), failed("no browser"));
    let named = ["WARN", "[test] could not open the browser", "Error"];
    log.assert_says(&named, &["approve.example"]);
    assert!(lock(&sign_ins.pending).is_empty());
}

// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn takes_the_first_port_that_is_free() {
    // Two ports the system calls free. Another program could take one in between, so it tries again.
    for _ in 0..20 {
        let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let ports = [&taken, &free].map(|listener| listener.local_addr().unwrap().port());
        drop(free);
        let ports: &'static [u16] = Vec::leak(ports.to_vec());
        assert!(bind(LoopbackPorts::FirstFree(&ports[..1])).await.is_none());
        if let Some((_, port)) = bind(LoopbackPorts::FirstFree(ports)).await {
            assert_eq!(port, ports[1]);
            return;
        }
    }
    panic!("no port was free twenty times in a row");
}

// runs-here: it listens on a port of this computer and asks itself.
#[tokio::test]
async fn the_page_is_not_kept_and_its_text_is_no_html() {
    let sign_ins = LoopbackSignIns::default();
    let setup = Setup {
        done_page: "<b>&\"'",
        ..Setup::default()
    };
    let started = start(&sign_ins, LoopbackProvider::Jira, setup);
    let answer = get(started.port.await.unwrap(), "/test/callback?ok=x")
        .await
        .unwrap();
    for part in [
        "referrer-policy: no-referrer\r\n",
        "cache-control: no-store\r\n",
        "content-type: text/html; charset=utf-8\r\n",
        "<p>&#60;b&#62;&#38;&#34;&#39;</p></body></html>",
    ] {
        assert!(answer.contains(part), "{part} is not in {answer}");
    }
    assert_eq!(started.ended.await.unwrap(), done("finished:x"));
}

/// A service that only comes back to ports it knows cannot be signed in to while another program has them all.
// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn says_so_when_every_port_it_may_use_is_taken() {
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let ports: &'static [u16] = Box::leak(Box::new([taken.local_addr().unwrap().port()]));
    let setup = Setup {
        ports: LoopbackPorts::FirstFree(ports),
        ..Setup::default()
    };
    let started = start(&LoopbackSignIns::default(), LoopbackProvider::Jira, setup);
    assert_eq!(started.ended.await.unwrap(), failed("no port"));
    assert!(started.browser.opened().is_empty());
}

/// What the browser sends holds the code of the sign-in, which no log line may repeat.
// runs-here: it listens on a port of this computer and asks itself.
#[tokio::test]
async fn logs_a_broken_request_without_what_it_held() {
    let sign_ins = LoopbackSignIns::default();
    let started = start(&sign_ins, LoopbackProvider::Jira, Setup::default());
    let port = started.port.await.unwrap();
    let log = kangentic_port_fixtures::Log::listen();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let request = b"GET /test/callback?ok=s3cret HTTP/1.1\r\nno colon\r\n\r\n";
    stream.write_all(request).await.unwrap();
    let mut answer = Vec::new();
    // It may end with a reset instead of an answer. Either way the connection is over.
    let _ = stream.read_to_end(&mut answer).await;
    // The task of the connection writes the line in the same turn in which it closes.
    log.assert_says(&["DEBUG", "ended early", "error="], &["s3cret"]);
    sign_ins.cancel(LoopbackProvider::Jira);
    assert_eq!(
        started.ended.await.unwrap(),
        Ok(LoopbackSignInResult::Cancelled)
    );
}

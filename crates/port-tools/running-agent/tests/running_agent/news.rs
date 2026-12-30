//! What the makers of the app announce: the app asks a server for it ten seconds after its window
//! has come, keeps what is for this computer, and tells the window. Without a window it asks
//! nobody. The server is one of this test.

use kangentic_artifact_viewer::bridge::messages::announcements;
use kangentic_core_link::Follower;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::columns::heard;
use super::*;

/// How long a push may take that comes right after the server has answered, and how much later than
/// the others an app may ask.
const TOLD_BY_THEN: Duration = Duration::from_secs(2);

/// Two announcements for everybody, and one each for another system, a later version and an earlier
/// year.
fn feed() -> String {
    let other_system = if cfg!(windows) { "darwin" } else { "win32" };
    let last_year = "2020-01-02T00:00:00.000Z";
    json!({ "announcements": [
        { "id": "paint", "title": "New paint", "body": "It is blue." },
        { "id": "hinge", "title": "A new hinge", "body": "It is **quiet**.", "priority": 5 },
        { "id": "system", "title": "Elsewhere", "body": "Not here.", "platforms": [other_system] },
        { "id": "version", "title": "Later", "body": "Not yet.", "minVersion": "999.0.0" },
        { "id": "year", "title": "Earlier", "body": "No longer.", "expiresAt": last_year },
    ] })
    .to_string()
}

/// Answers the first request, and gives back its first line.
async fn answer_once(listener: TcpListener, status: &str, body: String) -> String {
    let (mut connection, _) = listener.accept().await.unwrap();
    let mut asked = Vec::new();
    let mut piece = [0; 4096];
    while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
        let length = connection.read(&mut piece).await.unwrap();
        assert!(length > 0, "{}", String::from_utf8_lossy(&asked));
        asked.extend_from_slice(&piece[..length]);
    }
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    connection.write_all(answer.as_bytes()).await.unwrap();
    let asked = String::from_utf8(asked).unwrap();
    asked.lines().next().unwrap().to_owned()
}

/// An app with a server of its own.
struct Asking {
    /// Which of them it is, for a failure.
    name: &'static str,
    core: AgentRun,
    pushes: Follower<Pushes>,
    /// The first line of what the server was asked, once it has answered.
    asked: JoinHandle<String>,
}

impl Asking {
    async fn begin(
        test_box: TestBox,
        name: &'static str,
        status: &'static str,
        body: String,
        has_window: bool,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/feed.json", listener.local_addr().unwrap());
        let asked = tokio::spawn(answer_once(listener, status, body));
        let address = std::ffi::OsStr::new(&address);
        let variables = [("KANGENTIC_ANNOUNCEMENTS_URL", address)];
        let core = AgentRun::begin_with(test_box, "claude", write_agent, &variables).await;
        let pushes = core.window.follow::<Pushes>().await.unwrap();
        let this = Self {
            name,
            core,
            pushes,
            asked,
        };
        if has_window {
            this.window_opens().await;
        }
        this
    }

    /// As the window's program says that its window is open.
    async fn window_opens(&self) {
        let place = json!({ "x": 0.0, "y": 0.0, "width": 1200.0, "height": 800.0 });
        let now = json!({
            "focused": true, "minimized": false, "maximized": false, "bounds": place,
            "dark": true,
        });
        let stands = json!({ "page": null, "now": now });
        self.core.ask("window.stands", stands).await;
    }

    /// Waits until the server has answered.
    async fn has_asked(&mut self) {
        let asked = timeout(LIMIT, &mut self.asked).await;
        let asked = asked
            .unwrap_or_else(|_| panic!("the app {} never asked its server", self.name))
            .unwrap();
        assert_eq!(asked, "GET /feed.json HTTP/1.1", "{}", self.name);
    }

    async fn history(&self) -> Value {
        let kept = self.core.send::<announcements::GetHistory>(json!({})).await;
        serde_json::to_value(kept).unwrap()
    }

    /// Fails when the window hears of an announcement.
    async fn tells_nothing(&mut self) {
        let hearing = async {
            loop {
                if let Update::Change { change, .. } = self.pushes.next().await.unwrap()
                    && change["method"] == json!(announcements::OnChanged::METHOD)
                {
                    break change;
                }
            }
        };
        let told = timeout(TOLD_BY_THEN, hearing).await;
        assert!(told.is_err(), "{}: {told:?}", self.name);
    }
}

fn ids(history: &Value) -> Vec<&str> {
    let entries = history.as_array().unwrap().iter();
    entries
        .map(|entry| entry["announcement"]["id"].as_str().unwrap())
        .collect()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_window_hears_what_is_announced_for_it_and_nothing_of_a_server_that_fails() {
    let test_box = TestBox::here().unwrap();
    let mut cut = feed();
    cut.truncate(cut.len() - 1);
    // All four at once, because each waits ten seconds before it asks. The one that fails has a
    // feed that is whole.
    let error = "500 Internal Server Error";
    let (mut told, mut failed, mut broken, mut unseen) = tokio::join!(
        Asking::begin(test_box, "with a whole feed", "200 OK", feed(), true),
        Asking::begin(test_box, "whose server fails", error, feed(), true),
        Asking::begin(test_box, "with a feed that is cut off", "200 OK", cut, true),
        Asking::begin(test_box, "without a window", "200 OK", feed(), false),
    );

    told.has_asked().await;
    let push = heard(&mut told.pushes, announcements::OnChanged::METHOD).await;
    let history = push["payload"]["history"].clone();
    // The more important one is first.
    assert_eq!(ids(&history), ["hinge", "paint"], "{push}");
    let hinge = &history[0];
    assert_eq!(hinge["announcement"]["title"], json!("A new hinge"));
    assert_eq!(hinge["announcement"]["body"], json!("It is **quiet**."));
    assert!(hinge["firstSeenAt"].is_string(), "{hinge}");
    assert_eq!(hinge["readAt"], Value::Null);
    assert_eq!(told.history().await, history);
    // What the user has read stays read, and the other one does not count as read with it.
    let read = json!({ "announcementId": "hinge" });
    told.core.send::<announcements::MarkRead>(read).await;
    let history = told.history().await;
    assert!(history[0]["readAt"].is_string(), "{history}");
    assert_eq!(history[1]["readAt"], Value::Null, "{history}");

    for silent in [&mut failed, &mut broken] {
        silent.has_asked().await;
        silent.tells_nothing().await;
        assert_eq!(silent.history().await, json!([]), "{}", silent.name);
    }
    // It started together with the others, and they have all asked by now.
    unseen.tells_nothing().await;
    assert!(!unseen.asked.is_finished(), "{} it asked", unseen.name);
    assert_eq!(unseen.history().await, json!([]), "{}", unseen.name);
    // A window that comes long after the start hears it all the same.
    unseen.window_opens().await;
    unseen.has_asked().await;
    let push = heard(&mut unseen.pushes, announcements::OnChanged::METHOD).await;
    assert_eq!(ids(&push["payload"]["history"]), ["hinge", "paint"]);

    for asking in [&mut told, &mut failed, &mut broken, &mut unseen] {
        asking.core.finish_run().await;
    }
}

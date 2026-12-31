//! A frame of the demo, opened by itself or on a page that hosts it.
use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kangentic_browser_page::Request;
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page, console_errors, page_errors};
use crate::scenes::{list, text};
use crate::server::Server;
use crate::steps::{answer_limit, must};

/// `demo/boot.js` gives itself 20 seconds to show the scene. The first load of the program comes on top of that.
pub const READY: u64 = 25_000;
/// The site frame's size, for which every terminal was recorded.
pub const SITE_FRAME: (u32, u32) = (1600, 1000);
/// The browser that nearly all cases have.
pub const USUAL: Open = Open {
    whole: false,
    switches: &[],
    without: &[],
    size: Some(SITE_FRAME),
    scale: None,
    permissions: &[],
    locale: None,
    timezone: None,
};

/// The nodes that carry the mark of the sweep, and how many frames there are in this one.
const SWEPT: &str = r#"(root) => [
  [...root.querySelectorAll('[data-demo-foreign]')].map((element) => {
    const testId = element.getAttribute('data-testid');
    return `${element.localName}${element.id ? `#${element.id}` : ''}${testId ? `[data-testid="${testId}"]` : ''} under ${element.parentElement?.localName ?? 'nothing'}`;
  }),
  root.querySelectorAll('iframe').length,
]"#;

/// At least one is shown, and none of them moves for half a second and ten drawn frames. The time alone is not enough: a computer that
/// draws nothing for so long would count as one where all stands still.
const STANDS_STILL: &str = r#"(selector) => new Promise((resolve) => {
  const start = performance.now();
  let before = '';
  let stillSince = start;
  let frames = 0;
  const look = () => {
    const now = performance.now();
    const all = [...document.querySelectorAll(selector)];
    let shown = 0;
    const places = all.map((element) => {
      const { x, y, width, height } = element.getBoundingClientRect();
      const opacity = Number(getComputedStyle(element).opacity);
      if (opacity > 0) shown += 1;
      return [...[x, y, width, height].map(Math.round), opacity.toFixed(2)].join();
    }).join('|');
    if (places === before) frames += 1;
    else [before, stillSince, frames] = [places, now, 0];
    const isStill = shown > 0 && now - stillSince >= 500 && frames >= 10;
    if (isStill || now - start > 15_000) resolve([isStill, all.length, shown]);
    else requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
})"#;

/// The words of an address after its `?`, with their values.
pub type Wishes<'a> = &'a [(&'a str, &'a str)];

/// The addresses that a page asked for.
pub struct Requests {
    page: Page,
    all: Arc<Mutex<Vec<Request>>>,
}

impl Requests {
    /// Those with these words in them, so far. It fails when some were lost, because one of them could have the words.
    #[track_caller]
    pub fn containing(&self, words: &str) -> Vec<String> {
        let heard = self.page.engine().hear_out(Duration::from_secs(10));
        must("what the page asked for", heard);
        let all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        // In place of what was lost comes one without a method, and its address says so.
        if let Some(lost) = all.iter().find(|request| request.method.is_empty()) {
            panic!("{}", lost.url);
        }
        all.iter()
            .filter(|request| request.url.contains(words))
            .map(|request| request.url.clone())
            .collect()
    }
}

/// A page and a server for one case.
pub struct Demo {
    pub page: Page,
    pub server: Server,
}

impl Demo {
    #[track_caller]
    pub fn open() -> Self {
        Self::open_with(&USUAL)
    }

    #[track_caller]
    pub fn open_with(how: &Open) -> Self {
        Self {
            page: Page::open(how),
            server: Server::start(),
        }
    }

    /// Opened directly the page hands over to its stage. These cases drive the frame itself.
    pub fn address(&self, wishes: Wishes) -> String {
        let mut address = format!("{}?stage=0", self.server.address());
        for (name, value) in wishes {
            address.push_str(&format!("&{name}={}", encoded(value)));
        }
        address
    }

    #[track_caller]
    pub fn goto(&self, wishes: Wishes) {
        self.page.goto(&self.address(wishes));
    }

    /// Goes there and does not wait for the files of the page.
    #[track_caller]
    pub fn start_goto(&self, wishes: Wishes) {
        self.start_address(&self.address(wishes));
    }

    #[track_caller]
    pub fn start_address(&self, address: &str) {
        let address = json!({ "url": address });
        must(
            "a new address",
            self.page.engine().send("Page.navigate", address),
        );
    }

    /// Keeps what the page asks for from now on.
    #[track_caller]
    pub fn requests(&self) -> Requests {
        let all = Arc::<Mutex<Vec<Request>>>::default();
        let heard = Arc::clone(&all);
        let ears = self.page.engine().on_request(move |request| {
            let mut all = heard.lock().unwrap_or_else(PoisonError::into_inner);
            all.push(request.clone());
        });
        must("the ears for requests", ears);
        Requests {
            page: self.page.clone(),
            all,
        }
    }

    /// What a function in the page throws.
    #[track_caller]
    pub fn refusal(&self, function: &str, argument: &Value) -> String {
        let engine = self.page.engine();
        match engine.evaluate(function, argument, answer_limit()) {
            Ok(answer) => panic!("it threw nothing and gave {answer}"),
            Err(error) => error.to_string(),
        }
    }

    #[track_caller]
    pub fn goto_ready(&self, wishes: Wishes) {
        self.goto(wishes);
        self.wait_ready();
    }

    /// A frame that cannot start shows the reason, so that ends the waiting too.
    #[track_caller]
    pub fn wait_ready(&self) {
        let ended = "html[data-demo-ready=\"1\"], [data-testid=\"demo-error\"]";
        expect(&self.page.locator(ended).first())
            .timeout(READY)
            .to_be_attached();
        let reasons = self
            .error_card()
            .evaluate_all("(all) => all.map((one) => one.textContent)");
        assert_eq!(reasons, json!([]), "the frame shows the error card");
        expect(&self.root()).to_have_attribute("data-demo-ready", "1");
    }

    /// Waits until the elements that go on moving after the frame is ready stand still, as the posters do.
    #[track_caller]
    pub fn wait_settled(&self, selector: &str) {
        let (is_settled, count, shown): (bool, usize, usize) =
            self.page.read(STANDS_STILL, selector);
        assert!(
            is_settled,
            "{selector} did not settle: {count} elements, {shown} of them shown"
        );
    }

    /// What the sweep for the nodes of browser extensions hid, in each frame of the page. The browser here has no extension, so each one
    /// is a part of the app.
    #[track_caller]
    pub fn swept_nodes(&self) -> Vec<String> {
        let mut swept = Vec::new();
        let mut roots = vec![self.root()];
        while let Some(root) = roots.pop() {
            let answer = root.evaluate(SWEPT);
            let (nodes, frames): (Vec<String>, usize) =
                serde_json::from_value(answer).expect("names and a count");
            swept.extend(nodes);
            for place in 0..frames {
                let frame = root.frame_locator(&format!("iframe >> nth={place}"));
                roots.push(frame.locator("html"));
            }
        }
        swept
    }

    /// The text that a session's terminal holds. A stretch of spaces is a move of the cursor there.
    #[track_caller]
    pub fn painted(&self, session: &str) -> String {
        self.page.read(
            "(session) => window.electronAPI.sessions.getScrollback(session).then((text) => text
              .replace(/\\x1b\\[\\d*C/g, ' ').replace(/\\x1b\\[[0-9;?]*[A-Za-z]/g, '').replace(/ +/g, ' '))",
            session,
        )
    }

    /// What the Monitor knows of a session.
    #[track_caller]
    pub fn monitor_row(&self, session: &str) -> Value {
        let row = self.page.evaluate_with(
            "(session) => (window.__mockMonitorRows ?? []).find((row) => row.sessionId === session) ?? null",
            session,
        );
        assert!(row.is_object(), "{session} is no row of the Monitor");
        row
    }

    /// One field of that. It is null as long as the session is no row, so this can be waited for.
    #[track_caller]
    pub fn monitor_field(&self, session: &str, field: &str) -> Value {
        self.page.evaluate_with(
            "([session, field]) => (window.__mockMonitorRows ?? []).find((row) => row.sessionId === session)?.[field] ?? null",
            [session, field],
        )
    }

    pub fn root(&self) -> Locator {
        self.page.locator("html")
    }

    /// The card of a task on the board.
    pub fn card(&self, task: &str) -> Locator {
        self.page.locator(&format!("[data-task-id=\"{task}\"]"))
    }

    pub fn error_card(&self) -> Locator {
        self.page.get_by_test_id("demo-error")
    }

    /// Puts a still frame on a page as the site does, and collects each message it posts. A page without a host posts nothing.
    #[track_caller]
    pub fn host(&self, wishes: Wishes) {
        let still = [wishes, &[("embed", "1"), ("still", "1")]].concat();
        self.host_address(&self.address(&still));
    }

    /// The same with any address of the demo.
    #[track_caller]
    pub fn host_address(&self, address: &str) {
        let address = address.replace('&', "&amp;");
        let (width, height) = SITE_FRAME;
        self.page.set_content(&format!(
            "<script>window.__demoMessages = []; window.addEventListener('message', (event) => {{ window.__demoMessages.push(event.data); }});</script>\
             <iframe id=\"demo\" width=\"{width}\" height=\"{height}\" style=\"border:0\" src=\"{address}\"></iframe>"
        ));
    }

    /// The page inside of the frame that `host` made.
    pub fn hosted(&self) -> Locator {
        self.page.frame_locator("#demo")
    }

    /// The messages of this kind that the host has heard so far.
    #[track_caller]
    pub fn host_messages(&self, kind: &str) -> Vec<Value> {
        let all: Vec<Value> = self
            .page
            .read("() => window.__demoMessages ?? []", Value::Null);
        all.into_iter()
            .filter(|message| message["type"] == kind)
            .collect()
    }

    /// Hosts a scene, and waits until the frame is ready.
    #[track_caller]
    pub fn host_ready(&self, scene: &str) {
        self.host(&[("view", scene)]);
        expect(&self.hosted().locator("html"))
            .timeout(READY)
            .to_have_attribute("data-demo-ready", "1");
    }

    /// Hosts a scene, and gives back what the frame posts when it is ready.
    #[track_caller]
    pub fn ready_message(&self, scene: &str) -> Value {
        self.host_ready(scene);
        let ready =
            poll(|| self.host_messages("kangentic-demo-ready")).until(|all| !all.is_empty());
        ready[0].clone()
    }
}

/// A value in an address. The letters that a scene's name or a blob of state has stay as they are.
fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

/// The address of a file of the build that has this in its name, then eight letters of its hash, and then this ending.
#[track_caller]
pub fn assert_hashed(address: &str, name: &str, ending: &str) {
    let hash = address
        .split_once(name)
        .and_then(|(_, rest)| rest.strip_suffix(ending));
    let is_hash = hash.is_some_and(|hash| {
        hash.len() == 8
            && hash
                .bytes()
                .all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f'))
    });
    assert!(is_hash, "{address} is not {name}<hash>{ending}");
}

/// The text that `state=` takes.
pub fn encode_state(state: &Value) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(state.to_string())
}

/// All errors since the case began, but those of the diff editor that harm nobody.
pub fn unexpected_errors() -> Vec<String> {
    let console = console_errors()
        .into_iter()
        .map(|error| format!("console.error: {error}"));
    let uncaught = page_errors()
        .into_iter()
        .map(|error| format!("pageerror: {error}"));
    console
        .chain(uncaught)
        .filter(|error| {
            !list("benignErrors")
                .iter()
                .any(|benign| error.contains(text(benign)))
        })
        .collect()
}

#[track_caller]
pub fn expect_no_errors() {
    let errors = unexpected_errors();
    assert!(errors.is_empty(), "{errors:#?}");
}

/// None of this needs a build or a browser.
pub fn prove() {
    assert_eq!(encoded("board-1_a.b"), "board-1_a.b");
    assert_eq!(encoded("a b&c=\u{e9}"), "a%20b%26c%3D%C3%A9");
    assert_eq!(
        encode_state(&json!({ "a": "\u{fb}?>" })),
        "eyJhIjoiw7s_PiJ9"
    );
}

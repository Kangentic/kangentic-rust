//! Serves the build as any static host can, on this computer alone. Each case has one of its own, so it can hold a file back or
//! answer something else in its place. That works for a frame on another site too, whose requests no page hears.
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use crate::steps::from_script;

const PLAIN: &str = "text/plain; charset=utf-8";

/// Longer than any case. A browser that goes away closes its connections itself.
const PATIENCE: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub kind: &'static str,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            kind: PLAIN,
            body: body.into(),
        }
    }

    pub fn page(html: &str) -> Self {
        Self {
            kind: "text/html; charset=utf-8",
            ..Self::text(200, html)
        }
    }

    pub fn not_there() -> Self {
        Self::text(404, "missing")
    }

    pub fn script(body: &str) -> Self {
        Self {
            kind: "text/javascript; charset=utf-8",
            ..Self::text(200, body)
        }
    }
}

/// Holds an answer back until somebody opens it.
#[derive(Clone, Default)]
pub struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    pub fn open(&self) {
        let (is_open, opened) = &*self.0;
        *is_open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        opened.notify_all();
    }

    pub fn wait(&self) {
        let (is_open, opened) = &*self.0;
        let is_open = is_open.lock().unwrap_or_else(PoisonError::into_inner);
        // After a case that failed nobody opens it any more, and the browser has gone too.
        let _open = opened.wait_timeout_while(is_open, PATIENCE, |is_open| !*is_open);
    }
}

/// Gets the path of a request, and may wait. Without an answer the file is sent.
type Rule = Box<dyn Fn(&str) -> Option<Reply> + Send + Sync>;

struct Build {
    folder: PathBuf,
    /// Where the build lies on its host, such as `/demo/`.
    base: String,
}

/// The place a build was made for, from the first module script of its page.
fn base_of(page: &str) -> Option<String> {
    let script = page
        .split("<script")
        .skip(1)
        .find(|script| script.contains("type=\"module\""))?;
    let address = script.split("src=\"").nth(1)?.split('"').next()?;
    Some(format!("{}/", address.split_once("/assets/")?.0))
}

fn build() -> &'static Build {
    static BUILD: OnceLock<Build> = OnceLock::new();
    BUILD.get_or_init(|| {
        let folder = PathBuf::from(from_script("DEMO_TEST_BUILD"));
        let page = fs::read_to_string(folder.join("index.html"))
            .expect("there is no web build. Run \"npm run build:demo\" first");
        let base = base_of(&page).expect("the page of the build has a module script");
        Build { folder, base }
    })
}

fn kind_of(file: &Path) -> &'static str {
    match file.extension().and_then(|ending| ending.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("wasm") => "application/wasm",
        Some("wav") => "audio/wav",
        Some("txt") => PLAIN,
        _ => "application/octet-stream",
    }
}

fn begun_with(page: &str, script: &str) -> Option<String> {
    let (before, after) = page.split_once("<head>")?;
    Some(format!("{before}<head><script>{script}</script>{after}"))
}

fn file_of(build: &Build, path: &str) -> Reply {
    let Some(name) = path.strip_prefix(build.base.as_str()) else {
        return Reply::text(404, "the build lies somewhere else");
    };
    // The names in a build need no decoding, and nothing here may leave its folder.
    let mut parts = Path::new(name).components();
    if !parts.all(|part| matches!(part, Component::Normal(_))) {
        return Reply::not_there();
    }
    let name = if name.is_empty() || name.ends_with('/') {
        format!("{name}index.html")
    } else {
        name.to_owned()
    };
    let file = build.folder.join(name);
    fs::read(&file).map_or_else(
        |_| Reply::not_there(),
        |body| Reply {
            status: 200,
            kind: kind_of(&file),
            body,
        },
    )
}

/// The path in the first line of a request, such as `GET /demo/?view=board HTTP/1.1`.
fn path_of(line: &str) -> Option<&str> {
    let address = line.split(' ').nth(1)?;
    address.split(['?', '#']).next()
}

#[derive(Default)]
struct Rules {
    all: Mutex<Vec<Arc<Rule>>>,
    is_over: AtomicBool,
}

impl Rules {
    fn answer(&self, path: &str) -> Reply {
        // Not under the lock, because a rule can hold its file for long.
        let rules = self
            .all
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        rules
            .iter()
            .find_map(|rule| rule(path))
            .unwrap_or_else(|| file_of(build(), path))
    }

    /// Answers all that comes on one connection.
    fn serve(&self, connection: &TcpStream) -> std::io::Result<()> {
        connection.set_nodelay(true)?;
        connection.set_read_timeout(Some(PATIENCE))?;
        let mut lines = BufReader::new(connection);
        let mut to_browser = connection;
        loop {
            let mut first = String::new();
            if lines.read_line(&mut first)? == 0 {
                return Ok(());
            }
            let mut line = String::new();
            while lines.read_line(&mut line)? > 2 {
                line.clear();
            }
            let reply = match path_of(&first) {
                Some(path) => self.answer(path),
                None => Reply::text(400, "no request"),
            };
            let Reply { status, kind, body } = reply;
            let head = format!(
                "HTTP/1.1 {status} Here\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: no-store\r\n\r\n",
                body.len()
            );
            to_browser.write_all(head.as_bytes())?;
            to_browser.write_all(&body)?;
        }
    }
}

pub struct Server {
    address: SocketAddr,
    rules: Arc<Rules>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a server");
        let address = listener.local_addr().expect("its address");
        let rules = Arc::new(Rules::default());
        let for_all = Arc::clone(&rules);
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                if for_all.is_over.load(Ordering::Relaxed) {
                    return;
                }
                let rules = Arc::clone(&for_all);
                std::thread::spawn(move || {
                    // A browser that goes away while it is answered is no failure.
                    let _ = rules.serve(&connection);
                });
            }
        });
        Self { address, rules }
    }

    /// The entry page of the build.
    pub fn address(&self) -> String {
        format!("http://{}{}", self.address, build().base)
    }

    /// Where the build lies on its host, such as `/demo/`.
    pub fn base(&self) -> &'static str {
        &build().base
    }

    /// A path of this server as another site than the build has it. A browser takes the two names of this computer for two sites.
    pub fn on_another_site(&self, path: &str) -> String {
        format!("http://localhost:{}{path}", self.address.port())
    }

    /// Puts a script before all others of the entry page. A page's own script for new documents does not reach a frame of another site.
    pub fn begin_page_with(&self, script: &str) {
        let build = build();
        let page = fs::read_to_string(build.folder.join("index.html")).expect("the entry page");
        let page = begun_with(&page, script).expect("the entry page has a head");
        self.answer(move |path| (path == build.base).then(|| Reply::page(&page)));
    }

    /// Asks this rule for each request from now on. The first one that has an answer gives it.
    pub fn answer(&self, rule: impl Fn(&str) -> Option<Reply> + Send + Sync + 'static) {
        let mut all = self
            .rules
            .all
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        all.push(Arc::new(Box::new(rule)));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.rules.is_over.store(true, Ordering::Relaxed);
        // It wakes the thread that waits for the next connection. If that has ended, nothing has to wake.
        let _ = TcpStream::connect(self.address);
    }
}

/// None of this needs a build or a browser.
pub fn prove() {
    let page = r#"<script>first()</script><script type="module" crossorigin src="/kangentic/assets/index-1.js"></script>"#;
    assert_eq!(base_of(page).as_deref(), Some("/kangentic/"));
    let at_the_root = r#"<script type="module" src="/assets/index-1.js"></script>"#;
    assert_eq!(base_of(at_the_root).as_deref(), Some("/"));
    assert_eq!(base_of("<script>first()</script>"), None);
    let elsewhere = r#"<script type="module" src="/app.js"></script>"#;
    assert_eq!(base_of(elsewhere), None);
    assert_eq!(path_of("GET /demo/?view=a HTTP/1.1\r\n"), Some("/demo/"));
    assert_eq!(path_of("GET\r\n"), None);

    let begun = begun_with("<html><head><meta></head>", "one()");
    let wanted = "<html><head><script>one()</script><meta></head>";
    assert_eq!(begun.as_deref(), Some(wanted));

    // This program is a file that is there, and lies outside of the folder.
    let program = std::env::current_exe().expect("this program");
    let program = program.to_str().expect("its path").replace('\\', "/");
    let build = Build {
        folder: std::env::temp_dir(),
        base: "/demo/".to_owned(),
    };
    assert_eq!(file_of(&build, "/other/").status, 404);
    assert_eq!(file_of(&build, "/demo/../secret").status, 404);
    assert_eq!(file_of(&build, &format!("/demo/{program}")).status, 404);
    assert_eq!(file_of(&build, "/demo/no-such-file.js").status, 404);
    assert_eq!(kind_of(Path::new("a/b.wasm")), "application/wasm");

    let server = Server::start();
    server.answer(|path| (path == "/one").then(|| Reply::script("1")));
    server.answer(|_| Some(Reply::not_there()));
    let mut connection = TcpStream::connect(server.address).expect("a connection");
    let mut answers = BufReader::new(connection.try_clone().expect("the same one"));
    for (path, wanted) in [("/one", "HTTP/1.1 200 Here"), ("/two", "HTTP/1.1 404 Here")] {
        let ask = format!("GET {path} HTTP/1.1\r\nhost: here\r\n\r\n");
        connection.write_all(ask.as_bytes()).expect("a question");
        let mut first = String::new();
        answers.read_line(&mut first).expect("an answer");
        assert_eq!(first.trim(), wanted, "{path}");
        let mut length = 0;
        loop {
            let mut line = String::new();
            answers.read_line(&mut line).expect("a line");
            if let Some(count) = line.strip_prefix("content-length: ") {
                length = count.trim().parse().expect("a number");
            }
            if line.trim().is_empty() {
                break;
            }
        }
        let mut body = vec![0; length];
        std::io::Read::read_exact(&mut answers, &mut body).expect("the body");
    }
}

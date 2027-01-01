//! The pages the checks open, from a small server on this computer. `127.0.0.1` and `localhost` are two
//! sites to a browser, so one server stands in for both.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

pub const FILE_SIZE: usize = 300_000;

#[derive(Clone, Copy)]
pub struct Pages {
    port: u16,
}

impl Pages {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A browser that goes away in the middle is not a problem here.
                thread::spawn(move || drop(answer(stream)));
            }
        });
        Ok(Self { port })
    }

    pub fn here(self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn other_site(self, path: &str) -> String {
        format!("http://localhost:{}{path}", self.port)
    }
}

fn answer(mut stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut request = Vec::new();
    let mut part = [0; 2048];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let length = stream.read(&mut part)?;
        if length == 0 {
            return Ok(());
        }
        request.extend_from_slice(&part[..length]);
    }
    let head = request
        .windows(4)
        .position(|end| end == b"\r\n\r\n")
        .map_or(request.len(), |end| end + 4);
    let had = request.len() - head;
    let request = String::from_utf8_lossy(&request[..head]);
    let path = request.split(' ').nth(1).unwrap_or("/");
    let header = |name: &str| {
        let line = request.lines().find_map(|line| {
            line.split_once(": ")
                .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        });
        line.map_or_else(String::new, |(_, value)| value.to_owned())
    };
    let port = header("host")
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .to_owned();
    // A form's fields. A connection that closes before they are read takes the answer with it.
    let fields = header("content-length").parse().unwrap_or(0_u64);
    io::copy(
        &mut (&stream).take(fields.saturating_sub(had as u64)),
        &mut io::sink(),
    )?;
    if path == "/slow" {
        thread::sleep(Duration::from_secs(5));
    }
    let (status, more, body) = match path {
        "/app" => ("200 OK", "", app()),
        "/green" => ("200 OK", "", page("green", "#00a000")),
        "/blue" => ("200 OK", "", page("blue", "#0000c0")),
        "/holder" => ("200 OK", "", holder(&port)),
        "/loop" => (
            "200 OK",
            "",
            format!(
                "{}<script>setTimeout(() => {{ for (;;) {{}} }}, 500)</script>",
                page("loop", "#0000c0")
            ),
        ),
        "/busy" => ("200 OK", "", busy()),
        "/form" => ("200 OK", "", form()),
        "/signed-in" => ("200 OK", "", page("signed in", "#808080")),
        "/sign-in" => (
            "200 OK",
            "Set-Cookie: login=secret; HttpOnly; Path=/; Max-Age=864000\r\n",
            page("signed in", "#808080"),
        ),
        "/sign-in-late" => (
            "200 OK",
            "Set-Cookie: late=secret; HttpOnly; Path=/; Max-Age=864000\r\n",
            page("signed in", "#808080"),
        ),
        "/cookies" => ("200 OK", "", header("cookie")),
        "/agent" => ("200 OK", "", header("user-agent")),
        "/worker.js" => ("200 OK", "", worker(&header("user-agent"))),
        "/file" => (
            "200 OK",
            "Content-Disposition: attachment; filename=\"report.txt\"\r\n",
            "x".repeat(FILE_SIZE),
        ),
        "/slow-file" => (
            "200 OK",
            "Content-Disposition: attachment; filename=\"slow.txt\"\r\n",
            "x".repeat(FILE_SIZE),
        ),
        "/slow" => ("200 OK", "", page("slow", "#808080")),
        "/private" => (
            "401 Unauthorized",
            "WWW-Authenticate: Basic realm=\"private\"\r\n",
            page("private", "#808080"),
        ),
        "/to-app" => (
            "302 Found",
            "Location: someapp://callback\r\n",
            String::new(),
        ),
        "/leave" => (
            "200 OK",
            "",
            format!(
                "{}<script>addEventListener('beforeunload', event => event.preventDefault())</script>",
                page("leave", "#808080")
            ),
        ),
        _ => ("404 Not Found", "", page("missing", "#c00000")),
    };
    let kind = if path.ends_with(".js") {
        "text/javascript"
    } else {
        "text/html"
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\n{more}Connection: close\r\n\r\n",
        body.len()
    )?;
    let (first, second) = body.split_at(if path == "/slow-file" {
        FILE_SIZE / 2
    } else {
        0
    });
    if !first.is_empty() {
        stream.write_all(first.as_bytes())?;
        thread::sleep(Duration::from_secs(3));
    }
    stream.write_all(second.as_bytes())
}

fn app() -> String {
    "<!doctype html><title>app</title><body style='margin:0;background:#00a000'>\
     <input id='mine' style='position:absolute;left:10px;top:10px;width:300px'>"
        .to_owned()
}

fn page(name: &str, color: &str) -> String {
    format!(
        "<!doctype html><title>{name}</title><body style='margin:0;background:{color}'>\
         <button style='position:absolute;left:20px;top:20px;width:80px;height:30px' \
         onclick='window.clicks=(window.clicks||0)+1'>press</button>\
         <input id='field' style='position:absolute;left:120px;top:20px;width:100px'>\
         <script>window.ticks=0;(function tick(){{ticks++;requestAnimationFrame(tick)}})()</script>"
    )
}

/// A sign-in as real sites have it, so that a browser takes it for one.
fn form() -> String {
    "<!doctype html><title>sign in</title><body style='margin:0;background:#fff'>\
     <form method='post' action='/signed-in'>\
     <input id='name' name='email' type='email' autocomplete='username'>\
     <input id='password' name='password' type='password' autocomplete='current-password'>\
     <button>Sign in</button></form>"
        .to_owned()
}

/// A worker of any kind. It tells the user agent its script was asked for with, its own, and the one it asks with.
fn worker(asked_with: &str) -> String {
    format!(
        "const tell = async port => port.postMessage([{asked_with:?}, navigator.userAgent, \
         await (await fetch('/agent')).text()]);\
         self.onconnect = event => tell(event.ports[0]);\
         self.onmessage = event => tell(event.ports[0]);"
    )
}

/// The page lets its frame ask for a place. Else the browser refuses by itself, and nobody is asked.
fn holder(port: &str) -> String {
    format!(
        "<!doctype html><title>holder</title><body style='margin:0;background:#00a000'>\
         <iframe src='http://localhost:{port}/blue' allow='geolocation' \
         style='position:absolute;left:50px;top:50px;width:240px;height:150px;border:0'></iframe>"
    )
}

/// A page with some weight: 3,000 rows, 16 MB of numbers, and a change four times a second.
fn busy() -> String {
    "<!doctype html><title>busy</title><body style='font:12px sans-serif'><h3 id='count'>0</h3>\
     <table id='rows'></table><script>\
     const rows=document.getElementById('rows');\
     rows.innerHTML=Array.from({length:3000},(_,i)=>`<tr><td>${i}</td><td>row ${i}</td><td>${'word '.repeat(8)}</td></tr>`).join('');\
     window.kept=new Float64Array(2000000).fill(1.5);window.ticks=0;\
     setInterval(()=>{ticks++;count.textContent=ticks;rows.rows[ticks%3000].cells[1].textContent='changed '+ticks},250);\
     </script>"
        .to_owned()
}

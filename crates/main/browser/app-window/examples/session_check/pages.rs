//! The pages the checks open, from a small server on this computer. `127.0.0.1` and `localhost` are two sites
//! to a browser.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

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
                // A browser that goes away in the middle is no problem here.
                thread::spawn(move || drop(answer(stream, port)));
            }
        });
        Ok(Self { port })
    }

    pub fn at(self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

/// An address of this computer that nobody answers.
pub fn nobody() -> io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(format!(
        "http://127.0.0.1:{}/",
        listener.local_addr()?.port()
    ))
}

fn answer(mut stream: TcpStream, port: u16) -> io::Result<()> {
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
    let request = String::from_utf8_lossy(&request);
    let path = request.split(' ').nth(1).unwrap_or("/");
    let page = |name: &str| format!("<!doctype html><title>{name}</title><body>{name}");
    let attachment = "Content-Disposition: attachment; filename=\"session-check.txt\"\r\n";
    let (status, more, body) = match path {
        "/to-green" => ("302 Found", "Location: /green\r\n", String::new()),
        "/private" => (
            "401 Unauthorized",
            "WWW-Authenticate: Basic realm=\"private\"\r\n",
            page("private"),
        ),
        "/slow" => {
            thread::sleep(Duration::from_secs(3));
            ("200 OK", "", page("slow"))
        }
        "/link" => (
            "200 OK",
            "",
            "<!doctype html><a href='/blue' style='position: fixed; inset: 0'>link</a>".to_owned(),
        ),
        "/late-file" => {
            thread::sleep(Duration::from_millis(600));
            ("200 OK", attachment, "x".repeat(200_000))
        }
        "/nothing" => ("204 No Content", "", String::new()),
        "/leave" => (
            "200 OK",
            "",
            page("leave")
                + "<script>addEventListener('beforeunload', event => event.preventDefault())</script>",
        ),
        "/file" | "/slow-file" => ("200 OK", attachment, "x".repeat(200_000)),
        "/sign-in" => (
            "200 OK",
            "Set-Cookie: login=secret; HttpOnly; Path=/; Max-Age=864000\r\nSet-Cookie: visit=1; Path=/\r\n",
            page("signed in"),
        ),
        "/not-in-a-frame" | "/not-in-a-frame-either" | "/nor-this" => (
            "200 OK",
            "Content-Security-Policy: frame-ancestors 'none'\r\n",
            page("alone"),
        ),
        "/frames" => (
            "200 OK",
            "",
            page("frames")
                + &format!(
                    "<iframe src='/green'></iframe><iframe src='/not-in-a-frame'></iframe>\
                     <iframe src='http://localhost:{port}/not-in-a-frame-either'></iframe>\
                     <iframe sandbox='allow-scripts' src='/inner'></iframe>\
                     <iframe sandbox='allow-scripts' src='/own-rule'></iframe>"
                ),
        ),
        "/under-a-frame" => (
            "200 OK",
            "",
            page("under a frame")
                + &format!(
                    "<iframe src='http://localhost:{port}/green' \
                     style='position: fixed; inset: 0; width: 100%; height: 100%'></iframe>"
                ),
        ),
        "/inner" => (
            "200 OK",
            "",
            page("inner") + "<iframe src='/nor-this'></iframe>",
        ),
        "/own-rule" => (
            "200 OK",
            "Content-Security-Policy: frame-src 'none'\r\n",
            page("own rule") + "<iframe src='/ruled-out'></iframe>",
        ),
        path => ("200 OK", "", page(path.trim_start_matches('/'))),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\n{more}Connection: close\r\n\r\n",
        body.len()
    )?;
    let (first, second) = body.split_at(if path == "/slow-file" {
        body.len() / 2
    } else {
        0
    });
    if !first.is_empty() {
        stream.write_all(first.as_bytes())?;
        thread::sleep(Duration::from_secs(2));
    }
    stream.write_all(second.as_bytes())
}

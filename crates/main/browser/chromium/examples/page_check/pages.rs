//! The pages the checks open, from a small server on this computer. `127.0.0.1` and `localhost` are two sites
//! to a browser.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

/// The size of the large file.
pub const LARGE: usize = 5_000_000;

/// How much of the endless file went out.
pub static SENT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
pub struct Pages {
    port: u16,
}

impl Pages {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let pages = Self {
            port: listener.local_addr()?.port(),
        };
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A browser that goes away in the middle is no problem here.
                thread::spawn(move || drop(pages.answer(stream)));
            }
        });
        Ok(pages)
    }

    pub fn at(self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// The same page from another site.
    pub fn elsewhere(self, path: &str) -> String {
        format!("http://localhost:{}{path}", self.port)
    }

    fn answer(self, mut stream: TcpStream) -> io::Result<()> {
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
        let is_signed_in = request.contains("login=secret");
        let page =
            |name: &str, more: &str| format!("<!doctype html><title>{name}</title><body>{more}");
        let (status, header, body) = match path {
            "/still" => (
                "200 OK",
                "",
                page(
                    "still",
                    &format!(
                        "<style>body {{ margin: 0; height: 3000px; background: rgb(255 0 0) }}
                         #green {{ position: absolute; top: 1000px; left: 0; width: 300px; height: 300px;
                                   background: rgb(0 255 0) }}</style>
                         <div id=green></div>
                         <iframe sandbox=allow-scripts src='/sandboxed#part-1'></iframe>
                         <iframe src='/near#part-2'></iframe>
                         <div id=host></div>
                         <iframe src='{}'></iframe>
                         <script>
                           const shadow = host.attachShadow({{ mode: 'open' }});
                           shadow.innerHTML = '<iframe src=/in-shadow></iframe>';
                         </script>",
                        self.elsewhere("/far")
                    ),
                ),
            ),
            "/near" => (
                "200 OK",
                "",
                page("near", "<iframe srcdoc='<title>inner</title>'></iframe>"),
            ),
            "/far" => ("200 OK", "", page("far", "<iframe src='/nested'></iframe>")),
            "/signed" => (
                "200 OK",
                "Set-Cookie: login=secret; HttpOnly; Path=/\r\n",
                page(
                    "signed",
                    &format!("<iframe src='{}'></iframe>", self.elsewhere("/far")),
                ),
            ),
            "/with-busy" => (
                "200 OK",
                "",
                page("with busy", "<iframe sandbox=allow-scripts src='/busy'></iframe>"),
            ),
            "/busy" => (
                "200 OK",
                "",
                page(
                    "busy",
                    "<script>setTimeout(() => { while (true); }, 300)</script>",
                ),
            ),
            "/private.txt" if is_signed_in => ("200 OK", "", "for you".to_owned()),
            "/private.txt" => ("403 Forbidden", "", "not for you".to_owned()),
            "/missing.png" => ("404 Not Found", "X-Why: gone\r\n", "missing".to_owned()),
            "/large.bin" => ("200 OK", "", "x".repeat(LARGE)),
            "/endless.bin" => return self.endless(&mut stream),
            path => ("200 OK", "", page(path.trim_start_matches('/'), "")),
        };
        let media_type = match path.rsplit_once('.') {
            Some((_, "png")) => "image/png",
            Some((_, "txt")) => "text/plain",
            Some(_) => "application/octet-stream",
            None => "text/html; charset=utf-8",
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {media_type}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\n{header}Connection: close\r\n\r\n",
            body.len()
        )?;
        stream.write_all(body.as_bytes())
    }

    /// Two megabytes in four seconds.
    fn endless(self, stream: &mut TcpStream) -> io::Result<()> {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
        )?;
        for _ in 0..20 {
            stream.write_all(&[b'x'; 100_000])?;
            SENT.fetch_add(100_000, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }
}

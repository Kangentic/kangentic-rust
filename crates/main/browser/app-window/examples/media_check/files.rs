//! The page and the files, from a small server on this computer. A player asks for parts of a file, and it can only
//! move to another place in one when it gets them.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const PAGE: &str = include_str!("page.html");

/// A player as a site has it, and below it the app's own for a saved file, which gives way to a card when the file does
/// not play (`file-originals.ts`).
const LOOK: &str = r#"<!doctype html><meta charset="utf-8"><title>look</title>
<style>body{font:14px sans-serif;margin:8px;background:#ddd}</style>
<TAG id="plain" src="/NAME" controls width="260"></TAG><br><br>
<TAG id="saved" src="/NAME" controls width="260" preload="metadata" onerror="this.remove();document.getElementById('file-card').hidden=false"></TAG>
<div id="file-card" hidden>The card of NAME</div>"#;

/// Serves the folder until this program ends, and gives the address of the page.
pub fn serve(folder: PathBuf) -> io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let folder = folder.clone();
            // A player breaks off when it has enough of a file.
            thread::spawn(move || drop(answer(stream, &folder)));
        }
    });
    Ok(format!("http://127.0.0.1:{port}/"))
}

fn answer(mut stream: TcpStream, folder: &Path) -> io::Result<()> {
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
    let path = request
        .split(' ')
        .nth(1)
        .unwrap_or("/")
        .trim_start_matches('/');
    let names = names(folder)?;
    let (kind, body) = match path {
        "" => ("text/html; charset=utf-8", PAGE.as_bytes().to_vec()),
        "files" => ("application/json", serde_json::to_vec(&names)?),
        name if names.iter().any(|one| one == name) => {
            (kind_of(name), std::fs::read(folder.join(name))?)
        }
        name if names
            .iter()
            .any(|one| name.strip_prefix("look/") == Some(one)) =>
        {
            let name = name.trim_start_matches("look/");
            let is_video = kind_of(name).starts_with("video");
            let page = LOOK
                .replace("NAME", name)
                .replace("TAG", if is_video { "video" } else { "audio" });
            ("text/html; charset=utf-8", page.into_bytes())
        }
        _ => {
            return stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    };
    let whole = body.len();
    let asked = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let range = value.trim().strip_prefix("bytes=")?;
        name.eq_ignore_ascii_case("range")
            .then(|| part_of(range, whole))?
    });
    let (status, more, (from, to)) = match asked {
        Some((from, to)) => (
            "206 Partial Content",
            format!("Content-Range: bytes {from}-{}/{whole}\r\n", to - 1),
            (from, to),
        ),
        None => ("200 OK", String::new(), (0, whole)),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n\
         Cache-Control: no-store\r\n{more}Connection: close\r\n\r\n",
        to - from
    )?;
    stream.write_all(&body[from..to])
}

/// `5-9` or `5-`, as the first byte and the one after the last.
fn part_of(range: &str, whole: usize) -> Option<(usize, usize)> {
    let (from, to) = range.split_once('-')?;
    let from = from.parse().ok()?;
    let to = to
        .parse()
        .map_or(whole, |last: usize| whole.min(last.saturating_add(1)));
    (from < to).then_some((from, to))
}

pub fn names(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// As the app's server names them (`artifact-server.ts`).
fn kind_of(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("webm") => "video/webm",
        Some("mp4") => "video/mp4",
        Some("m4a") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("mov") => "video/quicktime",
        Some("ogv") => "video/ogg",
        Some("mp3") => "audio/mpeg",
        Some("ogg" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        _ => "application/octet-stream",
    }
}

//! A question over HTTP to a server of the program, and its answer.
use std::io::{Error, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// What a server may take to answer.
const ANSWER: Duration = Duration::from_secs(60);

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Asks a server on this computer. `headers` are whole lines, each with its end. With a body it is a `POST` of JSON, and else a `GET`.
pub fn ask(host: &str, path: &str, headers: &str, body: Option<&str>) -> Result<Reply, Error> {
    let (method, more) = match body {
        Some(body) => (
            "POST",
            format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ),
        ),
        None => ("GET", String::new()),
    };
    let body = body.unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{more}{headers}\r\n{body}"
    );
    let mut connection = TcpStream::connect(host)?;
    connection.set_read_timeout(Some(ANSWER))?;
    connection.write_all(request.as_bytes())?;
    let mut answer = Vec::new();
    connection.read_to_end(&mut answer)?;
    read(&answer).ok_or_else(|| {
        let said = String::from_utf8_lossy(&answer).into_owned();
        Error::new(ErrorKind::InvalidData, format!("half an answer: {said}"))
    })
}

/// Each byte that is no letter and no digit by its number, so that a text can stand in an address.
pub fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(byte).to_string(),
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

/// An answer that is whole. 0.74.0 can send the body in pieces, each behind its length.
fn read(answer: &[u8]) -> Option<Reply> {
    let (head, mut rest) = split_at(answer, "\r\n\r\n")?;
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    let status = head.split(' ').nth(1)?.parse().ok()?;
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"));
    if let Some(length) = length {
        let body = rest.get(..length.trim().parse().ok()?)?.to_vec();
        return Some(Reply { status, body });
    }
    if !head.contains("transfer-encoding: chunked") {
        let body = rest.to_vec();
        return Some(Reply { status, body });
    }
    let mut body = Vec::new();
    loop {
        let (line, pieces) = split_at(rest, "\r\n")?;
        let length = usize::from_str_radix(std::str::from_utf8(line).ok()?.trim(), 16).ok()?;
        if length == 0 {
            return Some(Reply { status, body });
        }
        body.extend_from_slice(pieces.get(..length)?);
        // Each piece ends on a line of its own.
        rest = pieces.get(length + 2..)?;
    }
}

/// What stands before and behind the first place of these letters.
fn split_at<'a>(bytes: &'a [u8], wanted: &str) -> Option<(&'a [u8], &'a [u8])> {
    let mut places = bytes.windows(wanted.len());
    let place = places.position(|part| part == wanted.as_bytes())?;
    Some((&bytes[..place], &bytes[place + wanted.len()..]))
}

/// An answer in pieces is put together, and half of one is none.
pub fn prove() {
    let body = |answer: &[u8]| read(answer).map(|reply| (reply.status, reply.body));
    let whole = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4\r\n\": 1\r\n1\r\n}\r\n0\r\n\r\n";
    assert_eq!(body(whole), Some((200, b"{\"a\": 1}".to_vec())));
    assert_eq!(body(&whole[..60]), None);
    let plain = b"HTTP/1.1 403 Forbidden\r\nContent-Length: 2\r\n\r\n{}";
    assert_eq!(body(plain), Some((403, b"{}".to_vec())));
    assert_eq!(body(&plain[..plain.len() - 1]), None);
    assert_eq!(encoded("[a=\"To Do\"]"), "%5Ba%3D%22To%20Do%22%5D");
}

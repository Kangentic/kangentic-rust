//! An agent that calls the program's tools, as a real one does over the address that the program writes down for it.
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::poll;
use crate::folders::Project;

/// What a tool may take to answer.
const ANSWER: Duration = Duration::from_secs(60);

/// What a tool answered: whether it refused, and its text.
pub struct Answer {
    pub is_error: bool,
    pub text: String,
}

/// The way to the tools that one session of an agent has. The address names the session, so the program knows who asks.
pub struct Caller {
    host: String,
    path: String,
    /// The lines of the request that the program wants to see, such as its token.
    headers: String,
}

impl Caller {
    /// Reads the address that the program wrote down for the agents of this project.
    #[track_caller]
    pub fn of(project: &Project, session: &str) -> Self {
        let file = project.path().join(".kangentic/mcp-config.json");
        poll(|| file.exists()).timeout(10_000).to_be(true);
        let text = fs::read_to_string(&file).expect("the address of the tools");
        let written: Value = serde_json::from_str(&text).expect("an address in JSON");
        let server = &written["mcpServers"]["kangentic"];
        let url = server["url"].as_str().expect("the address of the tools");
        let address = url
            .strip_prefix("http://")
            .expect("an address on this computer");
        let (host, path) = address.split_once('/').expect("an address with a path");
        let headers = server["headers"].as_object().expect("what a request needs");
        let headers = headers.iter().map(|(name, value)| {
            let value = value.as_str().expect("a header that is a text");
            format!("{name}: {value}\r\n")
        });
        Self {
            host: host.to_owned(),
            path: format!("/{path}/{session}"),
            headers: headers.collect(),
        }
    }

    /// Calls a tool, which may refuse. An error is a call that reached no tool. This claims nothing, so it can run beside the test.
    pub fn ask(&self, tool: &str, arguments: &Value) -> Result<Answer, String> {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": arguments },
        });
        let answer = self
            .post(&body.to_string())
            .map_err(|error| error.to_string())?;
        let whole = || format!("{tool}: {}", String::from_utf8_lossy(&answer));
        let body = body_of(&answer).ok_or_else(whole)?;
        let said: Value = serde_json::from_slice(&body).map_err(|_| whole())?;
        let result = said.get("result").ok_or_else(whole)?;
        Ok(Answer {
            is_error: result["isError"] == true,
            text: result["content"].to_string(),
        })
    }

    /// Calls a tool that has to do its work, and gives back what it says.
    #[track_caller]
    pub fn call(&self, tool: &str, arguments: &Value) -> String {
        let answer = match self.ask(tool, arguments) {
            Ok(answer) => answer,
            Err(error) => panic!("the tool did not answer: {error}"),
        };
        assert!(!answer.is_error, "{tool}: {}", answer.text);
        answer.text
    }

    fn post(&self, body: &str) -> std::io::Result<Vec<u8>> {
        let Self {
            host,
            path,
            headers,
        } = self;
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        );
        let mut connection = TcpStream::connect(host)?;
        connection.set_read_timeout(Some(ANSWER))?;
        connection.write_all(request.as_bytes())?;
        let mut answer = Vec::new();
        connection.read_to_end(&mut answer)?;
        Ok(answer)
    }
}

/// The body of an answer, when it is whole. 0.74.0 can send it in pieces, each behind its length.
fn body_of(answer: &[u8]) -> Option<Vec<u8>> {
    let (head, mut rest) = split_at(answer, "\r\n\r\n")?;
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    if !head.contains("transfer-encoding: chunked") {
        return Some(rest.to_vec());
    }
    let mut whole = Vec::new();
    loop {
        let (line, pieces) = split_at(rest, "\r\n")?;
        let length = usize::from_str_radix(std::str::from_utf8(line).ok()?.trim(), 16).ok()?;
        if length == 0 {
            return Some(whole);
        }
        whole.extend_from_slice(pieces.get(..length)?);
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
    let whole = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4\r\n\": 1\r\n1\r\n}\r\n0\r\n\r\n";
    assert_eq!(body_of(whole).as_deref(), Some(&b"{\"a\": 1}"[..]));
    assert_eq!(body_of(&whole[..60]), None);
    let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
    assert_eq!(body_of(plain).as_deref(), Some(&b"{}"[..]));
}

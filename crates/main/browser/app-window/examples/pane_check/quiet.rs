//! Whom the browser asks for something by itself. `quiet` plays the pages in a program of its own, with Chromium's log of the
//! net switched on, and reads that log once the browser has let go of it.
//!
//! The log holds what this computer did. So it stays in the folder of the run, and only names and addresses of hosts are
//! printed.

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{ProfileName, Rect};
use serde_json::{Value, json};

use crate::rig::{LIMIT, Outcome, Rig, Tab, Watcher, pause};

/// The half that opens the pages.
pub const PAGES: &str = "quiet-pages";

/// The browser takes more switches from it, one in a line. On Windows only one that was built for tests does, and on Linux
/// only one in the test container.
const SWITCHES: &str = "KANGENTIC_DRIVEN_SWITCHES";

/// Our own server under a name that is not of this computer. Some of what Chromium asks others is left out for local pages.
const SHOP: &str = "shop.test";

/// A system that is set to find its proxy by itself has each browser look this name up in the local network. A page behind such
/// a proxy needs it, and the user's setting asks for it. Where a computer answers to that name the check fails,
/// because the proxy's script is fetched from there.
const PROXY: &str = "wpad";

/// The last thing Chromium began by itself came five seconds after its start, and one second after a form was sent.
const WAIT_MS: u64 = 10_000;

/// Plays the pages with the log on, and says how many checks failed.
pub fn play_logged(folder: &Path) -> Outcome<i32> {
    let log = folder.join("net-log.json");
    let mut switches = std::env::var(SWITCHES).unwrap_or_default();
    switches.push_str(&format!(
        "\nlog-net-log={}\nhost-resolver-rules=MAP {SHOP} 127.0.0.1",
        log.display()
    ));
    let played = Command::new(std::env::current_exe()?)
        .arg(PAGES)
        .arg(folder)
        .env(SWITCHES, switches.trim_start())
        .status()?;
    if !played.success() {
        return Ok(1);
    }
    let asked = Asked::read(&whole(&log)?)?;
    let sites = BTreeSet::from(["127.0.0.1", "localhost", SHOP].map(str::to_owned));
    let missing: Vec<_> = sites.difference(&asked.ours).collect();
    let mut failed = 0;
    let mut check = |what: &str, passed: bool, detail: String| {
        failed += i32::from(!passed);
        println!(
            "{}  {what}  {detail}",
            if passed { "ok    " } else { "FAILED" }
        );
    };
    check(
        "the log has the forms that our own pages sent",
        missing.is_empty(),
        format!("{missing:?}"),
    );
    check(
        "the browser asked for nothing that no page asked for",
        asked.others.is_empty(),
        format!("{:#?}", asked.others),
    );
    if failed == 0 {
        println!("every check passed");
    }
    Ok(failed)
}

/// The browser ends a moment after the program that had its window, and the end of its log comes last.
fn whole(log: &Path) -> Outcome<Value> {
    let until = Instant::now() + LIMIT;
    loop {
        let read = std::fs::read(log)
            .map_err(|error| format!("the browser wrote no log of the net: {error}"))
            .and_then(|text| {
                serde_json::from_slice(&text)
                    .map_err(|error| format!("the log of the net has no end: {error}"))
            });
        match read {
            Ok(log) => return Ok(log),
            Err(error) if Instant::now() > until => return Err(error.into()),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// What the log says.
#[derive(Default)]
struct Asked {
    /// The hosts of our own server that got a form.
    ours: BTreeSet<String>,
    /// All else: a request, the look-up of a name, a connection.
    others: BTreeSet<String>,
}

impl Asked {
    fn read(log: &Value) -> Outcome<Self> {
        let number = |name: &str| {
            let number = log["constants"]["logEventTypes"][name].as_i64();
            number.ok_or_else(|| format!("this Chromium has no event {name}"))
        };
        let (request, name) = (
            number("URL_REQUEST_START_JOB")?,
            number("HOST_RESOLVER_MANAGER_JOB")?,
        );
        let (tcp, udp, sent) = (
            number("TCP_CONNECT_ATTEMPT")?,
            number("UDP_CONNECT")?,
            number("UDP_BYTES_SENT")?,
        );
        let begin = log["constants"]["logEventPhase"]["PHASE_BEGIN"]
            .as_i64()
            .ok_or("this Chromium does not say what begins an event")?;
        let events = log["events"].as_array().ok_or("the log has no events")?;
        let mut asked = Self::default();
        // Who asks, as the number Chromium has for it, and where a UDP socket leads. Both by the source of an event.
        let (mut askers, mut sockets) = (HashMap::new(), HashMap::new());
        for event in events {
            let (source, params) = (event["source"]["id"].as_i64(), &event["params"]);
            if let Some(asker) = params["traffic_annotation"].as_i64() {
                askers.insert(source, asker);
            }
            let kind = event["type"].as_i64();
            let address = params["address"].as_str();
            // Only the end of such an event may leave it out. Under another name nothing would be found any more.
            let what = match kind {
                _ if event["phase"].as_i64() != Some(begin) => None,
                Some(kind) if kind == request => Some("url"),
                Some(kind) if kind == name => Some("host"),
                Some(kind) if kind == tcp || kind == udp => Some("address"),
                _ => None,
            };
            if let Some(what) = what.filter(|what| !params[*what].is_string()) {
                return Err(format!("an event of this Chromium has no {what}: {event}").into());
            }
            if kind == Some(request) {
                let url = params["url"].as_str().unwrap_or_default();
                asked.request(url, askers.get(&source).copied());
            } else if kind == Some(name) {
                if let Some(host) = params["host"]
                    .as_str()
                    .filter(|host| !is_ours(host_of(host)) && host_of(host) != PROXY)
                {
                    asked.others.insert(format!("the name {}", host_of(host)));
                }
            } else if kind == Some(tcp) {
                if let Some(address) = address.filter(|address| !is_here(address)) {
                    asked.others.insert(format!("a connection to {address}"));
                }
            } else if kind == Some(udp) {
                // The end of the event has no address.
                if let Some(address) = address {
                    sockets.insert(source, address);
                }
            } else if kind == Some(sent)
                // A socket without a connection names the address with each packet. To learn whether this computer has IPv6,
                // Chromium opens a socket and sends nothing.
                && let Some(address) = address
                    .or_else(|| sockets.get(&source).copied())
                    .filter(|address| !is_here(address))
            {
                asked.others.insert(format!("a packet to {address}"));
            }
        }
        Ok(asked)
    }

    fn request(&mut self, url: &str, asker: Option<i64>) {
        // One without a host, such as `data:`, leaves nothing out of this computer.
        let host = host_of(url);
        if host.is_empty() {
            return;
        }
        if !is_ours(host) {
            let asker = asker.map_or_else(|| "nobody named".to_owned(), |asker| asker.to_string());
            self.others.insert(format!("{host}, asked by {asker}"));
        } else if url.ends_with("/signed-in") {
            self.ours.insert(host.to_owned());
        }
    }
}

/// The host of an address, or of a name with or without its scheme and port.
fn host_of(address: &str) -> &str {
    let rest = match address.split_once("://") {
        Some((_, rest)) => rest,
        None if address.contains('/') || address.starts_with("data:") => return "",
        None => address,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    host.rsplit_once(':').map_or(host, |(host, _)| host)
}

fn is_ours(host: &str) -> bool {
    ["127.0.0.1", "localhost", SHOP].contains(&host)
}

fn is_here(address: &str) -> bool {
    let ip = address.parse::<SocketAddr>().map(|address| address.ip());
    ip.or_else(|_| address.parse::<IpAddr>())
        .is_ok_and(|ip| ip.is_loopback())
}

/// The app's page is there already. A person's pane and an agent's hidden page each sign in on two sites.
pub async fn pages(rig: &Rig) -> Outcome {
    let shop = rig.pages.here("/form").replace("127.0.0.1", SHOP);
    let pane = rig.create("kng-one", Rect::new(60, 60, 500, 400)).await?;
    sign_in(rig, &pane, &rig.pages.here("/form")).await?;
    sign_in(rig, &pane, &shop).await?;

    let client = Arc::new(Watcher::default());
    let mut setup = rig.setup(Rect::new(0, 0, 1280, 800), &client);
    setup.place.is_shown = false;
    let created = rig.panes.create(&ProfileName::from_jar("kng-two")?, setup);
    let hidden = Tab {
        pane: tokio::time::timeout(LIMIT, created).await??,
        client,
    };
    sign_in(rig, &hidden, &rig.pages.other_site("/form")).await?;
    sign_in(rig, &hidden, &shop).await?;
    pause(WAIT_MS).await;
    Ok(())
}

/// Types into the form as a person does, because Chromium looks at what was typed.
async fn sign_in(rig: &Rig, tab: &Tab, form: &str) -> Outcome {
    tab.go(form).await?;
    for (field, text) in [
        ("name", "someone@example.com"),
        ("password", "a made-up one"),
    ] {
        tab.eval(&format!("document.querySelector('#{field}').focus()"))
            .await?;
        tab.send(None, "Input.insertText", json!({ "text": text }))
            .await?;
    }
    let typed = tab
        .eval("[...document.querySelectorAll('input')].map(field => field.value.length)")
        .await?;
    let from = tab.client.heard();
    tab.eval("document.querySelector('button').click()").await?;
    tab.loaded(from, LIMIT).await?;
    let title = tab.eval("document.title").await?;
    rig.check(
        "a form is filled in and sent",
        typed == json!([19, 13]) && title == "signed in",
        format!("{typed} {title}"),
    );
    Ok(())
}

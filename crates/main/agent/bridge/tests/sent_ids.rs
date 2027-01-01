//! The id of a session in each wording an agent prints it in, after a prompt that names another session in that same wording.
//! The terminal shows the prompt first, so a search that took its id would link the card to somebody else's conversation.
//!
//! The cases are those of `quoted-session-ids.test.ts` of the desktop app at `62d359c82`.

use kangentic_agent_bridge::agents_of_host;
use kangentic_agent_gemini::Machine as HostMachine;
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_lifecycle::agent_parser::AgentParser as _;
use kangentic_pty_lifecycle::lifecycle::quoted_session_ids::quoted_id_tokens;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{SessionIdScanner, scan_scrollback};

use crate::each_agent::Bench;

const QUOTED_UUID: &str = "019d60ac-b67c-7a22-bcbb-af55c8295c38";
const OWN_UUID: &str = "4231e6aa-5409-4749-9272-270e9aab079b";
const QUOTED_NATIVE: &str = "ses_4f1c2b7a9d30QuotedAbCdEf12";
const OWN_NATIVE: &str = "ses_77aa10bb93c1OwnZyXwVuTs98";
const QUOTED_ULID: &str = "01HV3K9Q2M4N6P8R0S2T4V6W8X";
const OWN_ULID: &str = "01JB7C5D3F1G9H7J5K3M1N9P7Q";
const QUOTED_THREAD: &str = "thr_quoted0123456789";
const OWN_THREAD: &str = "thr_own9876543210";

/// An agent, one of its wordings with `{}` for the id, the id a prompt names, and the agent's own.
const WORDINGS: [(&str, &str, &str, &str); 12] = [
    ("codex", "session id: {}", QUOTED_UUID, OWN_UUID),
    (
        "codex",
        "To continue this session, run: codex resume {}",
        QUOTED_UUID,
        OWN_UUID,
    ),
    ("codex", "codex resume {}", QUOTED_THREAD, OWN_THREAD),
    ("opencode", "session id: {}", QUOTED_NATIVE, OWN_NATIVE),
    ("opencode", "session: {}", QUOTED_UUID, OWN_UUID),
    (
        "kimi",
        "Session:   {}",
        "session_019d60ac-b67c-7a22-bcbb-af55c8295c38",
        "session_4231e6aa-5409-4749-9272-270e9aab079b",
    ),
    (
        "kimi",
        "To resume this session: kimi -r {}",
        QUOTED_ULID,
        OWN_ULID,
    ),
    (
        "antigravity",
        "agy --conversation={}",
        QUOTED_UUID,
        OWN_UUID,
    ),
    (
        "antigravity",
        r#"{"conversation_id": "{}"}"#,
        QUOTED_UUID,
        OWN_UUID,
    ),
    ("cursor", r#"{"session_id":"{}"}"#, QUOTED_UUID, OWN_UUID),
    ("gemini", "Session ID: {}", QUOTED_UUID, OWN_UUID),
    ("qwen", "qwen --resume '{}'", QUOTED_UUID, OWN_UUID),
];

/// The agents as the terminal host has them.
fn agents(bench: &Bench) -> impl Fn(&str) -> std::rc::Rc<dyn TerminalAgent> {
    let home = bench.computer.home().display().to_string();
    let of_host = agents_of_host(HostMachine::system(home));
    move |name| of_host(name).unwrap()
}

/// What the scan of a running terminal finds in each of these chunks.
fn scanned(agent: &dyn TerminalAgent, sent: &[String], chunks: &[&str]) -> Vec<Option<String>> {
    assert!(agent.prints_session_id());
    let mut scanner = SessionIdScanner::default();
    let scan =
        |chunk: &&str| scanner.scan_chunk(chunk, |text| agent.session_id_from_output(text), sent);
    chunks.iter().map(scan).collect()
}

#[test]
fn an_id_in_the_prompt_is_passed_over_in_each_wording_and_the_agents_own_is_found() {
    let bench = Bench::new();
    let agents = agents(&bench);
    for (name, wording, quoted, own) in WORDINGS {
        let agent = agents(name);
        let line = |id: &str| wording.replace("{}", id);
        let prompt = format!(
            "Fix the crash. The last run said {} before it died.",
            line(quoted)
        );
        let echo = format!("$ agent '{prompt}'\r\n");
        let says_own = format!("{}\r\n", line(own));
        let sent = quoted_id_tokens(&prompt, None);

        let unprotected = scanned(&*agent, &[], &[&echo]);
        assert_eq!(
            unprotected,
            [Some(quoted.to_owned())],
            "{name}, {wording}: without the list the echo is read"
        );
        let found = scanned(&*agent, &sent, &[&echo, "Working on it\r\n", &says_own]);
        assert_eq!(
            found,
            [None, None, Some(own.to_owned())],
            "{name}, {wording}"
        );
        for cut in 1..echo.len() {
            let (start, rest) = echo.split_at(cut);
            assert_eq!(
                scanned(&*agent, &sent, &[start, rest, &says_own]),
                [None, None, Some(own.to_owned())],
                "{name}, {wording}: cut at {cut}"
            );
        }

        // The look at a pause reads all of it at once, and asks the other half of the same adapter.
        let session = bench.session(name);
        let strategy = session.session_id().unwrap();
        let look = |text: &str, sent: &[String]| {
            scan_scrollback(text, |text| strategy.find_in_output(text), sent)
        };
        assert_eq!(look(&echo, &[]).as_deref(), Some(quoted), "{name}");
        assert_eq!(look(&echo, &sent), None, "{name}, {wording}");
        let whole = format!("{echo}Done.\r\n{says_own}");
        assert_eq!(look(&whole, &sent).as_deref(), Some(own), "{name}");
    }
}

/// An agent's screen does not show an id as it was sent: a line ends inside it, or the next cell is stuck to its end once
/// the move of the cursor is taken out.
#[test]
fn an_id_is_passed_over_as_a_screen_shows_it() {
    let bench = Bench::new();
    let agents = agents(&bench);
    let opencode = agents("opencode");
    let glued = |shown: &str| {
        format!("session id: {shown}\x1b[5;1HBuild\x1b[6;1Hsession id: {OWN_NATIVE}\r\n")
    };
    let own = [Some(OWN_NATIVE.to_owned())];
    let sent = quoted_id_tokens(QUOTED_NATIVE, None);
    let found = |sent: &[String], text: &str| scanned(&*opencode, sent, &[text]);

    let (first, second) = QUOTED_NATIVE.split_at(22);
    let wrapped = format!("session id: {first}\r\n{second} died\r\n");
    assert_eq!(found(&sent, &wrapped), [None]);
    for kept in [16, 19, 22, QUOTED_NATIVE.len()] {
        let screen = glued(&QUOTED_NATIVE[..kept]);
        assert_eq!(found(&sent, &screen), own, "{kept} characters are shown");
    }
    // With what is stuck to it, this one is as long as the whole id.
    let as_long = format!(
        "session id: {}\x1b[5;1HBuild\r\nsession id: {OWN_NATIVE}\r\n",
        &QUOTED_NATIVE[..25]
    );
    assert_eq!(found(&sent, &as_long), own);
    // A line break in a prompt is two characters in the command of some shells.
    for command in [
        format!("agent \"The last run was`n{QUOTED_NATIVE} before it died.\""),
        format!("agent $'The last run was\\n{QUOTED_NATIVE} before it died.'"),
    ] {
        let sent = quoted_id_tokens(&command, None);
        assert_eq!(found(&sent, &glued(QUOTED_NATIVE)), own, "{command}");
    }

    // Two sessions of the same moment open with the same characters, and are not the same.
    let sibling = format!("{}OwnZyXwVuTs987", &QUOTED_NATIVE[..16]);
    let screen = format!("session id: {sibling}\r\n");
    assert_eq!(found(&sent, &screen), [Some(sibling)]);

    // In Markdown the sign ahead of an id and its first letter look like a tab.
    let codex = agents("codex");
    let screen = format!("codex resume {QUOTED_THREAD}\r\n");
    let sent = quoted_id_tokens(&format!("Run `{QUOTED_THREAD}` again"), None);
    assert_eq!(scanned(&*codex, &sent, &[&screen]), [None]);
}

//! What a window on this computer joins. The windows themselves are in the tests of the entry.

use kangentic_core_link::{Claim, Role, TerminalOutput, claim};
use kangentic_run_guard::RunGuard;
use proptest::prelude::*;
use tempfile::TempDir;

use super::*;
use crate::core::windows::TerminalSnapshot;
use crate::spawn::testing::on_local_set;

/// A rig whose terminals windows can join. The claim and the folder live as long as the test.
fn shown_rig() -> (Rig, Claim, TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let claim = claim(&RunGuard::new(folder.path()).unwrap(), Role::Terminals).unwrap();
    let rig = rig_with(Setup {
        windows: Some(claim.terminals()),
        ..Setup::default()
    });
    (rig, claim, folder)
}

impl Rig {
    fn output(&self, session_id: &str) -> Arc<TerminalOutput> {
        let session = self.core.session(session_id).unwrap();
        Arc::clone(&session.shown.as_ref().unwrap().output)
    }

    async fn snapshot(&self) -> TerminalSnapshot {
        self.handle
            .snapshot("session-1", false, false)
            .await
            .unwrap()
    }
}

fn print_bytes(terminal: &FakeTerminal, bytes: &[u8]) {
    let output = terminal.output.borrow();
    output.as_ref().unwrap().try_send(bytes.to_vec()).unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_snapshot_names_the_first_byte_it_does_not_have() {
    on_local_set(async {
        let (rig, _claim, _folder) = shown_rig();
        let terminal = rig.spawn(json!({})).await;
        assert_eq!(rig.snapshot().await.place.unwrap().offset, 0);

        // Half of a character is in neither the scrollback nor the output yet.
        print_bytes(&terminal, b"caf\xc3");
        settle().await;
        let first = rig.snapshot().await;
        assert!(first.data.ends_with("caf"), "{:?}", first.data);
        assert_eq!(first.place.unwrap().offset, 3);

        print_bytes(&terminal, b"\xa9 noir");
        settle().await;
        let output = rig.output("session-1");
        assert_eq!(output.held(), (0, "caf\u{e9} noir".as_bytes().to_vec()));
        let second = rig.snapshot().await;
        assert!(second.data.ends_with("caf\u{e9} noir"), "{:?}", second.data);
        assert_eq!(second.place.unwrap().offset, 10);
        assert_eq!(
            second.place.unwrap().terminal,
            first.place.unwrap().terminal
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_window_gets_the_end_of_a_long_output_first_and_all_of_it_when_it_asks() {
    on_local_set(async {
        let (rig, _claim, _folder) = shown_rig();
        let terminal = rig.spawn(json!({})).await;
        for number in 0..3 {
            rig.feed(
                &terminal,
                &format!("{number}{}\r\n", "x".repeat(256 * 1024)),
            )
            .await;
        }
        let end = rig.snapshot().await;
        assert!(end.is_cut);
        assert!(end.data.len() < 513 * 1024, "{}", end.data.len());
        let whole = rig.handle.snapshot("session-1", false, true).await.unwrap();
        assert!(!whole.is_cut);
        assert!(whole.data.contains("0xx"), "{}", whole.data.len());
        assert!(whole.data.ends_with(&end.data[16..]));
        assert_eq!(whole.place, end.place, "both go on at the same byte");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_reset_reaches_the_windows_also_after_the_exit() {
    on_local_set(async {
        let (rig, _claim, _folder) = shown_rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "\x1b[?1049hstuck").await;
        rig.exit(&terminal, 0).await;
        let before = rig.output("session-1").held().1;
        let reset =
            json!({ "type": "resetTerminalModes", "sessionId": "session-1", "keepInputModes": false });
        rig.command(reset).await;
        let after = rig.output("session-1").held().1;
        let codes = String::from_utf8(after[before.len()..].to_vec()).unwrap();
        assert!(codes.starts_with("\x1b[?1049l"), "{codes:?}");
        assert!(rig.raw_scrollback("session-1").await.ends_with(&codes));
        assert_eq!(
            rig.snapshot().await.place.unwrap().offset,
            u64::try_from(after.len()).unwrap()
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_session_that_starts_again_has_a_terminal_of_its_own() {
    on_local_set(async {
        let (rig, _claim, _folder) = shown_rig();
        assert_eq!(
            rig.snapshot().await,
            TerminalSnapshot {
                data: String::new(),
                is_cut: false,
                place: None
            }
        );
        let first = rig.spawn(json!({})).await;
        rig.feed(&first, "one").await;
        let before = rig.snapshot().await.place.unwrap();
        rig.exit(&first, 0).await;
        let second = rig.spawn(json!({ "ptyId": 2 })).await;
        rig.feed(&second, "two").await;
        let after = rig.snapshot().await.place.unwrap();
        assert_ne!(after.terminal, before.terminal);
        assert_eq!(rig.output("session-1").held(), (0, b"two".to_vec()));

        rig.command(json!({ "type": "removeSession", "sessionId": "session-1" }))
            .await;
        assert_eq!(rig.snapshot().await.place, None);
    })
    .await;
}

/// The first screen of the agent takes the shell's lines away, in the windows as in the original's.
#[tokio::test(start_paused = true)]
async fn the_windows_drop_what_the_shell_printed_before_the_agent_began() {
    on_local_set(async {
        for (pieces, shown) in [
            (
                &["PS> claude\r\n", "more\x1b[2J\x1b[Hagent"][..],
                "PS> claude\r\nmore\x1b[2J\x1b[3J\x1b[Hagent",
            ),
            (
                &["\x1b[2J\x1b[HPS> claude", "\x1b[", "2J\x1b[Hagent"],
                "\x1b[2J\x1b[HPS> claude\x1b[2J\x1b[3J\x1b[Hagent",
            ),
            (
                &["\x1b[2J\x1b[HPS> \x1b[2Jagent", "\x1b[2Jagain"],
                "\x1b[2J\x1b[HPS> \x1b[2J\x1b[3Jagent\x1b[2Jagain",
            ),
        ] {
            let (rig, _claim, _folder) = shown_rig();
            let terminal = rig.spawn(json!({})).await;
            // The app reads along, and gets what the original sends its windows.
            rig.command(json!({ "type": "setTapped", "sessionIds": ["session-1"] }))
                .await;
            for piece in pieces {
                rig.feed(&terminal, piece).await;
            }
            flush().await;
            let output = rig.output("session-1").held().1;
            assert_eq!(String::from_utf8(output).unwrap(), shown);
            let taps = rig.of("tap");
            let sent: String = taps
                .iter()
                .map(|tap| tap["data"].as_str().unwrap())
                .collect();
            assert_eq!(sent, shown);
            let place = rig.snapshot().await.place.unwrap();
            assert_eq!(place.offset, u64::try_from(shown.len()).unwrap());
        }
    })
    .await;
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// However the output is cut, also in the middle of a character.
    #[test]
    fn a_snapshot_and_the_output_after_its_place_are_the_whole_output(
        characters in prop::collection::vec(prop::sample::select(vec!['a', '\u{e9}', '\u{20ac}', '\u{1f600}']), 1..30),
        cuts in prop::collection::vec(1_usize..6, 1..30),
    ) {
        let whole: String = characters.into_iter().collect();
        let test = on_local_set(async {
            let (rig, _claim, _folder) = shown_rig();
            let terminal = rig.spawn(json!({})).await;
            let mut printed = 0;
            let mut cuts = cuts.iter().cycle();
            while printed < whole.len() {
                let end = whole.len().min(printed + cuts.next().unwrap());
                print_bytes(&terminal, &whole.as_bytes()[printed..end]);
                settle().await;
                printed = end;
                let snapshot = rig.snapshot().await;
                let offset = usize::try_from(snapshot.place.unwrap().offset).unwrap();
                assert_eq!(offset, whole.floor_char_boundary(printed));
                assert!(snapshot.data.ends_with(&whole[..offset]), "{:?}", snapshot.data);
            }
            assert_eq!(rig.output("session-1").held(), (0, whole.clone().into_bytes()));
        });
        paused_runtime().block_on(test);
    }
}

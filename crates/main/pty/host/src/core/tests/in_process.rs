//! The client over the core inside the app.

use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPtyOptions, PtyArguments, PtyEvent,
};
use kangentic_pty_lifecycle::pty_handle::PtyHandle as _;
use kangentic_pty_lifecycle::session_host::{PtyExit, SessionHost as _, SpawnParams};
use kangentic_pty_lifecycle::session_row::Grid;

use super::*;
use crate::client::in_process::InProcessTransport;
use crate::client::programs::RawSpawnError;
use crate::client::transport::HostTransport;
use crate::client::{DescribeTimeout, PtyHostClient};
use crate::spawn::testing::on_local_set;

fn client() -> (Rig, Rc<PtyHostClient>, Arc<InProcessTransport>) {
    let mut started = None;
    let transport = InProcessTransport::new(|emit| {
        let rig = rig_with(Setup {
            also_emit: Some(emit),
            ..Setup::default()
        });
        let core = rig.handle.clone();
        started = Some(rig);
        Ok(core)
    });
    let transport = Arc::new(transport.unwrap());
    let describe: DescribeTimeout = Rc::new(|_| panic!("nothing times out inside the app"));
    let rig = started.unwrap();
    let clock = Arc::clone(&rig.clock) as Arc<dyn Clock>;
    let client = PtyHostClient::new(
        Arc::clone(&transport) as Arc<dyn HostTransport>,
        clock,
        describe,
    );
    (rig, client, transport)
}

fn raw_options() -> OffMainPtyOptions {
    OffMainPtyOptions {
        name: "xterm-256color".to_owned(),
        cols: 120,
        rows: 40,
        cwd: "/mock/scratch".to_owned(),
        env: IndexMap::default(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_starts_types_and_ends_through_the_transport() {
    on_local_set(async {
        let (rig, client, transport) = client();
        assert_eq!(transport.host_pid(), None);
        let started = client.start(SpawnParams {
            session_id: "session-1".to_owned(),
            project_id: "project-1".to_owned(),
            agent_name: None,
            transient: false,
            file: "bash".to_owned(),
            args: Vec::new(),
            cwd: "/mock/project".to_owned(),
            env: IndexMap::default(),
            grid: Grid {
                cols: 100,
                rows: 40,
            },
            carryover_from_session_id: None,
            agent_session_id_known: false,
            exit_sequence: Vec::new(),
            task_id: "task-1".to_owned(),
            host_id: None,
            quoted_session_ids: Vec::new(),
        });
        let pty = started.await.ok().unwrap();
        assert_eq!((pty.pid(), pty.columns()), (Some(ROOT_PID), 100));
        let terminal = rig.newest();
        pty.write("hello");
        rig.feed(&terminal, "what it printed").await;
        assert_eq!(terminal.written(), ["hello"]);
        // The windows are given the core itself.
        let windows = Arc::clone(&transport);
        let asked = tokio::task::spawn_blocking(move || windows.core().live_child_count());
        assert_eq!(asked.await.unwrap(), 1);
        // No host of its own can be lost, so no loss is counted and nothing is left over to end.
        let tapped = crate::protocol::HostCommand::SetTapped {
            session_ids: Vec::new(),
        };
        assert_eq!(transport.post_start(tapped), 0);
        transport.stop_lost_pty_tree(ROOT_PID);
        settle().await;
        assert_eq!(terminal.count("kill"), 0);

        let exits = Rc::<RefCell<Vec<PtyExit>>>::default();
        let kept = Rc::clone(&exits);
        let listener = Box::new(move |exit| kept.borrow_mut().push(exit));
        let _keep = client.on_pty_exit(pty.pty_id(), listener);
        // On another thread, as in the app: it waits for the core. All is written when it returns.
        let quitting = Arc::clone(&transport);
        let quit = tokio::task::spawn_blocking(move || quitting.shut_down(None));
        quit.await.unwrap();
        assert_eq!(rig.transcripts.text(), "what it printed");
        rig.exit(&terminal, 3).await;
        settle().await;
        let exit = PtyExit {
            exit_code: 3,
            signal: None,
        };
        assert_eq!(*exits.borrow(), [exit]);
        assert!(pty.has_exited());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_probe_reads_its_own_terminal_and_ends_it_once() {
    on_local_set(async {
        let (rig, client, _transport) = client();
        let arguments = PtyArguments::List(vec!["--safe-mode".to_owned()]);
        let opening = client
            .programs()
            .spawn_raw("claude", &arguments, &raw_options());
        let mut raw = opening.await.unwrap();
        assert_eq!(raw.handle.pid(), ROOT_PID);
        let terminal = rig.newest();
        for text in ["\u{276f} ", "Select model"] {
            rig.feed(&terminal, text).await;
            assert_eq!(
                raw.events.recv().await,
                Some(PtyEvent::Data(text.to_owned()))
            );
        }
        raw.handle.write("/model");
        raw.handle.kill();
        raw.handle.kill();
        settle().await;
        assert_eq!(terminal.written(), ["/model"]);
        assert_eq!(terminal.count("kill"), 1);
        rig.exit(&terminal, 0).await;
        let ended = PtyEvent::Exit {
            exit_code: 0,
            signal: None,
        };
        assert_eq!(raw.events.recv().await, Some(ended));
        assert_eq!(raw.events.recv().await, None);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_probe_that_does_not_start_has_the_error_of_the_core() {
    on_local_set(async {
        let (rig, client, _transport) = client();
        let error = RemoteError::new("File not found: agy").with_code("ENOENT");
        *rig.terminals.failure.borrow_mut() = Some(StartFailure::Refused(error));
        let arguments = PtyArguments::List(Vec::new());
        let failure = client
            .programs()
            .spawn_raw("agy", &arguments, &raw_options())
            .await;
        let Err(RawSpawnError::Refused(error)) = failure else {
            panic!("the core refused");
        };
        assert_eq!(error.message, "File not found: agy");
        assert!(error.has_code("ENOENT"));
    })
    .await;
}

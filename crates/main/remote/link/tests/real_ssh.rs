//! A real `ssh`, to a throwaway host. `PORT_TEST_SSH_HOST` names it, or it is `localhost`. A key has to let this
//! user in, because nobody is there to type a password.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use kangentic_remote_link::connection::StreamEvent;
use kangentic_remote_link::link::ssh_connection::open_ssh_stream;
use kangentic_remote_link::link::ssh_run::{
    SshInput, SshRunOptions, SshTarget, create_ssh_runner, posix_shell_command,
};
use kangentic_remote_link::process::ProgramEnv;
use kangentic_remote_link::system_programs::SystemPrograms;

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_real_ssh_runs_a_command_and_carries_a_stream() {
    let host = std::env::var("PORT_TEST_SSH_HOST").unwrap_or_else(|_| "localhost".to_owned());
    let target = SshTarget {
        ssh_path: "ssh".to_owned(),
        args: ["-T", "-o", "BatchMode=yes", &host]
            .map(str::to_owned)
            .to_vec(),
    };
    let env: ProgramEnv = Arc::new(|| std::env::vars().collect());
    // Every program here ends by itself once its input does, so none has to be stopped.
    let programs = Arc::new(SystemPrograms::new(Arc::new(|_tree, _mode| {})));

    let run = create_ssh_runner(target.clone(), Arc::clone(&env), programs.clone());
    let script = posix_shell_command("cat; echo said >&2; exit 3").unwrap();
    let options = SshRunOptions {
        stdin: SshInput::Text("typed".to_owned()),
        timeout: None,
    };
    let result = run(script, options).await.unwrap();
    assert_eq!((result.code, result.stdout.as_str()), (Some(3), "typed"));
    assert!(result.stderr.contains("said"));

    // Every byte value, so a shell or a terminal in between that changes one is seen.
    let sent: Bytes = (0..=255).cycle().take(300_000).collect::<Vec<u8>>().into();
    let mut stream = open_ssh_stream(&*programs, &target, "cat", &env);
    stream.output.write(sent.clone());
    let mut back = Vec::new();
    while back.len() < sent.len() {
        match stream.input.recv().await {
            Some(StreamEvent::Data(bytes)) => back.extend_from_slice(&bytes),
            other => panic!("the stream ended after {} bytes: {other:?}", back.len()),
        }
    }
    assert!(back == sent);
    assert_eq!(stream.output.queued_bytes(), 0);
    stream.output.end(Duration::from_secs(5));
    assert_eq!(stream.input.recv().await, Some(StreamEvent::Ended));
}

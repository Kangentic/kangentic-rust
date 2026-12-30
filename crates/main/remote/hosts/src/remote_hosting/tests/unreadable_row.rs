use super::*;

#[test]
fn a_host_whose_row_cannot_be_read_is_not_tried_again_and_that_is_reported() {
    run_in_order(async {
        let mut run = Run::new(Setting::default(), &Default::default(), Platform::Linux);
        let refused = json!({
            "fails": { "message": "ssh: connect to host lab port 22: Connection refused" },
        });
        let answer = Answer {
            value: Some(refused),
            throws: None,
            code: None,
        };
        run.world.answers.queue("install", answer, true);
        for step in [
            HostingStep::ConnectAll,
            HostingStep::RowsFail {
                message: "database is locked".to_owned(),
            },
            HostingStep::Advance { ms: 120_000 },
        ] {
            run.step(Step { host: None, step }).await;
        }
        let calls = lock(&run.world.calls).clone();
        let installs = calls.iter().filter(|call| call[1] == "install");
        assert_eq!(installs.count(), 1, "{calls:?}");
        let is_told = calls
            .iter()
            .any(|call| call[1] == "report" && call[3]["tags"]["stage"] == "connect_retry");
        assert!(is_told, "{calls:?}");
    });
}

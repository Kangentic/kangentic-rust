//! What a window hears of the pushes of the core.

use kangentic_app_link::messages::AppPushes;
use kangentic_core_link::{Role, Services, Update, Window, claim};
use kangentic_run_guard::RunGuard;
use kangentic_window::pushes::Pushes;
use serde_json::Value;

/// What a window hears of `work`, which sends `count` pushes: each channel with its values. The window is only a
/// connection, in a temp folder.
pub async fn heard(pushes: &Pushes, count: usize, work: impl FnOnce()) -> Vec<(String, Value)> {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let mut services = Services::new();
    services.share(pushes.state()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    tokio::spawn(claim.serve(services, std::future::pending()));
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let mut follower = window.follow::<AppPushes>().await.unwrap();
    follower.next().await.unwrap();
    work();
    let mut heard = Vec::new();
    for _ in 0..count {
        let Update::Change { change, .. } = follower.next().await.unwrap() else {
            panic!("nothing was missed");
        };
        heard.push((change.channel, change.params));
    }
    heard
}

//! What a page asks of the program. What is expected is what `index.ts` and `updater.ts` do in a test, where a restart is
//! skipped and nothing looks for news.

use kangentic_artifact_viewer::bridge::messages::{
    announcements, crash_notice, gpu_health, language, updater,
};
use kangentic_shared_types::UpdatePhase;

use super::*;

fn saved(desktop: &Desktop, name: &str) -> Value {
    let text = std::fs::read(desktop.guard.data_dir().join(name)).unwrap();
    serde_json::from_slice(&text).unwrap()
}

#[tokio::test]
async fn the_program_saves_what_needs_a_restart_and_writes_down_its_run() {
    let desktop = start();
    let status = desktop.send::<updater::GetStatus>(json!({})).await.unwrap();
    assert_eq!((status.phase, status.supported), (UpdatePhase::Idle, false));
    // Without an update there is nothing to do, and no page hears an error.
    for reason in ["manual", "network"] {
        let asked = json!({ "reason": reason });
        desktop.send::<updater::CheckForUpdate>(asked).await.unwrap();
    }
    desktop.send::<updater::InstallUpdate>(json!({})).await.unwrap();
    desktop.send::<updater::CancelInstall>(json!({})).await.unwrap();
    let news = desktop
        .send::<announcements::GetHistory>(json!({}))
        .await
        .unwrap();
    assert!(news.is_empty());

    let notice = desktop.send::<crash_notice::Take>(json!({})).await.unwrap();
    assert!(notice.is_none());
    let off = json!({ "enabled": false });
    desktop
        .send::<gpu_health::SetAccelerationAndRestart>(off)
        .await
        .unwrap();
    desktop
        .send::<language::SetLanguageAndRestart>(json!({ "locale": "de" }))
        .await
        .unwrap();
    let info = desktop.send::<language::GetInfo>(json!({})).await.unwrap();
    // The language of this run stays.
    assert_eq!(json!(info)["locale"], "en");

    let settings = saved(&desktop, "config.json");
    assert_eq!(settings["graphicsAccelerationEnabled"], false);
    assert_eq!(settings["graphicsAccelerationOffBy"], "user");
    assert_eq!(settings["displayLanguage"], "de");
    // A first start has no news of its own version.
    assert_eq!(settings["lastWhatsNewShownVersion"], env!("CARGO_PKG_VERSION"));

    assert_eq!(saved(&desktop, "analytics-run.json")["exit"], Value::Null);
    desktop.desk.finish().await;
    assert_eq!(saved(&desktop, "analytics-run.json")["exit"], "clean");
}

//! What the next start of the app finds. `restart` plays both halves, each in a program of its own, because a browser
//! ends with the window it draws.

use std::error::Error;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{ProfileName, Rect};

use crate::rig::{LIMIT, Outcome, Rig, Tab};

pub const HALVES: [&str; 2] = ["restart-first", "restart-second"];

const PLACE: Rect = Rect::new(60, 60, 400, 300);
const KEPT: &str = "kng-kept";
const DELETED: &str = "kng-deleted";
const AGAIN: &str = "kng-again";
const LAST: &str = "kng-last";

/// Plays both halves on `folder`, and says how many failed.
pub fn start_this_check_again(folder: &Path) -> Result<i32, Box<dyn Error + Send + Sync>> {
    let mut failed = 0;
    for half in HALVES {
        let played = std::process::Command::new(std::env::current_exe()?)
            .arg(half)
            .arg(folder)
            .status()?;
        failed += i32::from(!played.success());
        wait_for_the_browser_to_let_go(folder);
    }
    Ok(failed)
}

/// The browser holds its files for a moment after its last page closed. A folder that cannot be moved then waits for the
/// start after the next, which is right in the app and not what this check looks at.
fn wait_for_the_browser_to_let_go(folder: &Path) {
    let (profiles, away) = (folder.join("app/EBWebView"), folder.join("app/let-go"));
    let until = Instant::now() + LIMIT;
    while std::fs::rename(&profiles, &away).is_err() && Instant::now() < until {
        thread::sleep(Duration::from_millis(100));
    }
    while away.exists() && std::fs::rename(&away, &profiles).is_err() && Instant::now() < until {
        thread::sleep(Duration::from_millis(100));
    }
}

async fn cookies_in(rig: &Rig, jar: &str) -> Outcome<String> {
    let tab = rig.open(jar, PLACE, "/cookies").await?;
    let cookies = tab.eval("document.body.textContent").await?;
    tab.pane.close().await?;
    Ok(cookies.as_str().unwrap_or_default().to_owned())
}

fn is_saved(rig: &Rig, jar: &str) -> Outcome<bool> {
    let profile = ProfileName::from_jar(jar)?;
    Ok(rig
        .panes
        .saved_profiles()?
        .iter()
        .any(|saved| saved.name == profile))
}

/// The folders of profiles that the browser has now, whatever the panes say of them.
fn has_folder(rig: &Rig, jar: &str) -> Outcome<bool> {
    let profile = ProfileName::from_jar(jar)?;
    let folders = std::fs::read_dir(rig.folder.join("app/EBWebView"))?;
    let mut names = folders.filter_map(|folder| folder.ok()?.file_name().into_string().ok());
    Ok(names.any(|name| ProfileName::from_folder(&name).as_ref() == Some(&profile)))
}

pub async fn first(rig: &Rig) -> Outcome {
    for jar in [KEPT, DELETED, AGAIN] {
        let tab: Tab = rig.open(jar, PLACE, "/sign-in").await?;
        tab.pane.close().await?;
    }
    for jar in [DELETED, AGAIN] {
        rig.panes
            .delete_profile(&ProfileName::from_jar(jar)?)
            .await?;
    }
    rig.check(
        "a deleted profile has a folder and is not named",
        has_folder(rig, DELETED)? && !is_saved(rig, DELETED)? && is_saved(rig, KEPT)?,
        "",
    );
    let again = rig.open(AGAIN, PLACE, "/sign-in").await?;
    rig.check("one that is made again is named", is_saved(rig, AGAIN)?, "");
    again.pane.close().await?;
    // The program ends right after this one.
    rig.open(LAST, PLACE, "/sign-in").await?;
    Ok(())
}

pub async fn second(rig: &Rig) -> Outcome {
    rig.check(
        "the next start has moved the folder away, and no other",
        !has_folder(rig, DELETED)? && has_folder(rig, KEPT)? && has_folder(rig, AGAIN)?,
        "",
    );
    let aside = rig.folder.join("app/deleted-profiles");
    let was_there = aside.exists();
    rig.browser
        .as_ref()
        .ok_or("this check is for the app's own browser")?
        .remove_deleted_profiles()?;
    rig.check("and then deletes it", was_there && !aside.exists(), "");
    let (kept, again, last) = (
        cookies_in(rig, KEPT).await?,
        cookies_in(rig, AGAIN).await?,
        cookies_in(rig, LAST).await?,
    );
    rig.check(
        "a cookie is there after a restart, in a profile that was made again too",
        kept == "login=secret" && again == "login=secret",
        format!("{kept:?} {again:?}"),
    );
    rig.check(
        "and so is one from right before the end",
        last == "login=secret",
        format!("{last:?}"),
    );
    let deleted = cookies_in(rig, DELETED).await?;
    rig.check(
        "a deleted one opens with nothing in it",
        deleted.is_empty(),
        &deleted,
    );
    Ok(())
}

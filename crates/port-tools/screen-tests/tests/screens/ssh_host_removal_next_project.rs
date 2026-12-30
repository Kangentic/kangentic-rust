//! An SSH host is removed while its project is the open one.
//!
//! The project opened last of those that are left opens in its place. A project has a theme of its own, so on the way there no frame
//! may show the theme of the app without a project. With no project left, the settings have only the tabs that need none.
use serde_json::{Value, json};

use crate::app::{
    create_project, dismiss_onboarding_checklist, launch_page, open_settings, run_id, settle_frames,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "opens the next project, with its own theme, and never paints the app-wide default on the way",
        next_project_opens,
    ),
    (
        "goes to the empty state when no project is left, and the panel does not keep pointing at the removed one",
        no_project_left,
    ),
]);

/// The theme that the page shows. The usual one, `dark`, is no class at all.
#[track_caller]
fn applied_theme(page: &Page) -> String {
    page.read(
        "() => {
          const name = [...document.documentElement.classList].find((name) => name.startsWith('theme-'));
          return name ? name.slice('theme-'.length) : 'dark';
        }",
        Value::Null,
    )
}

#[track_caller]
fn pick_theme(page: &Page, theme: &str) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", "Theme")).click();
    page.get_by_test_id(&format!("theme-tile-{theme}")).click();
    poll(|| applied_theme(page)).to_be(theme);
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

#[track_caller]
fn add_host(page: &Page) {
    page.evaluate(
        "async () => {
          await window.electronAPI.ssh.addHost({
            name: 'Build server', destination: 'dev@host.example.test',
            signIn: { method: 'config' }, expectedFingerprint: 'SHA256:x',
          });
        }",
    );
    let hosts = || -> usize {
        page.read(
            "async () => (await window.electronAPI.ssh.listHosts()).length",
            Value::Null,
        )
    };
    poll(hosts).until(|count| *count > 0);
}

/// `opener` is the button that adds a project, which is another one while there is none.
#[track_caller]
fn add_remote_project(page: &Page, opener: &str, folder: &str) {
    page.get_by_test_id(opener).click();
    page.get_by_test_id("add-project-host").click();
    let form = page.get_by_test_id("add-remote-project");
    form.get_by_test_id("add-remote-project-folder")
        .fill(folder);
    form.get_by_test_id("add-remote-project-submit").click();
    expect(&form).to_have_count(0);
}

#[track_caller]
fn remove_host_in_settings(page: &Page) {
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-tab-ssh").click();
    page.get_by_test_id("ssh-host-remove").click();
    page.locator(r#"h3:has-text("Remove host")"#)
        .locator(r#"xpath=ancestor::*[contains(@class, "z-[60]")][1]"#)
        .get_by_role(&Role::exactly("button", "Remove"))
        .click();
    expect(&page.get_by_test_id("ssh-host-row")).to_have_count(0);
}

fn next_project_opens() {
    let page = launch_page();
    let local = format!("Local {}", run_id());
    create_project(&page, &local);
    pick_theme(&page, "mint");
    add_host(&page);
    let folder = format!("/srv/theme-{}", run_id());
    add_remote_project(&page, "sidebar-new-project-button", &folder);
    pick_theme(&page, "moon");

    // The store changes the class in one go, so only a frame that is really drawn can have the wrong one. Hence frames, and no
    // observer of changes.
    page.evaluate(
        "() => {
          window.__frames = [];
          window.__sampling = true;
          const sample = () => {
            if (!window.__sampling) return;
            window.__frames.push(document.documentElement.className);
            requestAnimationFrame(sample);
          };
          requestAnimationFrame(sample);
        }",
    );

    remove_host_in_settings(&page);
    poll(|| applied_theme(&page)).to_be("mint");
    // Some more frames, so that a late step back to the usual theme is seen too.
    settle_frames(&page, 11);

    let current =
        page.evaluate("async () => (await window.electronAPI.projects.getCurrent())?.name ?? null");
    assert_eq!(current, json!(local));
    // The tabs of a project are those of the next one now.
    expect(&page.get_by_test_id("settings-tab-theme")).to_be_visible();

    let mut frames: Vec<String> = page.read(
        "() => { window.__sampling = false; return window.__frames; }",
        Value::Null,
    );
    assert!(frames.len() > 5, "only {} frames", frames.len());
    frames.retain(|classes| !classes.contains("theme-moon") && !classes.contains("theme-mint"));
    assert!(
        frames.is_empty(),
        "frames without the theme of a project: {frames:?}"
    );
}

fn no_project_left() {
    let page = launch_page();
    add_host(&page);
    let folder = format!("/srv/only-{}", run_id());
    add_remote_project(&page, "welcome-open-project", &folder);
    dismiss_onboarding_checklist(&page);

    // The list of projects is there before the answer which one is open, as it can be with the real core.
    page.evaluate(
        "() => {
          const projects = window.electronAPI.projects;
          const getCurrent = projects.getCurrent.bind(projects);
          projects.getCurrent = async () => {
            await new Promise((resolve) => setTimeout(resolve, 400));
            const current = await getCurrent();
            window.__currentReloadLanded = true;
            return current;
          };
        }",
    );

    remove_host_in_settings(&page);
    expect(&page.get_by_test_id("settings-tab-ssh")).to_be_visible();
    let project_tab = page.get_by_test_id("settings-tab-theme");
    expect(&project_tab).to_have_count(0);
    page.wait_for_function(
        "() => window.__currentReloadLanded === true",
        Value::Null,
        15_000,
    );
    settle_frames(&page, 2);
    expect(&project_tab).to_have_count(0);
}

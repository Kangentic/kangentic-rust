//! Tasks, windows and notices, as many tests need them.
use serde::Serialize;

use crate::locator::{Find, Locator};
use crate::page::Page;

/// Makes a task in To Do the way a user does. That is the only column with the button.
#[track_caller]
pub fn create_task(page: &Page, title: &str, description: &str) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    // The window of a task has a title field too, and no backdrop over the whole page.
    let dialog = page.locator(".fixed.inset-0");
    dialog
        .locator(r#"input[placeholder="Task title"]"#)
        .fill(title);
    if !description.is_empty() {
        dialog.locator("textarea").first().fill(description);
    }
    // The tools of developers have buttons with these words, which submit nothing.
    dialog
        .locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    dialog.wait_hidden(3_000);
}

/// Opens a second task window over the first, which covers the cards. This is what a click on a card ends in.
#[track_caller]
pub fn open_also(page: &Page, task: &str) {
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setDetailTaskId(id); }",
        task,
    );
}

/// A window that closes first plays its animation. This waits until it is over.
#[track_caller]
pub fn let_any_close_finish(page: &Page) {
    page.evaluate(
        "async () => {
          const finite = document.getAnimations()
            .filter((animation) => animation.effect?.getTiming().iterations !== Infinity);
          await Promise.allSettled(finite.map((animation) => animation.finished));
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        }",
    );
}

/// Opens the window of a task on what it shows, and not on its form. A task in To Do always opens its form, so this one goes to Planning
/// first. No agent starts there, because the stand-in for the core moves it.
#[track_caller]
pub fn move_to_planning_and_open(page: &Page, task: &str) {
    page.evaluate_with(
        "async (id) => {
          const { board, session } = window.__zustandStores;
          const lanes = await window.electronAPI.swimlanes.list();
          const planning = lanes.find((lane) => lane.name === 'Planning');
          await window.electronAPI.tasks.move({ taskId: id, targetSwimlaneId: planning.id, targetPosition: 0 });
          await board.getState().loadBoard();
          session.getState().setDetailTaskId(id);
        }",
        task,
    );
}

/// What a click beside the windows does: `off`, `single`, `focused` or `all`.
#[track_caller]
pub fn set_light_dismiss(page: &Page, policy: &str) {
    page.evaluate_with(
        "(policy) => { window.__zustandStores.config.getState().updateConfig({ windowLightDismiss: policy }); }",
        policy,
    );
}

/// How many windows the settings hold for a project. The layout is saved a moment after it changed, so this shows that it was.
#[must_use]
#[track_caller]
pub fn saved_window_count(page: &Page, project: &str) -> usize {
    page.read(
        "(id) => window.__zustandStores.config.getState().config.workspaceByProject?.[id]?.windows?.length ?? 0",
        project,
    )
}

/// The notices with these words on the screen now, or all of them for an empty text.
///
/// It is the only right way to say that none came. `to_have_count(0)` looks again for five seconds, and a notice goes by itself
/// in that time, so a wrong one would pass. Look for something that shows the step has run first.
#[must_use]
#[track_caller]
pub fn toast_count_right_now(page: &Page, words: &str) -> usize {
    let toasts = page.get_by_test_id("toast");
    if words.is_empty() {
        toasts.count()
    } else {
        toasts.having_text(words).count()
    }
}

/// Asks an element for its menu. A right click by the mouse lands on whatever lies on top, such as an open task window.
#[track_caller]
pub fn open_context_menu_on(target: &Locator) {
    target.evaluate(
        "(element) => {
          const box = element.getBoundingClientRect();
          element.dispatchEvent(new MouseEvent('contextmenu', {
            bubbles: true, cancelable: true, button: 2, clientX: box.left + 4, clientY: box.top + 4,
          }));
        }",
    );
}

/// Waits until the page has the sessions of the core. Their answer decides which tasks wait for an agent, so what a test writes
/// into the store before it is gone again.
#[track_caller]
pub fn wait_for_sessions(page: &Page) {
    page.wait_for_function(
        "() => window.__zustandStores?.session?.getState().sessionsHydrated === true",
        (),
        15_000,
    );
}

/// A sign-in of the mock, on a host that no test pastes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnrelatedSignIn {
    /// The variable of the page that the mock reads, and its key for the hosts.
    pub preset_name: &'static str,
    pub hosts_key: &'static str,
    pub host: &'static str,
    pub sign_in: serde_json::Value,
}

/// Puts that sign-in there when the test has none of its own. Without one, a provider with a sign-in for each host opens Connect at
/// once, and a test never sees the step for the link.
#[track_caller]
pub fn seed_unrelated_sign_in(page: &Page, seed: &UnrelatedSignIn) {
    page.evaluate_with(
        "({ presetName, hostsKey, host, signIn }) => {
          const preset = window[presetName] ?? {};
          if (Object.keys(preset[hostsKey] ?? {}).length === 0) {
            window[presetName] = { ...preset, [hostsKey]: { [host]: signIn } };
          }
        }",
        seed,
    );
}

/// Pastes a picture of one pixel into a description.
#[track_caller]
pub fn paste_picture(text: &Locator) {
    text.evaluate(
        "(field) => {
          const base64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
          const bytes = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([bytes], 'shot.png', { type: 'image/png' }));
          field.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }",
    );
}

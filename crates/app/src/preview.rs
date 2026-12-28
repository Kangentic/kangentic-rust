//! A preview: the app of this checkout with live updates, on data of its own that goes when it ends. It has the promises,
//! the files and the exit codes of `scripts/worktree-preview.js` and `scripts/dev.js`, so the app that the owner uses
//! every day stops a preview of either kind when its task ends, and drives it with the same tools.
//!
//! Four programs work together, each of them this one:
//!
//! - The launcher (`launcher.rs`) starts a preview and returns. `--stop`, `--wait`, `--status`
//!   and `--restart` are launchers too.
//! - The supervisor (`supervisor.rs`) runs until the preview ends. It serves the page (`front.rs`), has its builder, the
//!   styles and the window as its children, knows whether the last save is on the screen (`updates.rs`), and takes the data
//!   away.
//! - The sweeper deletes the data once the preview has ended, because that takes a minute on a busy computer, and the app
//!   of the task waits seconds.
//! - The window and its core are those of the app. The window hears the supervisor through its input (`window.rs`).
//!
//! The supervisor and the window run from copies, so cargo can build this program while a preview is open. All that the window
//! starts is in one job of the preview (`together.rs`), and which agents start in it is `agents.rs`.

mod agents;
mod ask;
mod children;
mod core_updates;
mod data;
mod files;
mod front;
mod kept_page;
mod kept_program;
mod launcher;
mod options;
mod page_builder;
mod parts;
mod saves;
mod shelf;
mod state;
mod stop;
mod supervisor;
mod together;
mod updates;
mod wait;
mod window;

use std::process::ExitCode;

pub use self::agents::{PreviewAgents, mock_agent};
pub use self::data::{SWEEPER, TRASH};
pub use self::files::{is_alive, shared_folder, turn_to_start_if_free};
pub use self::kept_page::{Kept as KeptPages, is_code};
pub use self::launcher::SUPERVISOR;
pub use self::options::{
    Asked, NO_ACTIVITY_HOLD, PreviewWindow, REAL_AGENTS, is_launch_argument, port_of,
};
pub use self::together::wait_until_inside;
pub use self::window::{
    EPHEMERAL_ARGUMENT, OfTheCore, WINDOW, hear_the_supervisor, show_minimized,
};

use crate::error::AppError;
use crate::place::{Place, checkout_around};

pub fn run(asked: Asked) -> Result<ExitCode, AppError> {
    let place = Place::of_checkout()?;
    match asked {
        Asked::Open(open) => launcher::open(&place, &open),
        Asked::Stop { port } => stop::stop(&worktree(&place)?, port),
        Asked::Wait { port } => wait::wait_for_the_end(&worktree(&place)?, port),
        Asked::Question(question) => ask::ask(&worktree(&place)?, question),
    }
}

/// Says why the page of this preview is not the one of the last save yet, for the tools that look at it. A preview is known by
/// the file through which its app asks for a restart.
#[cfg(feature = "devtools")]
pub fn page_behind(
    restart_file: Option<&str>,
) -> impl Fn() -> Option<String> + Send + Sync + use<> {
    let state = restart_file.and_then(files::state_beside);
    move || {
        let report = state::Report::read(state.as_deref()?)?;
        report.is_page_behind.then(|| {
            let how_far = match report.state {
                state::State::Building { what, since } => {
                    format!("The preview builds {what}, since {since}.")
                }
                state::State::Failed { what, .. } => {
                    format!("The preview could not build {what}, and shows an earlier page.")
                }
                _ => "The preview builds its page.".to_owned(),
            };
            format!("{how_far} Wait with: {} --status --wait", launcher::COMMAND)
        })
    }
}

/// The supervisor, which the launcher starts.
pub fn supervise(port: u16, fresh: bool, agents: PreviewAgents) -> Result<ExitCode, AppError> {
    supervisor::run(&Place::of_checkout()?, port, fresh, agents)
}

/// Deletes what every preview moved aside.
pub fn sweep() -> Result<ExitCode, AppError> {
    data::sweep(&Place::of_checkout()?.preview_data_dir());
    Ok(ExitCode::SUCCESS)
}

/// The checkout of this program. A watcher runs from a copy, and is started in the worktree, as the original's is.
fn worktree(place: &Place) -> Result<std::path::PathBuf, AppError> {
    if let Some(checkout) = &place.checkout {
        return Ok(checkout.clone());
    }
    let here = std::env::current_dir().map_err(AppError::io("cannot tell where this runs"))?;
    checkout_around(&here.join("here")).ok_or(AppError::NoCheckout)
}

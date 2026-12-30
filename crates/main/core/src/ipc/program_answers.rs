//! What a page asks of the program: updates, announcements, the graphics card, a crash, the language and a restart. In
//! the original `index.ts`, `updater.ts` and `announcements.ts` answer these beside what they do.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::{
    announcements, app, crash_notice, gpu_health, language, updater,
};
use kangentic_ipc_handlers::register_all::messages::{Answering, Answers};
use kangentic_ipc_helpers::app::Failure;
use kangentic_startup::updater::CheckReason;
use serde_json::json;

use crate::dev::IS_DEV;
use crate::startup::app_program::AppProgram;
use crate::startup::news::News;
use crate::thread::Registry;
use crate::window_messages::OpenNamed;

fn now<Answer: 'static>(answer: Answer) -> Answering<Answer> {
    Box::pin(std::future::ready(Ok(answer)))
}

/// Answers once the start of the program is over, as every window of the original opens after it.
fn once_started<Answer: 'static>(
    program: &Rc<AppProgram>,
    answer: impl AsyncFnOnce(Rc<AppProgram>) -> Result<Answer, Failure> + 'static,
) -> Answering<Answer> {
    let program = Rc::clone(program);
    Box::pin(async move {
        program.started().await;
        answer(program).await
    })
}

pub fn answer(to: &mut Registry, program: &Rc<AppProgram>, news: &Rc<News>) {
    of_news(to, news);
    let asked = Rc::clone(program);
    to.answer(move |page, _: gpu_health::ReadStatus| {
        once_started(&asked, async move |program| {
            program.look_at_graphics().await;
            Ok(program.program.gpu_status(page.id).await)
        })
    });
    let asked = Rc::clone(program);
    to.answer(move |_, change: gpu_health::SetAccelerationAndRestart| {
        once_started(&asked, async move |program| {
            let enabled = json!(change.enabled);
            Ok(program.program.set_acceleration_and_restart(&enabled)?)
        })
    });
    let asked = Rc::clone(program);
    to.answer(move |page, _: crash_notice::Take| {
        once_started(&asked, async move |program| {
            Ok(program.program.take_crash_notice(page.id))
        })
    });
    let asked = Rc::clone(program);
    to.answer(move |_, _: language::GetInfo| {
        once_started(&asked, async |program| {
            program.look_at_languages().await;
            Ok(program.program.language_info())
        })
    });
    let asked = Rc::clone(program);
    to.answer(move |_, change: language::SetLanguageAndRestart| {
        once_started(&asked, async move |program| {
            let locale = json!(change.locale);
            Ok(program.program.set_language_and_restart(Some(&locale))?)
        })
    });
    // It does not wait for the start of the program, so that the first page shows this project.
    let asked = Rc::clone(program);
    to.answer(move |_, named: OpenNamed| Box::pin(asked.open_named(named.path)));
    // Only a build for developers has a button for it, and only there the original answers it.
    if IS_DEV {
        let asked = Rc::clone(program);
        to.answer(move |_, _: app::Restart| {
            once_started(&asked, async |program| Ok(program.program.restart()?))
        });
    }
}

fn of_news(to: &mut Registry, news: &Rc<News>) {
    let asked = Rc::clone(news);
    to.answer(move |_, _: updater::GetStatus| now(asked.updater.status()));
    let asked = Rc::clone(news);
    to.answer(move |_, check: updater::CheckForUpdate| {
        let checked = asked
            .updater
            .request_check(CheckReason::from_page(&json!(check.reason)));
        Box::pin(async move {
            checked.await;
            Ok(())
        })
    });
    let asked = Rc::clone(news);
    to.answer(move |_, _: updater::InstallUpdate| {
        asked.updater.request_restart();
        now(())
    });
    let asked = Rc::clone(news);
    to.answer(move |_, _: updater::CancelInstall| {
        asked.updater.cancel_restart();
        now(())
    });
    let asked = Rc::clone(news);
    to.answer(move |_, _: updater::GetReleaseHistory| {
        let history = asked.updater.release_history();
        Box::pin(async move { Ok(history.await) })
    });
    let asked = Rc::clone(news);
    to.answer(move |_, _: announcements::GetHistory| now(asked.announcements.history()));
    let asked = Rc::clone(news);
    to.answer(move |_, read: announcements::MarkRead| {
        asked.announcements.mark_read(&read.announcement_id);
        now(())
    });
}

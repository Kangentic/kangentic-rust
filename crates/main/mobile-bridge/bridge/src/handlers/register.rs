//! Gives each verb its handler.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use kangentic_mobile_bridge_relay::push::registration_store::PushRegistrationStore;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use serde_json::Value;

use super::answer_permission_prompt::answer_permission_prompt;
use super::board_tool::board_tool;
use super::board_tool_allowlist::BoardToolAccess;
use super::command_terminal::command_terminal;
use super::interactive_terminal::interactive_terminal;
use super::move_task::move_task;
use super::pause_session::pause_session;
use super::pull_request_checks::SharedChecks;
use super::read_board::{BoardFeeds, read_board};
use super::read_diff::read_diff;
use super::read_stream::read_stream;
use super::register_push::register_push;
use super::send_user_message::send_user_message;
use super::start_session::start_session;
use super::upload_attachment::upload_attachment;
use crate::app::PhoneApp;
use crate::capability_router::{CapabilityRouter, Handling};
use crate::queue_place_feed::QueuePlaceFeed;
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::spawn_progress_feed::SpawnProgressFeed;

/// By a phone: what it follows.
pub type SubscriptionsOf = Rc<dyn Fn(&str) -> Rc<SubscriptionRegistry>>;

/// What the handlers use beside the app.
pub struct HandlerParts {
    pub app: PhoneApp,
    pub registrations: Arc<PushRegistrationStore>,
    pub spawn_progress: Rc<SpawnProgressFeed>,
    pub queue_places: Rc<QueuePlaceFeed>,
    /// What a phone is subscribed to, by its id.
    pub subscriptions_of: SubscriptionsOf,
}

type Handle = fn(PhoneApp, String, Value) -> Handling;

/// The verbs that need no more than the app, the phone's id and what it sent.
const PLAIN_VERBS: [(CapabilityVerb, Handle); 7] = [
    (CapabilityVerb::MoveTask, |app, _, payload| {
        async move { move_task(&app, &payload).await }.boxed_local()
    }),
    (CapabilityVerb::StartSession, |app, _, payload| {
        async move { start_session(&app, &payload).await }.boxed_local()
    }),
    (CapabilityVerb::PauseSession, |app, _, payload| {
        async move { pause_session(&app, &payload).await }.boxed_local()
    }),
    (CapabilityVerb::BoardToolRead, |app, device_id, payload| {
        async move { board_tool(&app, &device_id, BoardToolAccess::Read, &payload).await }
            .boxed_local()
    }),
    (CapabilityVerb::BoardToolWrite, |app, device_id, payload| {
        async move { board_tool(&app, &device_id, BoardToolAccess::Mutate, &payload).await }
            .boxed_local()
    }),
    (CapabilityVerb::CommandTerminal, |app, _, payload| {
        async move { command_terminal(&app, &payload).await }.boxed_local()
    }),
    (
        CapabilityVerb::UploadAttachment,
        |app, device_id, payload| {
            async move { upload_attachment(&app, &device_id, &payload).await }.boxed_local()
        },
    ),
];

/// `registerCapabilityHandlers`
pub fn register_capability_handlers(router: &CapabilityRouter, parts: HandlerParts) {
    let HandlerParts {
        app,
        registrations,
        spawn_progress,
        queue_places,
        subscriptions_of,
    } = parts;
    register_watching_verbs(router, &app, &subscriptions_of);
    let checks = Rc::new(SharedChecks::default());

    let (board_app, of_board, own) = (
        app.clone(),
        Arc::clone(&registrations),
        Rc::clone(&subscriptions_of),
    );
    router.register(
        CapabilityVerb::ReadBoard,
        Rc::new(move |request, session| {
            let feeds = BoardFeeds {
                spawn_progress: &spawn_progress,
                queue_places: &queue_places,
            };
            let own = own(session.device_id());
            let answer = read_board(
                &board_app,
                feeds,
                &of_board,
                &own,
                &session,
                &request.payload,
            );
            async { answer }.boxed_local()
        }),
    );
    let (diff_app, diff_checks) = (app.clone(), Rc::clone(&checks));
    router.register(
        CapabilityVerb::ReadDiff,
        Rc::new(move |request, session| {
            let (app, checks) = (diff_app.clone(), Rc::clone(&diff_checks));
            let own = subscriptions_of(session.device_id());
            async move { read_diff(&app, &checks, &own, &session, &request.payload).await }
                .boxed_local()
        }),
    );
    let prompt_app = app.clone();
    router.register(
        CapabilityVerb::AnswerPermissionPrompt,
        Rc::new(move |request, _| {
            let answer = answer_permission_prompt(&prompt_app, &request.payload);
            async { answer }.boxed_local()
        }),
    );
    let send_app = app.clone();
    router.register(
        CapabilityVerb::SendUserMessage,
        Rc::new(move |request, session| {
            let (app, checks) = (send_app.clone(), Rc::clone(&checks));
            async move { send_user_message(&app, &checks, session.device_id(), &request.payload).await }
                .boxed_local()
        }),
    );
    let push_app = app.clone();
    router.register(
        CapabilityVerb::RegisterPush,
        Rc::new(move |request, session| {
            let answer = register_push(
                &push_app,
                &registrations,
                session.device_id(),
                &request.payload,
            );
            async { answer }.boxed_local()
        }),
    );
    for (verb, handle) in PLAIN_VERBS {
        let app = app.clone();
        router.register(
            verb,
            Rc::new(move |request, session| {
                handle(app.clone(), session.device_id().to_owned(), request.payload)
            }),
        );
    }
}

/// The two verbs that follow a session.
fn register_watching_verbs(
    router: &CapabilityRouter,
    app: &PhoneApp,
    subscriptions_of: &SubscriptionsOf,
) {
    let (stream_app, own) = (app.clone(), Rc::clone(subscriptions_of));
    router.register(
        CapabilityVerb::ReadStream,
        Rc::new(move |request, session| {
            let (app, own) = (stream_app.clone(), own(session.device_id()));
            async move { read_stream(&app, &own, &session, &request).await }.boxed_local()
        }),
    );
    let (terminal_app, own) = (app.clone(), Rc::clone(subscriptions_of));
    router.register(
        CapabilityVerb::InteractiveTerminal,
        Rc::new(move |request, session| {
            let own = own(session.device_id());
            let answer = interactive_terminal(&terminal_app, &own, &request.payload);
            async { answer }.boxed_local()
        }),
    );
}

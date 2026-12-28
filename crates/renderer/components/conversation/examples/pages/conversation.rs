//! The conversation on the stage: `../original/conversation.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{ConversationTabRequest, TranscriptEntry, TranscriptSource};
use kangentic_ui_conversation::conversation::conversation_body::ConversationBody;
use kangentic_ui_conversation::conversation::conversation_paging::Tail;
use kangentic_ui_conversation::conversation::conversation_skeleton::ConversationSkeleton;
use kangentic_ui_conversation::conversation::conversation_view::{
    ConversationView, InitialPosition,
};
use kangentic_ui_conversation::conversation::use_conversation_state::{
    ConversationStateOptions, use_conversation_state,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::stage::{Told, given};

type Props = Map<String, Value>;

/// What a property is read into, as long as the walk does not give another. Two of the same are one object, as they
/// are in the original.
fn use_read<T: 'static>(props: &Props, name: &str, read: impl FnOnce(&Value) -> T) -> Shared<T> {
    let kept = use_hook(|| Rc::new(RefCell::new(None::<(Value, Shared<T>)>)));
    let value = props.get(name).cloned().unwrap_or_default();
    if let Some((of, is)) = &*kept.borrow()
        && *of == value
    {
        return is.clone();
    }
    let is = Shared::new(read(&value));
    kept.replace(Some((value, is.clone())));
    is
}

fn read<T: DeserializeOwned + Default>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| {
        tracing::error!(%error, "a property could not be read");
        T::default()
    })
}

fn entries(value: &Value) -> Tail {
    let entries: Vec<TranscriptEntry> = read(value);
    Shared::new(entries.into_iter().map(Shared::new).collect())
}

fn initial_position(value: &Value) -> InitialPosition {
    match value["kind"].as_str() {
        Some("top") => InitialPosition::Top,
        Some("uuid") => {
            InitialPosition::Uuid(value["uuid"].as_str().unwrap_or_default().to_owned())
        }
        _ => InitialPosition::Bottom,
    }
}

/// The view alone, with the turns a walk gives it.
#[component]
pub fn ShownView(walked: Props, told: Told) -> Element {
    let entries = use_read(&walked, "entries", entries);
    let source = given::<Option<TranscriptSource>>(&walked, "source");
    rsx! {
        ConversationView {
            entries: (*entries).clone(),
            degraded: given::<bool>(&walked, "degraded"),
            source: source.unwrap_or(TranscriptSource::Live),
            unavailable_reason: given::<Option<_>>(&walked, "unavailableReason"),
            agent_name: given::<String>(&walked, "agentName"),
            archived_agent_name: given::<Option<String>>(&walked, "archivedAgentName"),
            scroll_to_turn_uuid: given::<Option<String>>(&walked, "scrollToTurnUuid"),
            onconsumedscroll: move |()| {
                told.tell("consumed", &Value::Null);
                told.change(json!({ "scrollToTurnUuid": null }));
            },
            auto_follow_new_messages: given::<bool>(&walked, "autoFollowNewMessages"),
            initial_position: walked.get("initialPosition").map_or(InitialPosition::Bottom, initial_position),
            is_focused: given::<bool>(&walked, "isFocused"),
        }
    }
}

/// The hook and the body, as a window has them, with buttons for what a window does.
#[component]
pub fn ShownConversation(walked: Props, told: Told) -> Element {
    let tab_request = use_read(&walked, "tabRequest", read::<Option<Tab>>);
    let tui_anchor = use_read(&walked, "tuiAnchor", |value| anchor(value).map(Shared::new));
    let screens = use_hook(Screens::here);
    let consumed = |name: &'static str, prop: &'static str| -> Option<Rc<dyn Fn()>> {
        let (told, screens) = (told.clone(), screens.clone());
        Some(Rc::new(move || {
            let _screens = screens.enter();
            told.tell(name, &Value::Null);
            told.change(json!({ prop: null }));
        }))
    };
    let live: Vec<String> = given(&walked, "live");
    let state = use_conversation_state(ConversationStateOptions {
        project_id: Some("project".to_owned()),
        anchor_session_id: given::<Option<String>>(&walked, "anchorSessionId")
            .unwrap_or_else(|| "session".to_owned()),
        request_key: "walk".to_owned(),
        tab_request: (*tab_request).clone().map(|Tab(request)| request),
        scroll_target: given(&walked, "scrollTarget"),
        on_scroll_consumed: consumed("consumed", "scrollTarget"),
        tui_anchor: (*tui_anchor).clone(),
        on_tui_anchor_consumed: consumed("anchored", "tuiAnchor"),
        is_task_live: Some(Rc::new(move |task| live.iter().any(|live| live == task))),
    });
    let (copies, starts) = (state.clone(), state.paging.pager.clone());
    rsx! {
        div {
            button { "data-testid": "copy", onclick: move |_| copies.copy_markdown(),
                if state.copied { "Copied" } else { "Copy" }
            }
            button { "data-testid": "to-start", onclick: move |_| starts.jump_to_start(), "Start" }
        }
        ConversationBody {
            state,
            is_focused: given::<Option<bool>>(&walked, "isFocused").unwrap_or(true),
            auto_follow_new_messages: given::<bool>(&walked, "follows"),
        }
    }
}

/// A request of a walk, one object for as long as the walk keeps it.
#[derive(Clone)]
struct Tab(Shared<ConversationTabRequest>);

impl<'de> serde::Deserialize<'de> for Tab {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        ConversationTabRequest::deserialize(from).map(|request| Self(Shared::new(request)))
    }
}

fn anchor(value: &Value) -> Option<PendingTuiAnchor> {
    let session_id = value["sessionId"].as_str()?.to_owned();
    Some(PendingTuiAnchor {
        session_id,
        visible_lines: read(&value["visibleLines"]),
        at_bottom: read(&value["atBottom"]),
    })
}

#[component]
pub fn ShownSkeleton(walked: Props) -> Element {
    rsx! {
        ConversationSkeleton { label_ts: given::<Option<f64>>(&walked, "labelTs"), class: "min-h-0 flex-1" }
    }
}

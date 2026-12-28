use kangentic_shared_domain::sessions::*;
use kangentic_shared_types::{Number, QueueSnapshot, Session, ShellPaneOwner, StringEnum, Task};
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{assert_constant, each_case};

#[derive(Debug, Clone, Deserialize)]
struct Card {
    id: String,
    position: Number,
}

impl RunOrderTask for Card {
    fn id(&self) -> &str {
        &self.id
    }

    fn position(&self) -> Number {
        self.position
    }
}

/// The groups of the recording's cards: their id's first letter.
fn group_of(id: &str) -> RunGroup {
    match id.chars().next() {
        Some('h') => RunGroup::Holding,
        Some('l') => RunGroup::InLine,
        _ => RunGroup::Parked,
    }
}

fn card(id: &str, position: u32) -> Card {
    Card {
        id: id.to_owned(),
        position: position.into(),
    }
}

#[test]
fn orders_a_column_with_a_limit() {
    each_case("sorts-by-run-order", |case| {
        case.assert_returns(&sorts_by_run_order(case.argument(0)));
    });
    each_case("sort-by-run-order", |case| {
        let sorted = sort_by_run_order(case.argument::<Vec<Card>>(0), group_of);
        let ids: Vec<String> = sorted.into_iter().map(|card| card.id).collect();
        case.assert_returns(&ids);
    });
}

#[test]
fn places_a_dropped_card() {
    each_case("run-drop-at", |case| {
        let others: Vec<Card> = case.argument(0);
        case.assert_returns(&run_drop_at(
            &others,
            group_of,
            case.argument(1),
            case.argument(2),
        ));
    });
    each_case("anchor-to-raw-position", |case| {
        let others = [card("a", 0), card("b", 2), card("c", 5)];
        case.assert_returns(&anchor_to_raw_position(
            &others,
            &case.argument(0),
            case.argument(1),
        ));
    });
    each_case("ids-with-task-at-anchor", |case| {
        let ids = ["a", "b", "c"].map(str::to_owned);
        case.assert_returns(&ids_with_task_at_anchor(
            &ids,
            &case.argument::<String>(1),
            &case.argument(0),
        ));
    });
}

#[test]
fn knows_how_full_a_context_is() {
    each_case("context-occupancy", |case| {
        let number = |index| case.argument::<Number>(index).get();
        let (size, tokens, percentage) = (number(0), number(1), number(2));
        case.assert_returns(&(
            is_context_window_known(size),
            is_context_occupancy_known(size, tokens, percentage),
        ));
    });
    // A recording cannot hold these, because JSON has no such numbers.
    for percentage in [f64::NAN, f64::INFINITY] {
        assert!(!is_context_occupancy_known(0.0, 0.0, percentage));
    }
    assert!(is_context_occupancy_known(0.0, f64::NAN, 5.0));
}

fn place_json(place: &QueuePlace<'_>) -> Value {
    match place {
        QueuePlace::Column {
            position,
            total,
            line,
        } => json!({ "kind": "column", "position": position, "total": total, "line": line }),
        QueuePlace::Global {
            position,
            total,
            tasks,
        } => {
            json!({ "kind": "global", "position": position, "total": total, "tasks": tasks.to_vec() })
        }
    }
}

#[test]
fn finds_the_place_in_line() {
    each_case("queue-places", |case| {
        let snapshot: QueueSnapshot = case.argument(0);
        let places: Vec<Value> = queue_places_of(&snapshot)
            .iter()
            .map(|(id, place)| json!([id, place_json(place)]))
            .collect();
        let by_task: Vec<Value> = queue_places_by_task_id(&snapshot)
            .iter()
            .map(|(id, (queued, place))| json!([id, queued, place_json(place)]))
            .collect();
        let place_of = |id| queue_place_of(&snapshot, id).as_ref().map(place_json);
        case.assert_returns(&json!({
            "places": places,
            "byTask": by_task,
            "first": place_of("s-a"),
            "none": place_of("x"),
        }));
    });
}

#[test]
fn prefers_the_live_session() {
    each_case("live-session-statuses", |case| {
        case.assert_returns(&is_live_session_status(case.argument(0)));
    });
    each_case("prefer-session-for-task", |case| {
        let (first, second): (Session, Session) = (case.argument(0), case.argument(1));
        case.assert_returns(&prefer_session_for_task(&first, &second).id);
    });
}

#[test]
fn knows_whom_a_session_belongs_to() {
    each_case("session-owners", |case| {
        let session: Session = case.argument(0);
        case.assert_returns(&(
            is_design_agent_session(&session),
            is_workflow_agent_session(&session),
            is_shell_pane_session(&session),
            takes_no_agent_slot(&session),
            is_command_terminal_session(&session),
        ));
    });
    each_case("session-turns", |case| {
        let (session, activity): (Session, _) = (case.argument(0), case.argument(1));
        case.assert_returns(&(
            is_working_design_agent(&session, activity),
            waits_after_its_turn(Some(session.status), activity),
        ));
    });
}

#[test]
fn finds_live_sessions() {
    each_case("find-live-sessions", |case| {
        let (project_id, owner): (String, ShellPaneOwner) = (case.argument(0), case.argument(1));
        let sessions: Vec<Session> = case.argument(2);
        let slot = match &owner {
            ShellPaneOwner::Task { task_id } => task_id,
            ShellPaneOwner::CommandTerminal { slot } => slot,
        };
        let id = |session: Option<&Session>| session.map(|session| session.id.clone());
        case.assert_returns(&(
            id(find_live_shell_pane_session(&sessions, &project_id, &owner)),
            id(find_live_command_terminal_session(
                &sessions,
                &project_id,
                slot,
            )),
        ));
    });
}

#[test]
fn says_whether_an_agent_can_be_paused_or_resumed() {
    assert_constant("resume-hidden-roles", &RESUME_HIDDEN_ROLES);
    let reasons: Vec<_> = ResumeBlockReason::ALL
        .iter()
        .map(|reason| {
            let message = reason.message().english();
            let read_back = ResumeBlockReason::from_english(&message);
            (reason, message, reason.toast_body().english(), read_back)
        })
        .collect();
    assert_constant("resume-block-reasons", &reasons);
    assert_eq!(ResumeBlockReason::from_english("Another text"), None);
    each_case("session-toggles", |case| {
        let (role, task): (_, Task) = (case.argument(0), case.argument(1));
        let offers: Vec<_> = SessionLifecyclePhase::ALL
            .iter()
            .map(|phase| {
                let offer = session_toggle_offer(*phase, role, &task);
                (offer, offer.is_some_and(SessionToggleOffer::is_live))
            })
            .collect();
        case.assert_returns(&json!({
            "reason": resume_block_reason_for_task(&task, role),
            "offers": offers,
            "resume": ([true, false].map(|has_session| is_resume_offered(has_session, &task, role))),
            "pause": ([true, false].map(|has_session| is_pause_offered(has_session, role))),
        }));
    });
}

#[test]
fn finds_paused_tasks() {
    each_case("task-session-states", |case| {
        let sessions: Vec<Session> = case.argument(0);
        let states = task_session_states_of(&sessions);
        let paused: Vec<_> = states.paused_session_id_by_task_id.iter().collect();
        let task_ids: Vec<_> = states.paused_session_id_by_task_id.keys().collect();
        case.assert_returns(&json!({
            "live": states.live_task_ids.iter().collect::<Vec<_>>(),
            "paused": paused,
            "taskIds": task_ids,
            "isPaused": (["t1", "t2", "t3"].map(|id| is_task_paused(&sessions, id))),
        }));
    });
}

#[test]
fn follows_a_columns_target() {
    each_case("snap-spawn-strategy", |case| {
        case.assert_returns(&snap_spawn_strategy_to_target(
            case.argument(0),
            case.argument(1),
            case.argument(2),
        ));
    });
}

proptest! {
    /// Where a drop says a card lands is where the column then shows it.
    #[test]
    fn a_dropped_card_stays_where_it_landed(
        groups in proptest::collection::vec("[hlp]", 0..8),
        slot in 0_usize..10,
        moved_group in "[hlp]",
    ) {
        let cards = groups.iter().zip(0_u32..).map(|(group, position)| card(&format!("{group}{position}"), position));
        let others = sort_by_run_order(cards, group_of);
        let moved = format!("{moved_group}-moved");
        let drop = run_drop_at(&others, group_of, slot, group_of(&moved));

        let ids: Vec<String> = others.iter().map(|card| card.id.clone()).collect();
        let placed = ids_with_task_at_anchor(&ids, &moved, &drop.anchor);
        let renumbered = placed.iter().zip(0_u32..).map(|(id, position)| card(id, position));
        let shown = sort_by_run_order(renumbered, group_of);
        prop_assert_eq!(shown.iter().position(|card| card.id == moved), Some(drop.slot));
    }
}

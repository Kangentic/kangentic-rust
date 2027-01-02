//! `read-board`: the projects, one project's board or a page of its finished tasks, and word when it changes.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_common::shared::priority_scale::priority_scale_from;
use kangentic_automations::app::Failure;
use kangentic_ipc_task_lifecycle::agents::column_run_groups::positions_in_run_order;
use kangentic_mobile_bridge_relay::push::registration_store::{
    PushRegistrationState, PushRegistrationStore,
};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::events::event::{BoardChange, BoardEventPayload, BridgeEvent};
use kangentic_protocol::events::payloads::{
    self as wire, Activity, BoardColumn, BoardTask, CommandTerminal,
};
use kangentic_protocol::wire::payloads::{
    CapabilityRequestPayload, PriorityLevel, ReadBoardAction, ReadBoardArchived, ReadBoardProject,
    ReadBoardProjectBoard, ReadBoardProjectGroup, ReadBoardProjectList, ReadBoardSnapshot,
    ReadBoardView, parse_capability_request_payload,
};
use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_domain::command_terminal::{
    command_terminal_display_name, command_terminal_slot_number,
};
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_domain::sessions::{
    is_command_terminal_session, is_live_session_status, is_pause_offered, is_paused_task_session,
    is_resume_offered, queue_places_by_task_id, task_session_states_of,
};
use kangentic_shared_types::{
    AppConfig, Number, OrUnknown, ProjectBoard, QueueSnapshot, Session, SessionStatus,
    StartBlockedReason, Swimlane, SwimlaneRole, Task,
};
use serde_json::Value;

use super::known_project::resolve_known_project;
use super::project_color::project_accent_color;
use super::send_event::send_event;
use super::wire_mappers::{
    BoardTaskSessionFacts, activity_reason_wire, backlog_item_wire, board_column_wire,
    board_task_wire, queue_place_wire, session_summary_wire,
};
use super::workflow_wire::workflow_wire_facts;
use crate::app::{Asked, PhoneApp};
use crate::capability_router::Answer;
use crate::queue_place_feed::QueuePlaceFeed;
use crate::session::bridge_session::BridgeSession;
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::spawn_progress_feed::SpawnProgressFeed;

/// How the key of a watched board begins.
pub const BOARD_KEY_PREFIX: &str = "board:";

/// How many finished tasks a page has when the phone does not say.
const ARCHIVED_PAGE_LIMIT: u64 = 25;

/// The project's Command Terminals that run or wait to, by slot.
fn command_terminal_wires(app: &PhoneApp, project_id: &str) -> Vec<CommandTerminal> {
    let (sessions, activities) = (app.sessions.list(), app.sessions.activities());
    let live = sessions.iter().filter(|session| {
        is_command_terminal_session(*session)
            && session.project_id == project_id
            && is_live_session_status(session.status)
    });
    let terminals = live.filter_map(|session| {
        let slot = session
            .command_terminal_slot
            .as_ref()
            .and_then(Option::as_deref);
        let label = session
            .command_terminal_label
            .as_ref()
            .and_then(Option::as_deref);
        let state = activities.get(&session.id);
        let reason = app.sessions.activity_reason(&session.id);
        Some(CommandTerminal {
            session_id: session.id.clone(),
            project_id: project_id.to_owned(),
            slot: command_terminal_slot_number(slot)?.get(),
            name: command_terminal_display_name(label, slot, kangentic_i18n::language()),
            named: label.is_some_and(|label| !label.is_empty()),
            activity: Activity {
                state: state.and_then(|state| wire::ActivityState::from_wire(state.as_str())),
                reason: reason.as_ref().map(activity_reason_wire),
            },
        })
    });
    let mut terminals: Vec<_> = terminals.collect();
    terminals.sort_by(|left, right| left.slot.total_cmp(&right.slot));
    terminals
}

/// By task, why its last start reached no agent, as its card on the desktop says it.
///
/// A task with a live session has no reason. The one of a paused session wins over that of an ended one, and
/// the last paused session over the ones before, because the card shows that one.
#[must_use]
pub fn start_blocked_reasons_of<'a>(
    sessions: &'a [Session],
    live_task_ids: &HashSet<&str>,
) -> HashMap<&'a str, StartBlockedReason> {
    let mut reasons = HashMap::new();
    let mut from_paused = HashSet::new();
    for session in sessions {
        let task_id = session.task_id.as_str();
        if task_id.is_empty() || session.transient == Some(true) || live_task_ids.contains(task_id)
        {
            continue;
        }
        if is_paused_task_session(session) {
            from_paused.insert(task_id);
            reasons.remove(task_id);
        } else if session.status != SessionStatus::Exited || from_paused.contains(task_id) {
            continue;
        }
        let reason = session
            .start_blocked_reason
            .as_ref()
            .and_then(Option::as_ref);
        if let Some(reason) = reason.and_then(OrUnknown::known) {
            reasons.insert(task_id, reason);
        }
    }
    reasons
}

/// What the cards of one answer are drawn from, read once.
struct BoardFacts {
    spawn_progress: IndexMap<String, String>,
    lane_roles: HashMap<String, Option<SwimlaneRole>>,
    sessions: Vec<Session>,
    queue: QueueSnapshot,
    global_max_agents: Option<f64>,
}

impl BoardFacts {
    fn read(app: &PhoneApp, columns: &[Swimlane], settings: &AppConfig) -> Asked<Self> {
        let role = |column: &Swimlane| column.role.as_ref().and_then(OrUnknown::known);
        Ok(Self {
            spawn_progress: app.boards.spawn_progress(),
            lane_roles: columns
                .iter()
                .map(|column| (column.id.clone(), role(column)))
                .collect(),
            sessions: app.sessions.list(),
            queue: app.boards.queue()?,
            global_max_agents: agent_session_cap(Some(&settings.agent)).map(Number::get),
        })
    }

    fn wires(&self, app: &PhoneApp, project_id: &str, tasks: Vec<Task>) -> Asked<Vec<BoardTask>> {
        let mut workflows = workflow_wire_facts(app, project_id, &tasks)?;
        let states = task_session_states_of(&self.sessions);
        let live_task_ids: HashSet<&str> = states.live_task_ids.iter().copied().collect();
        let blocked = start_blocked_reasons_of(&self.sessions, &live_task_ids);
        let places = queue_places_by_task_id(&self.queue);
        let wires = tasks.into_iter().map(|task| {
            let id = task.id.as_str();
            let lane_role = self.lane_roles.get(&task.swimlane_id).copied().flatten();
            let paused = states.paused_session_id_by_task_id.get(id).copied();
            let paused_row = paused.and_then(|paused| {
                let mut rows = self.sessions.iter().rev();
                rows.find(|session| session.id == paused)
            });
            let paused_by = paused_row.and_then(|row| row.suspended_by.as_ref()?.as_ref()?.known());
            let facts = BoardTaskSessionFacts {
                paused_session_id: paused.map(str::to_owned),
                paused_by,
                resumable: is_resume_offered(paused.is_some(), &task, lane_role),
                pausable: is_pause_offered(live_task_ids.contains(id), lane_role),
                queue_place: places
                    .get(id)
                    .map(|(_, place)| queue_place_wire(place, self.global_max_agents)),
                start_blocked_reason: blocked.get(id).copied(),
            };
            let label = self.spawn_progress.get(id).map(String::as_str);
            let workflow = workflows.remove(id);
            board_task_wire(task, label, facts, workflow)
        });
        Ok(wires.collect())
    }
}

fn project_list(
    app: &PhoneApp,
    session: &BridgeSession,
    push_registrations: &PushRegistrationStore,
) -> Asked<ReadBoardProjectList> {
    let projects = app.boards.projects().list()?;
    let groups = app.boards.project_groups()?;
    // A phone registers for push once in its life, so this is where one hears that the app lost it.
    let registration = if session
        .capabilities()
        .contains(CapabilityVerb::RegisterPush)
    {
        push_registrations.registration_state(session.device_id())
    } else {
        PushRegistrationState::Unknown
    };
    let projects = projects.into_iter().map(|project| ReadBoardProject {
        color: Some(project_accent_color(&project.id).to_owned()),
        id: project.id,
        name: project.name,
        group_id: Some(project.group_id),
        position: Some(project.position.get()),
    });
    let groups = groups.into_iter().map(|group| ReadBoardProjectGroup {
        id: group.id,
        name: group.name,
        position: group.position.get(),
    });
    Ok(ReadBoardProjectList {
        projects: projects.collect(),
        groups: Some(groups.collect()),
        push_registered: match registration {
            PushRegistrationState::Unknown => None,
            PushRegistrationState::Registered => Some(true),
            PushRegistrationState::Absent => Some(false),
        },
    })
}

fn subscription_key(project_id: &str) -> String {
    format!("{BOARD_KEY_PREFIX}{project_id}")
}

/// What tells of changes that are no change of a row.
#[derive(Clone, Copy)]
pub struct BoardFeeds<'a> {
    pub spawn_progress: &'a SpawnProgressFeed,
    pub queue_places: &'a QueuePlaceFeed,
}

/// Tells the phone of every change on the board until its subscription ends.
fn subscribe(
    app: &PhoneApp,
    feeds: BoardFeeds<'_>,
    subscriptions: &SubscriptionRegistry,
    session: &Rc<BridgeSession>,
    project_id: &str,
) {
    let (phone, reports) = (Rc::clone(session), Rc::clone(&app.reports));
    let own_project = project_id.to_owned();
    let tell = Rc::new(
        move |project_id: &str, change: BoardChange, ids: &[String]| {
            if project_id != own_project {
                return;
            }
            // The id of a Command Terminal is a session's, and no task's.
            let names_a_task = change != BoardChange::CommandTerminalsChanged;
            let event = BridgeEvent::Board {
                project_id: own_project.clone(),
                task_id: ids.first().filter(|_| names_a_task).cloned(),
                payload: BoardEventPayload {
                    change,
                    ids: ids.to_vec(),
                },
            };
            send_event(&phone, &*reports, event);
        },
    );
    let tell_board = Rc::clone(&tell);
    let board = app
        .board_events
        .subscribe(move |event| tell_board(&event.project_id, event.change, &event.ids));
    // The words on a starting task and the places in line have feeds of their own, which are slower. The phone
    // reads the board again for them too.
    let tell_words = Rc::clone(&tell);
    let words = feeds.spawn_progress.on_changed(move |changed| {
        let ids = std::slice::from_ref(&changed.task_id);
        tell_words(&changed.project_id, BoardChange::TaskUpdated, ids);
    });
    let places = feeds.queue_places.on_changed(move |changed| {
        tell(
            &changed.project_id,
            BoardChange::TaskUpdated,
            &changed.task_ids,
        )
    });
    subscriptions.set(&subscription_key(project_id), move || {
        drop((board, words, places));
    });
}

/// The columns of the first board, and of each board when the project has several.
fn columns_by_board(
    boards: &[ProjectBoard],
    columns: Vec<Swimlane>,
) -> (Vec<BoardColumn>, Option<Vec<ReadBoardProjectBoard>>) {
    if boards.len() < 2 {
        return (columns.into_iter().map(board_column_wire).collect(), None);
    }
    let boards: Vec<_> = boards
        .iter()
        .map(|board| {
            let on_it = columns.iter().filter(|column| column.board_id == board.id);
            ReadBoardProjectBoard {
                id: board.id.clone(),
                name: board_name_of(board).to_owned(),
                columns: on_it.cloned().map(board_column_wire).collect(),
            }
        })
        .collect();
    let first = boards.first().map(|board| board.columns.clone());
    (first.unwrap_or_default(), Some(boards))
}

/// # Errors
/// When the payload is bad or a database cannot be read.
pub fn read_board(
    app: &PhoneApp,
    feeds: BoardFeeds<'_>,
    push_registrations: &PushRegistrationStore,
    subscriptions: &SubscriptionRegistry,
    session: &Rc<BridgeSession>,
    payload: &Value,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::ReadBoard, payload)?;
    let CapabilityRequestPayload::ReadBoard(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let Some(project_id) = request.project_id.filter(|id| !id.is_empty()) else {
        return Answer::done(&project_list(app, session, push_registrations)?);
    };
    if request.action == Some(ReadBoardAction::Unsubscribe) {
        subscriptions.remove(&subscription_key(&project_id));
        return Ok(Answer::Done(None));
    }
    let Some(project) = resolve_known_project(app.boards.projects(), &project_id)? else {
        return Ok(Answer::refused(format!("No such project: {project_id}")));
    };
    let columns = app.boards.columns(&project_id)?;
    let boards = app.boards.boards(&project_id)?;
    let settings = app.boards.settings(&project.project_path);
    let facts = BoardFacts::read(app, &columns, &settings)?;

    // A page of its own, without a subscription. Finished tasks only become more, and every change of the board
    // would send them all again.
    if request.action == Some(ReadBoardAction::Archived) {
        let limit = request.limit.unwrap_or(ARCHIVED_PAGE_LIMIT);
        let page = app
            .boards
            .archived_tasks(&project_id, limit, request.offset.unwrap_or(0))?;
        let mut summaries = IndexMap::new();
        for task in &page.tasks {
            if let Some(summary) = app.boards.session_summary(&project_id, &task.id)? {
                summaries.insert(task.id.clone(), session_summary_wire(summary));
            }
        }
        return Answer::done(&ReadBoardArchived {
            archived_tasks: facts.wires(app, &project_id, page.tasks)?,
            project_id,
            archived_total_count: page.total_count.get(),
            summaries_by_task_id: summaries,
        });
    }

    // The phone sorts a column by position, so in one with a limit a task has its place in the order it runs.
    let tasks = positions_in_run_order(app.boards.tasks(&project_id, None)?, &columns, || {
        app.boards.run_groups(&project_id)
    });
    let mut tasks = facts.wires(app, &project_id, tasks)?;
    let view = request.view;
    let mut counts = None;
    if view == Some(ReadBoardView::Sessions) {
        // A phone that adds a card to a column needs to know how many the column has.
        let by_column = counts.insert(IndexMap::new());
        for task in &tasks {
            *by_column.entry(task.swimlane_id.clone()).or_insert(0) += 1;
        }
        // A task with words on it has no session yet, or none for a moment. One that is paused has none.
        tasks.retain(|task| {
            task.session_id.is_some()
                || task.spawn_progress.is_some()
                || task.resumable == Some(true)
        });
    }
    // A phone that names no view is an old one, which reads the backlog here.
    let backlog = match view {
        None => Some(app.boards.backlog(&project_id)?),
        Some(_) => None,
    };
    let granted = session.capabilities();
    let offers = |verb| Some(granted.contains(verb));
    let priorities = priority_scale_from(Some(&settings.backlog.priorities));
    let priorities = priorities.iter().map(|level| PriorityLevel {
        label: level.label.clone(),
        color: level.color.clone(),
    });
    // The tasks are those of every board all the same. A phone takes one that is missing for closed, and drops the
    // alert of an agent that waits on another board.
    let (columns, boards) = columns_by_board(&boards, columns);
    let snapshot = ReadBoardSnapshot {
        columns,
        boards,
        tasks,
        backlog: backlog.map(|items| items.into_iter().map(backlog_item_wire).collect()),
        project_color: Some(project_accent_color(&project_id).to_owned()),
        show_ticket_numbers: Some(settings.show_task_numbers),
        show_task_priority: Some(settings.show_task_priority),
        show_task_labels: Some(settings.show_task_labels),
        show_task_artifacts: Some(settings.show_task_artifacts),
        show_task_issues: Some(settings.show_task_issues),
        show_task_pull_requests: Some(settings.show_task_pull_requests),
        view,
        task_counts_by_column_id: counts,
        command_terminals: Some(command_terminal_wires(app, &project_id)),
        // The phone keeps no list of what it may do, so each button is offered here.
        command_terminals_offered: offers(CapabilityVerb::CommandTerminal),
        earlier_conversations_offered: offers(CapabilityVerb::CommandTerminal),
        resume_on_open_offered: offers(CapabilityVerb::StartSession),
        attachments_offered: offers(CapabilityVerb::UploadAttachment),
        pull_request_checks_offered: Some(true),
        granted_capabilities: Some(granted.to_vec()),
        priorities: Some(priorities.collect()),
        project_id: project_id.clone(),
    };
    let answer = Answer::done(&snapshot)?;
    subscribe(app, feeds, subscriptions, session, &project_id);
    Ok(answer)
}

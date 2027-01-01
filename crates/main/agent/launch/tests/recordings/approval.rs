use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
use kangentic_agent_launch::board_prompts::*;
use kangentic_agent_launch::plan_approval::*;
use kangentic_agent_launch::running_work::*;
use kangentic_shared_types::{Number, OrUnknown, PermissionMode, PlanApproval};
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{assert_constant, each_case};

/// An [`OwnerReply`] of a recording. The app only writes them.
#[derive(Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Said {
    Message {
        text: String,
        shown: String,
    },
    Answer {
        text: String,
        question: String,
        shown: String,
    },
    Interrupt {
        shown: String,
    },
}

impl From<Said> for OwnerReply {
    fn from(said: Said) -> Self {
        match said {
            Said::Message { text, shown } => Self::Message { text, shown },
            Said::Answer {
                text,
                question,
                shown,
            } => Self::Answer {
                text,
                question,
                shown,
            },
            Said::Interrupt { shown } => Self::Interrupt { shown },
        }
    }
}

#[test]
fn judges_what_the_owner_said() {
    each_case("newer/judge-owner-replies", |case| {
        let replies: Vec<Said> = case.argument(0);
        let replies: Vec<OwnerReply> = replies.into_iter().map(OwnerReply::from).collect();
        let display_ids: Vec<Number> = case.argument(1);
        case.assert_returns(&judge_owner_replies(&replies, &display_ids));
    });
}

/// A deed of a recording, whose first name is what it is done to.
#[derive(Deserialize)]
pub struct Deed {
    verb: DeedVerb,
    subject: String,
    key: String,
    names: Vec<NamedInQuestion>,
    question: String,
}

impl From<Deed> for ApprovalDeed {
    fn from(mut deed: Deed) -> Self {
        Self {
            verb: deed.verb,
            subject: deed.subject,
            key: deed.key,
            done_to: deed.names.remove(0),
            also_named: deed.names,
            question: deed.question,
        }
    }
}

#[test]
fn judges_what_the_owner_said_to_one_deed() {
    each_case("newer/judge-deed-replies", |case| {
        let replies: Vec<Said> = case.argument(0);
        let replies: Vec<OwnerReply> = replies.into_iter().map(OwnerReply::from).collect();
        let deed: Deed = case.argument(1);
        case.assert_returns(&judge_deed_replies(&replies, &deed.into()));
    });
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum Step {
    Add {
        session: String,
        conversation: String,
        tasks: Vec<ApprovalTask>,
        at: i64,
    },
    Find {
        session: String,
        conversation: String,
        tasks: Vec<ApprovalTask>,
    },
    Use {
        ask: usize,
        tasks: Vec<ApprovalTask>,
    },
    Retain {
        sessions: Vec<String>,
    },
    AddDeed {
        session: String,
        conversation: String,
        deed: Deed,
        at: i64,
    },
    FindDeed {
        session: String,
        conversation: String,
        deed: Deed,
    },
    UseDeed {
        ask: usize,
    },
}

fn view(ask: &PendingAsk) -> Value {
    json!({
        "ask": ask.marker.parse::<usize>().unwrap(),
        "conversation": ask.agent_session_id,
        "tasks": ask.tasks.values().collect::<Vec<_>>(),
        "answered": ask.answered,
        "lastAddedAt": ask.last_added_at,
        "deed": ask.deed.as_ref().map(|deed| &deed.key),
    })
}

#[test]
fn keeps_the_questions_that_wait() {
    assert_constant("ask-join-window", &ASK_JOIN_WINDOW_MS);
    each_case("newer/pending-asks", |case| {
        let mut asks = PendingAsks::default();
        let mut given = 0;
        let mut run = |step: Step| match step {
            Step::Add {
                session,
                conversation,
                tasks,
                at,
            } => {
                let ask = asks.add(&session, &conversation, &tasks, at, || {
                    given += 1;
                    (given - 1).to_string()
                });
                view(&ask)
            }
            Step::Find {
                session,
                conversation,
                tasks,
            } => asks
                .find(&session, &conversation, &tasks)
                .map_or(Value::Null, view),
            Step::Use { ask, tasks } => {
                asks.use_answer(&ask.to_string(), &tasks);
                Value::Null
            }
            Step::Retain { sessions } => {
                asks.retain(|session| sessions.iter().any(|live| live == session));
                Value::Null
            }
            Step::AddDeed {
                session,
                conversation,
                deed,
                at,
            } => {
                let ask = asks.add_deed(&session, &conversation, &deed.into(), at, || {
                    given += 1;
                    (given - 1).to_string()
                });
                view(&ask)
            }
            Step::FindDeed {
                session,
                conversation,
                deed,
            } => asks
                .find_deed(&session, &conversation, &deed.into())
                .map_or(Value::Null, view),
            Step::UseDeed { ask } => {
                asks.use_deed_answer(&ask.to_string());
                Value::Null
            }
        };
        let steps: Vec<Step> = case.argument(0);
        case.assert_returns(&steps.into_iter().map(&mut run).collect::<Vec<_>>());
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    agent_can_approve: bool,
    automations_disabled: bool,
    bypass_available: bool,
    column: Column,
    workflow_task_value: Option<OrUnknown<PlanApproval>>,
    target: Option<DecisionColumn>,
    task_permission_mode: Option<StoredMode>,
    global_permission_mode: StoredMode,
}

#[derive(Deserialize)]
struct Column {
    name: String,
    permission_mode: Option<StoredMode>,
    plan_approval: OrUnknown<PlanApproval>,
}

/// `resolveEffectivePermissionMode`, which another crate ports.
pub fn effective_mode(
    task: Option<&StoredMode>,
    lane: Option<&StoredMode>,
    global: &StoredMode,
) -> StoredMode {
    let plan = lane.filter(|mode| **mode == PermissionMode::Plan);
    plan.or(task).or(lane).unwrap_or(global).clone()
}

#[test]
fn decides_on_a_plan() {
    each_case("plan-approval-decision", |case| {
        let decision: Decision = case.argument(0);
        let input = PlanApprovalDecisionInput {
            agent_can_approve: decision.agent_can_approve,
            automations_disabled: decision.automations_disabled,
            bypass_available: decision.bypass_available,
            column: DecisionColumn {
                name: decision.column.name,
                permission_mode: decision.column.permission_mode,
            },
            column_plan_approval: decision.column.plan_approval,
            workflow_task_value: decision.workflow_task_value,
            target: decision.target,
            task_permission_mode: decision.task_permission_mode,
            global_permission_mode: decision.global_permission_mode,
        };
        case.assert_returns(&resolve_plan_approval_decision(&input, effective_mode));
    });
}

#[test]
fn starts_a_planning_agent_that_can_bypass() {
    each_case("plan-spawn-needs-bypass", |case| {
        let mode: Option<StoredMode> = case.argument(0);
        let answer: Option<String> = case.argument(2);
        let spawns = PlanApprovalSpawns::new();
        if answer.as_deref() != Some("none") {
            spawns.set_mode_resolver(move |project_id, task_id| {
                assert_eq!((project_id, task_id), ("p1", "task-1"));
                match answer.as_deref() {
                    Some("throws") => Err("no such project".to_owned()),
                    answer => Ok(answer.map(StoredMode::from_text)),
                }
            });
        }
        case.assert_returns(&spawns.needs_bypass(mode.as_ref(), case.argument(1), "p1", "task-1"));
    });
}

#[test]
fn remembers_the_sessions_it_may_approve_for() {
    let spawns = PlanApprovalSpawns::new();
    let session = SpawnedSession {
        session_dir: "/mock/sessions/s1".to_owned(),
        bypass_available: true,
    };
    spawns.note("s1", session.clone());
    assert_eq!(spawns.get("s1"), Some(session));
    spawns.forget("s1");
    assert_eq!(spawns.get("s1"), None);
}

#[test]
fn knows_the_icons() {
    assert_constant("icon-name-max-chars", &ICON_NAME_MAX_CHARS);
    each_case("is-known-icon-name", |case| {
        case.assert_returns(&is_known_icon_name(&case.argument::<String>(0)));
    });
    each_case("closest-icon-names", |case| {
        case.assert_returns(&closest_icon_names(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    });
}

fn judged(text: &str) -> ReplyVerdict {
    let reply = OwnerReply::Message {
        text: text.to_owned(),
        shown: "This resets #7".to_owned(),
    };
    judge_owner_replies(&[reply], &[Number::new(7.0)])
}

proptest! {
    #[test]
    fn only_a_yes_approves(text in "(yes)?[a-z0-9# ,é]{0,12}") {
        let verdict = judged(&text);
        prop_assert!(verdict != ReplyVerdict::Approved || text.trim().starts_with("yes"));
    }

    /// A number may mean that only one task is to be reset, and a question mark asks something.
    #[test]
    fn a_yes_with_a_number_or_a_question_approves_nothing(
        before in "yes( please|, reset it| ok)?",
        more in "[ #]?[0-9?]",
        after in "( please| thanks)?",
    ) {
        prop_assert_eq!(judged(&format!("{before}{more}{after}")), ReplyVerdict::Unclear);
    }
}

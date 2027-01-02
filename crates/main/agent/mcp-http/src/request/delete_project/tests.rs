//! Every check, over made-up facts. What the app answers is proven where it is asked.

use std::cell::{Cell, RefCell};

use futures_util::FutureExt;
use serde_json::{Value, json};

use super::*;
use crate::request::owner_deed::assert_a_yes_is_enough;

const MOBILE: &str = "mobile-id";
const STOREFRONT: &str = "storefront-id";

/// A project `mobile` that an agent of `storefront` may delete. A test changes what it is about.
struct Facts {
    /// What the projects answer, one after the other. The last one stays.
    projects: RefCell<Vec<Option<Value>>>,
    session_runs_in: Option<&'static str>,
    of_another_install: Result<bool, &'static str>,
    worktrees_of_tasks: Result<Vec<&'static str>, &'static str>,
    checkouts: Result<Vec<(&'static str, CheckoutLoss)>, &'static str>,
    is_open: bool,
    is_busy: Cell<bool>,
    workflows: Result<Vec<&'static str>, &'static str>,
    contents: RefCell<Result<ProjectContents, &'static str>>,
    deleted: Result<Option<&'static str>, &'static str>,
    /// What was asked for that takes a while, and the delete.
    asked: RefCell<Vec<String>>,
    /// An agent starts while the worktrees are read.
    starts_meanwhile: bool,
}

fn mobile() -> Value {
    json!({
        "id": MOBILE, "name": "mobile", "path": "/projects/mobile", "github_url": null,
        "default_agent": "claude", "default_model": null, "default_effort": null, "group_id": null,
        "position": 0, "last_opened": "", "created_at": "",
    })
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|&id| id.to_owned()).collect()
}

fn told<T>(answer: Result<T, &'static str>) -> Result<T, ToolError> {
    answer.map_err(ToolError::new)
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            projects: RefCell::new(vec![Some(mobile())]),
            session_runs_in: Some(STOREFRONT),
            of_another_install: Ok(false),
            worktrees_of_tasks: Ok(Vec::new()),
            checkouts: Ok(Vec::new()),
            is_open: false,
            is_busy: Cell::new(false),
            workflows: Ok(Vec::new()),
            contents: RefCell::new(Ok(ProjectContents {
                board_ids: ids(&["board"]),
                ..ProjectContents::default()
            })),
            deleted: Ok(None),
            asked: RefCell::default(),
            starts_meanwhile: false,
        }
    }
}

impl Facts {
    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }
}

impl ProjectDeleteFacts for Facts {
    fn project(&self, project_id: &str) -> Result<Option<Project>, ToolError> {
        assert_eq!(project_id, MOBILE);
        let mut projects = self.projects.borrow_mut();
        let found = if projects.len() > 1 {
            projects.remove(0)
        } else {
            projects[0].clone()
        };
        Ok(found.map(|project| serde_json::from_value(project).unwrap()))
    }

    fn project_of_session(&self, session_id: &str) -> Option<String> {
        assert_eq!(session_id, "session-1");
        self.session_runs_in.map(str::to_owned)
    }

    fn is_folder_of_another_install<'a>(
        &'a self,
        _: &'a Project,
    ) -> LocalBoxFuture<'a, Result<bool, ToolError>> {
        async { told(self.of_another_install) }.boxed_local()
    }

    fn worktrees_of_tasks(&self, _: &str) -> Result<Vec<String>, ToolError> {
        told(self.worktrees_of_tasks.clone().map(|paths| ids(&paths)))
    }

    fn checkouts<'a>(
        &'a self,
        _: &'a Project,
        of_tasks: Vec<String>,
    ) -> LocalBoxFuture<'a, Result<Vec<ProjectCheckout>, ToolError>> {
        self.note(format!("checkouts {of_tasks:?}"));
        if self.starts_meanwhile {
            self.is_busy.set(true);
        }
        let checkout = |(folder, loss): (&str, CheckoutLoss)| ProjectCheckout {
            folder: folder.to_owned(),
            loss,
        };
        let found = self.checkouts.clone();
        let found = found.map(|found| found.into_iter().map(checkout).collect());
        async { told(found) }.boxed_local()
    }

    fn is_open(&self, _: &str) -> bool {
        self.is_open
    }

    fn is_busy(&self, _: &str) -> bool {
        self.is_busy.get()
    }

    fn unfinished_workflows(&self, _: &str) -> Result<Vec<String>, ToolError> {
        told(self.workflows.clone().map(|titles| ids(&titles)))
    }

    fn contents(&self, _: &str) -> Result<ProjectContents, ToolError> {
        told(self.contents.borrow().clone())
    }

    fn delete<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, ToolError>> {
        self.note(format!("delete {project_id}"));
        async { told(self.deleted.map(|left| left.map(str::to_owned))) }.boxed_local()
    }
}

fn asked() -> ProjectToDelete {
    ProjectToDelete {
        project_id: MOBILE.to_owned(),
        caller_project_id: STOREFRONT.to_owned(),
        caller_session_id: Some("session-1".to_owned()),
    }
}

fn described_to(facts: &Facts, asked: &ProjectToDelete) -> Result<ApprovalDeed, String> {
    let described = describe_project_delete(facts, asked).now_or_never();
    described.unwrap().map_err(|error| error.to_string())
}

fn described(facts: &Facts) -> Result<ApprovalDeed, String> {
    described_to(facts, &asked())
}

fn deleted(facts: &Facts, agreed_key: &str) -> Result<Acted<DeletedProject>, String> {
    let asked = asked();
    let deleted = delete_as_agreed(facts, &asked, agreed_key).now_or_never();
    deleted.unwrap().map_err(|error| error.to_string())
}

/// It is refused with this text before the question and after the yes, and nothing is deleted.
#[track_caller]
fn assert_refused(facts: &Facts, text: &str) {
    assert_eq!(described(facts).unwrap_err(), text);
    assert_eq!(deleted(facts, "any").unwrap_err(), text);
    let asked = facts.asked.borrow();
    assert!(!asked.iter().any(|ask| ask.starts_with("delete")));
}

#[test]
fn an_agent_never_deletes_the_project_it_works_in() {
    let text = "Nothing was deleted. You work in \"mobile\", and an agent cannot delete the project it works in. \
                Tell them they can do it in Kangentic's left panel.";
    // By its session, when its address names another project.
    let facts = Facts {
        session_runs_in: Some(MOBILE),
        ..Facts::default()
    };
    assert_refused(&facts, text);
    // By its address, with or without a session that is there.
    for session in [None, Some("session-1".to_owned())] {
        let own = ProjectToDelete {
            caller_project_id: MOBILE.to_owned(),
            caller_session_id: session,
            ..asked()
        };
        let facts = Facts {
            session_runs_in: None,
            ..Facts::default()
        };
        assert_eq!(described_to(&facts, &own).unwrap_err(), text);
    }
}

#[test]
fn what_others_use_is_refused() {
    assert_refused(
        &Facts {
            of_another_install: Ok(true),
            ..Facts::default()
        },
        "Nothing was deleted. The folder of \"mobile\" belongs to another Kangentic install, and deleting the \
         project would remove that one's files.",
    );
    assert_refused(
        &Facts {
            is_open: true,
            ..Facts::default()
        },
        "Nothing was deleted. \"mobile\" is the project open in Kangentic. Ask the user to open another one first, \
         or to delete it in the left panel.",
    );
    assert_refused(
        &Facts {
            is_busy: Cell::new(true),
            ..Facts::default()
        },
        "Nothing was deleted. An agent or a terminal is running in \"mobile\". It has to be stopped first.",
    );
    assert_refused(
        &Facts {
            workflows: Ok(vec!["Launch"]),
            ..Facts::default()
        },
        "Nothing was deleted. \"mobile\" is used by 1 unfinished workflow: \"Launch\". Each has to finish or be \
         deleted first.",
    );
    assert_refused(
        &Facts {
            workflows: Ok(vec!["Launch", "Checkout"]),
            ..Facts::default()
        },
        "Nothing was deleted. \"mobile\" is used by 2 unfinished workflows: \"Launch\", \"Checkout\". Each has to \
         finish or be deleted first.",
    );
}

/// The folder's name alone, for the agent knows where the worktrees are.
#[test]
fn work_that_is_nowhere_else_is_refused() {
    assert_refused(
        &Facts {
            checkouts: Ok(vec![
                ("/w/gone", CheckoutLoss::Unreadable),
                ("/w/new", CheckoutLoss::UncommittedFiles),
                ("/w/clean", CheckoutLoss::Nothing),
                ("/w/loose", CheckoutLoss::CommitsOnNoBranch),
                ("/w/clone", CheckoutLoss::OwnRepository),
                ("/w/more", CheckoutLoss::UncommittedFiles),
            ]),
            ..Facts::default()
        },
        "Nothing was deleted. Worktrees of \"mobile\" may hold work that is nowhere else. These have uncommitted \
         files: new, more. These have commits that are on no branch: loose. These are repositories of their own: \
         clone. These could not be read: gone. Tell them they can do it in Kangentic's left panel.",
    );
}

#[test]
fn a_question_that_cannot_be_answered_refuses() {
    let fails = || Facts::default();
    for facts in [
        Facts {
            of_another_install: Err("no answer"),
            ..fails()
        },
        Facts {
            worktrees_of_tasks: Err("no answer"),
            ..fails()
        },
        Facts {
            checkouts: Err("no answer"),
            ..fails()
        },
        Facts {
            workflows: Err("no answer"),
            ..fails()
        },
        Facts {
            contents: RefCell::new(Err("no answer")),
            ..fails()
        },
    ] {
        assert_refused(&facts, "no answer");
    }
}

/// Somebody else can delete it at any moment, also while its worktrees are read.
#[test]
fn a_project_that_is_gone_is_told() {
    let text = "Nothing was deleted. That project is no longer there.";
    for projects in [vec![None], vec![Some(mobile()), None]] {
        let facts = Facts {
            projects: RefCell::new(projects),
            ..Facts::default()
        };
        assert_eq!(described(&facts).unwrap_err(), text);
    }
}

#[test]
fn the_question_says_what_goes_and_what_stays() {
    let facts = Facts {
        worktrees_of_tasks: Ok(vec!["/w/1"]),
        checkouts: Ok(vec![("/w/1", CheckoutLoss::Nothing)]),
        contents: RefCell::new(Ok(ProjectContents {
            board_ids: ids(&["board"]),
            task_ids: ids(&["task-2", "task-1"]),
            backlog_ids: ids(&["later"]),
        })),
        ..Facts::default()
    };
    let deed = described(&facts).unwrap();
    assert_eq!(
        deed.question,
        "This deletes the project \"mobile\" at /projects/mobile, with its 1 board, 2 tasks, 1 backlog item, \
         1 worktree. The repository and its branches stay.\nDo you want to delete it?"
    );
    assert_a_yes_is_enough(&deed);
    assert_eq!(deed.verb, DeedVerb::Delete);
    assert_eq!(deed.subject, "project:mobile-id");
    assert_eq!(
        deed.key,
        "project:mobile-id\nmobile\n/projects/mobile\nboard\ntask-1\ntask-2\nlater\n/w/1"
    );
    let project = NamedInQuestion::Project {
        name: "mobile".to_owned(),
    };
    let folder = NamedInQuestion::Folder {
        path: "/projects/mobile".to_owned(),
    };
    assert_eq!((deed.done_to, deed.also_named), (project, vec![folder]));
    assert_eq!(*facts.asked.borrow(), ["checkouts [\"/w/1\"]"]);
}

/// An empty backlog is no news.
#[test]
fn the_question_of_an_empty_project_names_no_backlog() {
    let question = described(&Facts::default()).unwrap().question;
    let counts = "with its 1 board, 0 tasks, 0 worktrees. The repository";
    assert!(question.contains(counts), "{question}");
}

/// On this computer there are only stand-ins for its worktrees, so they are counted and not looked at.
#[test]
fn the_worktrees_of_a_host_are_only_counted() {
    let mut project = mobile();
    project["remote"] = json!({ "hostId": "host-1", "path": "/home/dev/mobile" });
    let facts = Facts {
        projects: RefCell::new(vec![Some(project)]),
        worktrees_of_tasks: Ok(vec!["/w/6"]),
        checkouts: Err("nobody asks"),
        ..Facts::default()
    };
    assert_eq!(
        described(&facts).unwrap().question,
        "This deletes the project \"mobile\" at /home/dev/mobile, with its 1 board, 0 tasks. On the host, the \
         repository, its branches and 1 worktree stay.\nDo you want to delete it?"
    );
    assert!(facts.asked.borrow().is_empty());
}

#[test]
fn what_the_user_agreed_to_is_deleted() {
    for left in [None, Some("/projects/mobile/.kangentic")] {
        let facts = Facts {
            deleted: Ok(left),
            ..Facts::default()
        };
        let agreed = described(&facts).unwrap().key;
        let gone = DeletedProject {
            name: "mobile".to_owned(),
            folder_left: left.map(str::to_owned),
        };
        assert_eq!(deleted(&facts, &agreed).unwrap(), Acted::Done(gone));
        assert_eq!(facts.asked.borrow().last().unwrap(), "delete mobile-id");
    }
    let facts = Facts {
        deleted: Err("disk I/O error"),
        ..Facts::default()
    };
    let agreed = described(&facts).unwrap().key;
    assert_eq!(deleted(&facts, &agreed).unwrap_err(), "disk I/O error");
}

/// The same number of tasks can be other tasks, so the ids are compared.
#[test]
fn another_task_than_the_user_agreed_to_is_a_new_question() {
    let facts = Facts::default();
    let holds = |task: &str| {
        *facts.contents.borrow_mut() = Ok(ProjectContents {
            task_ids: ids(&[task]),
            ..ProjectContents::default()
        });
    };
    holds("old");
    let agreed = described(&facts).unwrap().key;
    holds("new");
    let now = described(&facts).unwrap();
    assert_eq!(deleted(&facts, &agreed).unwrap(), Acted::Changed(now));
    let asked = facts.asked.borrow();
    assert!(!asked.contains(&"delete mobile-id".to_owned()));
}

/// Reading the worktrees takes a while, so whether something runs is asked after it.
#[test]
fn an_agent_that_starts_while_the_worktrees_are_read_keeps_its_project() {
    let agreed = described(&Facts::default()).unwrap().key;
    let facts = Facts {
        starts_meanwhile: true,
        ..Facts::default()
    };
    let refused = deleted(&facts, &agreed).unwrap_err();
    assert!(refused.contains("is running in \"mobile\""), "{refused}");
    assert_eq!(*facts.asked.borrow(), ["checkouts []"]);
}

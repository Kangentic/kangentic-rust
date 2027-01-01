//! Which page a tool call means, and what the agent reads when it means none.

use kangentic_shared_domain::browser::{
    is_command_terminal_browser_owner, is_design_agent_browser_owner,
};
use kangentic_shared_domain::js;

use crate::registry::surface_reach::{caller_may_reach_surface, foreign_surface_detail};
use crate::registry::{BrowserPaneEntry, BrowserSurfaceKind, PaneUnregisterReason, RetiredSurface};

const FOREIGN_PROJECT_HINT: &str = "The kangentic_browser_* tools only drive Browser panes in your own project. Call \
     kangentic_browser_list_panes to see the panes you can drive.";

const NO_PANE_OPEN_HINT: &str = "Call kangentic_browser_open_pane with a url, a purpose and a reason to open and load \
     your own browser, then retry.";

/// What a call named. An empty text counts as nothing named.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TargetSelector {
    /// A page's handle.
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    /// The caller's project. `None` reaches every project, which only the app itself and a close that asked
    /// for it may do.
    pub project_id: Option<String>,
    pub caller_session_id: Option<String>,
    /// The caller's owner key: a task, a Command Terminal or a Design agent.
    pub caller_task_id: Option<String>,
}

/// Why a call reaches no page.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{detail}")]
pub struct TargetRefusal {
    /// `no-pane-open`, `multiple-panes`, `foreign-project`, `foreign-surface`, `surface-gone` or
    /// `pane-destroyed`.
    pub kind: &'static str,
    pub detail: String,
    pub candidates: Vec<BrowserPaneEntry>,
}

impl TargetRefusal {
    pub(crate) fn new(kind: &'static str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            candidates: Vec::new(),
        }
    }

    fn several(detail: String, candidates: &[&BrowserPaneEntry]) -> Self {
        Self {
            kind: "multiple-panes",
            detail,
            candidates: candidates.iter().map(|entry| (*entry).clone()).collect(),
        }
    }
}

const fn retired_words(reason: PaneUnregisterReason) -> &'static str {
    match reason {
        PaneUnregisterReason::RendererUnmount | PaneUnregisterReason::GuestDestroyed => {
            "its pane unmounted (the task window was dropped, the pane was closed, or the app reloaded)"
        }
        PaneUnregisterReason::PageClosed => "the page closed itself (window.close())",
        PaneUnregisterReason::LaneDestroyed => "the lane was closed",
        PaneUnregisterReason::SelfHealDeadGuest => "its tab was destroyed",
        PaneUnregisterReason::UserClosed => "the user closed the browser",
        PaneUnregisterReason::IdleClosed => "it was closed after 30 minutes unused",
    }
}

/// The panes alone when there is one, else the hidden windows. A pane that comes back registers before the
/// hidden page it replaces is closed, so a task can have both for a moment.
fn best_ranked<'a>(entries: &[&'a BrowserPaneEntry]) -> Vec<&'a BrowserPaneEntry> {
    let of_kind = |kind| -> Vec<_> {
        entries
            .iter()
            .copied()
            .filter(|entry| entry.kind == kind)
            .collect()
    };
    let panes = of_kind(BrowserSurfaceKind::Pane);
    if panes.is_empty() {
        of_kind(BrowserSurfaceKind::Lane)
    } else {
        panes
    }
}

fn owner_phrase(owner: &str) -> String {
    if is_command_terminal_browser_owner(owner) {
        "your Command Terminal".to_owned()
    } else if is_design_agent_browser_owner(owner) {
        "you, the Design agent".to_owned()
    } else {
        format!("your own task {owner}")
    }
}

pub(crate) fn surface_owner_phrase(owner: &str) -> String {
    if is_command_terminal_browser_owner(owner) {
        "a Command Terminal's".to_owned()
    } else if is_design_agent_browser_owner(owner) {
        "a Design agent's hidden page".to_owned()
    } else {
        format!("task {owner}")
    }
}

fn describe_surface(entry: &BrowserPaneEntry) -> String {
    match entry.kind {
        BrowserSurfaceKind::Pane => format!("{} (pane)", entry.session_id),
        BrowserSurfaceKind::Lane => format!("{} (offscreen surface)", entry.session_id),
    }
}

fn describe_all(entries: &[&BrowserPaneEntry]) -> String {
    let named: Vec<_> = entries
        .iter()
        .map(|entry| describe_surface(entry))
        .collect();
    named.join(", ")
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a time in the app's life is far below 2^52 ms"
)]
fn format_elapsed(milliseconds: i64) -> String {
    let milliseconds = milliseconds.max(0);
    let seconds = js::round(milliseconds as f64 / 1000.0);
    if seconds < 60.0 {
        return format!("{seconds}s");
    }
    let minutes = js::round(seconds / 60.0);
    if minutes < 60.0 {
        return format!("{minutes}m");
    }
    format!("{}h", js::round(minutes / 60.0))
}

fn in_scope(entry_project: Option<&str>, scope: Option<&str>) -> bool {
    scope.is_none() || entry_project == scope
}

fn given(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|value| !value.is_empty())
}

/// The pages there are, and the ones that went, as they stood when the call came.
pub(crate) struct Surfaces<'a> {
    pub open: &'a [BrowserPaneEntry],
    /// The oldest first.
    pub retired: &'a [RetiredSurface],
    pub now: i64,
    pub live_url: &'a dyn Fn(&BrowserPaneEntry) -> Option<String>,
}

impl Surfaces<'_> {
    pub fn resolve(&self, selector: &TargetSelector) -> Result<&BrowserPaneEntry, TargetRefusal> {
        let scope = selector.project_id.as_deref();
        let caller = selector.caller_task_id.as_deref();
        if let Some(handle) = given(selector.session_id.as_ref()) {
            let Some(entry) = self.open.iter().find(|entry| entry.session_id == handle) else {
                return Err(self.missing_handle(handle, selector));
            };
            if !in_scope(entry.project_id.as_deref(), scope) {
                return Err(TargetRefusal::new(
                    "foreign-project",
                    format!(
                        "Surface {handle} belongs to a different project than this connection. {FOREIGN_PROJECT_HINT}"
                    ),
                ));
            }
            if !caller_may_reach_surface(caller, &entry.task_id) {
                return Err(TargetRefusal::new(
                    "foreign-surface",
                    foreign_surface_detail(caller),
                ));
            }
            return Ok(entry);
        }
        if let Some(task) = given(selector.task_id.as_ref()) {
            return self.of_task(task, scope, caller);
        }

        let mut reachable = Vec::new();
        let mut unattributed = 0;
        for entry in self.open {
            if !caller_may_reach_surface(caller, &entry.task_id) {
                continue;
            }
            if in_scope(entry.project_id.as_deref(), scope) {
                reachable.push(entry);
            } else if entry.project_id.is_none() {
                unattributed += 1;
            }
        }
        if let Some(caller) = given(selector.caller_task_id.as_ref()) {
            return self.own_surface(caller, scope, &reachable);
        }
        if let Some(session) = given(selector.caller_session_id.as_ref()) {
            let of_session: Vec<_> = reachable
                .iter()
                .copied()
                .filter(|entry| entry.owner_session_id.as_deref() == Some(session))
                .collect();
            let own = best_ranked(&of_session);
            match own.as_slice() {
                [] => {}
                [entry] => return Ok(entry),
                several => {
                    return Err(TargetRefusal::several(
                        format!(
                            "{} Browser surfaces belong to your session. Pass one of their handles as sessionId to \
                             choose: {}.",
                            several.len(),
                            describe_all(several)
                        ),
                        several,
                    ));
                }
            }
        }
        only_surface(&reachable, scope, unattributed)
    }

    fn of_task(
        &self,
        task: &str,
        scope: Option<&str>,
        caller: Option<&str>,
    ) -> Result<&BrowserPaneEntry, TargetRefusal> {
        if !caller_may_reach_surface(caller, task) {
            return Err(TargetRefusal::new(
                "foreign-surface",
                foreign_surface_detail(caller),
            ));
        }
        let anywhere: Vec<_> = self
            .open
            .iter()
            .filter(|entry| entry.task_id == task)
            .collect();
        let matches: Vec<_> = anywhere
            .iter()
            .copied()
            .filter(|entry| in_scope(entry.project_id.as_deref(), scope))
            .collect();
        match best_ranked(&matches).as_slice() {
            [entry] => Ok(entry),
            [] if anywhere.is_empty() => Err(TargetRefusal::new(
                "no-pane-open",
                format!("No Browser pane is open for task {task}. {NO_PANE_OPEN_HINT}"),
            )),
            [] => Err(TargetRefusal::new(
                "foreign-project",
                format!(
                    "Task {task} has a Browser pane open in a different project. {FOREIGN_PROJECT_HINT}"
                ),
            )),
            _ => Err(TargetRefusal::several(
                format!(
                    "{} Browser surfaces match task {task}. Pass one of their handles as sessionId to disambiguate: {}.",
                    matches.len(),
                    describe_all(&matches)
                ),
                &matches,
            )),
        }
    }

    /// A caller with an owner key gets that owner's page and never another's, however few there are.
    fn own_surface<'a>(
        &self,
        caller: &str,
        scope: Option<&str>,
        reachable: &[&'a BrowserPaneEntry],
    ) -> Result<&'a BrowserPaneEntry, TargetRefusal> {
        let own: Vec<_> = reachable
            .iter()
            .copied()
            .filter(|entry| entry.task_id == caller)
            .collect();
        match best_ranked(&own).as_slice() {
            [entry] => return Ok(entry),
            [] => {}
            _ => {
                return Err(TargetRefusal::several(
                    format!(
                        "{} Browser surfaces belong to {}. Pass one of their handles as sessionId to choose: {}.",
                        own.len(),
                        owner_phrase(caller),
                        describe_all(&own)
                    ),
                    &own,
                ));
            }
        }
        let others = match reachable.len() {
            0 => String::new(),
            1 => {
                " 1 Browser pane open in this project belongs to another task or terminal and is never used \
                  implicitly; pass its handle from kangentic_browser_list_panes to drive it."
                    .to_owned()
            }
            count => format!(
                " {count} Browser panes open in this project belong to other tasks or terminals and are never used \
                 implicitly; pass a handle from kangentic_browser_list_panes to drive one."
            ),
        };
        let has_unattributed = self
            .open
            .iter()
            .any(|entry| entry.task_id == caller && entry.project_id.is_none());
        let unattributed = if has_unattributed {
            " You have a registered Browser pane with no project recorded, which a scoped caller cannot use. Close \
             and reopen it so it registers against this project."
        } else {
            ""
        };
        let last = self
            .retired
            .iter()
            .rev()
            .find(|surface| surface.task_id == caller);
        let was_idle = last.is_some_and(|last| {
            last.reason == PaneUnregisterReason::IdleClosed
                && in_scope(last.project_id.as_deref(), scope)
        });
        let closed_idle = if was_idle {
            format!(
                " The last one is gone: {}. open_pane with no url reopens its address on a fresh page.",
                retired_words(PaneUnregisterReason::IdleClosed)
            )
        } else {
            String::new()
        };
        Err(TargetRefusal::new(
            "no-pane-open",
            format!(
                "No Browser surface is open for {}.{closed_idle} {NO_PANE_OPEN_HINT}{others}{unattributed}",
                owner_phrase(caller)
            ),
        ))
    }

    /// A handle that names no page: one that is gone, or one that never was.
    fn missing_handle(&self, handle: &str, selector: &TargetSelector) -> TargetRefusal {
        let caller = selector.caller_task_id.as_deref();
        let scope = selector.project_id.as_deref();
        let current = self.current_surfaces(selector);
        let Some(retired) = self
            .retired
            .iter()
            .rev()
            .find(|surface| surface.handle == handle)
        else {
            return TargetRefusal::new(
                "no-pane-open",
                format!(
                    "\"{handle}\" is not a browser surface handle. Handles look like pane_xxxxxxxx or lane_xxxxxxxx \
                     and come from kangentic_browser_open_pane or kangentic_browser_list_panes; a Kangentic session \
                     id is not one. {current}"
                ),
            );
        };
        if !in_scope(retired.project_id.as_deref(), scope) {
            return TargetRefusal::new(
                "foreign-project",
                format!(
                    "Surface {handle} belonged to a different project than this connection. {FOREIGN_PROJECT_HINT}"
                ),
            );
        }
        if !caller_may_reach_surface(caller, &retired.task_id) {
            return TargetRefusal::new("foreign-surface", foreign_surface_detail(caller));
        }
        // The original loads a new page each time.
        if let Some(now) = self.open.iter().find(|entry| entry.guest == retired.guest) {
            return TargetRefusal::new(
                "surface-gone",
                format!(
                    "Browser surface {handle} has another handle now, because its page moved. The page did not reload, \
                     so its document, sessionStorage and in-memory state are still there. It is {}. Pass that handle \
                     as sessionId from now on.",
                    describe_surface(now)
                ),
            );
        }
        let (owner, jar) = if is_command_terminal_browser_owner(&retired.task_id) {
            (
                "a Command Terminal".to_owned(),
                "every Command Terminal of a project shares the project's terminals jar",
            )
        } else if is_design_agent_browser_owner(&retired.task_id) {
            (
                "the Design agent".to_owned(),
                "a Design agent's page shares the jar of the task it draws for",
            )
        } else {
            (
                format!("task {}", retired.task_id),
                "every surface of a task shares the task's jar",
            )
        };
        TargetRefusal::new(
            "surface-gone",
            format!(
                "Browser surface {handle} (a {} for {owner}) is gone: {} {} ago. Its per-tab state (sessionStorage, \
                 in-memory app state, an unsaved form) did not carry over to any other surface; cookies and \
                 localStorage did, because {jar}. {current}",
                retired.kind.as_str(),
                retired_words(retired.reason),
                format_elapsed(self.now - retired.retired_at),
            ),
        )
    }

    /// What the caller has now, for one who named a page that is gone.
    fn current_surfaces(&self, selector: &TargetSelector) -> String {
        let Some(caller) = given(selector.caller_task_id.as_ref()) else {
            return "This connection is not bound to a task or Command Terminal. Call kangentic_browser_list_panes to \
                    see the surfaces in this project and pass one of their handles as sessionId."
                .to_owned();
        };
        let scope = selector.project_id.as_deref();
        let mut surfaces: Vec<_> = self
            .open
            .iter()
            .filter(|entry| entry.task_id == caller && in_scope(entry.project_id.as_deref(), scope))
            .collect();
        surfaces.sort_by_key(|entry| entry.kind);
        let owner = if is_command_terminal_browser_owner(caller) {
            "Your Command Terminal"
        } else if is_design_agent_browser_owner(caller) {
            "Your Design agent session"
        } else {
            "Your task"
        };
        let named: Vec<_> = surfaces
            .iter()
            .map(|entry| {
                let url = (self.live_url)(entry);
                format!(
                    "{} at {}",
                    describe_surface(entry),
                    url.as_deref().unwrap_or("no URL yet")
                )
            })
            .collect();
        match named.as_slice() {
            [] => format!(
                "{owner} has no Browser surface open now. Call kangentic_browser_open_pane with a url, a purpose and \
                 a reason to open one, then pass the handle it returns as sessionId (or omit sessionId to use it)."
            ),
            [one] => format!(
                "{owner}'s current surface is {one}. Pass it as sessionId, or omit sessionId to use it; redo any \
                 per-tab setup it needs."
            ),
            several => format!(
                "{owner}'s current surfaces are {}. Pass one of them as sessionId (omitting sessionId uses the \
                 first); redo any per-tab setup it needs.",
                several.join("; ")
            ),
        }
    }
}

/// For a caller with no page of its own: the only page in reach, if there is just one.
fn only_surface<'a>(
    reachable: &[&'a BrowserPaneEntry],
    scope: Option<&str>,
    unattributed: usize,
) -> Result<&'a BrowserPaneEntry, TargetRefusal> {
    match reachable {
        [entry] => Ok(entry),
        [] => {
            let whose = if scope.is_none() {
                "any task"
            } else {
                "this project"
            };
            let skipped = match unattributed {
                0 => String::new(),
                1 => " 1 registered Browser pane has no project recorded and was skipped. Close and reopen it so it \
                      registers against this project."
                    .to_owned(),
                count => format!(
                    " {count} registered Browser panes have no project recorded and were skipped. Close and reopen \
                     them so they register against this project."
                ),
            };
            Err(TargetRefusal::new(
                "no-pane-open",
                format!("No Browser pane is open in {whose}. {NO_PANE_OPEN_HINT}{skipped}"),
            ))
        }
        several => {
            let whose = if scope.is_none() {
                ""
            } else {
                " in this project"
            };
            Err(TargetRefusal::several(
                format!(
                    "{} Browser panes are open{whose}. Pass a sessionId or taskId to choose one. Use \
                     kangentic_browser_list_panes to list them.",
                    several.len()
                ),
                several,
            ))
        }
    }
}

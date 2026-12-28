//! The workflows and the page that lists them.

use kangentic_shared_types::{
    PlanApproval, Workflow, WorkflowAgentStatus, WorkflowCanvasPosition, WorkflowDeleteOptions,
    WorkflowDeleteReport, WorkflowDetail, WorkflowJoinCandidate, WorkflowListEntry,
    WorkflowPauseReport, WorkflowResumeReport, WorkflowStartReport, WorkflowSummary,
    WorkflowSupersession, WorkflowTaskInput,
};
use kangentic_ui_stores::window::Answer;
use kangentic_ui_stores::workflows::{
    BlockerCard, TerminalGrid, WorkflowTaskEdit, WorkflowWindow, WorkflowsState, summary_of,
};
use kangentic_ui_stores::workflows_page::WorkflowsPageWindow;
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, now, rows_since};
use crate::recorded;
use crate::stage::Stage;

fn grid(given: &Arguments) -> Option<TerminalGrid> {
    let given: Option<Value> = given.at(0);
    given.map(|grid| {
        let cells = |name: &str| grid[name].as_u64().unwrap().try_into().unwrap();
        TerminalGrid {
            cols: cells("cols"),
            rows: cells("rows"),
        }
    })
}

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    act_on_workflows(stage, name, given)
        .or_else(|| change_open_workflow(stage, name, given))
        .or_else(|| change_any_workflow(stage, name, given))
        .or_else(|| act_on_page(stage, name, given))
}

fn act_on_workflows(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let (workflows, watches) = (&stage.workflows, &stage.watches);
    Some(match name {
        "workflows.loadWorkflows" => later(workflows.load_workflows()),
        "workflows.loadAllWorkflows" => later(workflows.load_all_workflows()),
        "workflows.loadHomeSummaries" => later(workflows.load_home_summaries(given.at(0))),
        "workflows.loadDetail" => later(workflows.load_detail()),
        "workflows.selectWorkflow" => nothing(workflows.select_workflow(
            given.maybe_text(0),
            given.maybe_text(1),
            given.maybe_text(2),
        )),
        "workflows.selectTask" => {
            nothing(workflows.set(|state| state.select_task(given.maybe_text(0))))
        }
        "workflows.summaryOf" => {
            let state = workflows.get();
            now(summary_of(&state.entries, given.maybe_text(0))
                .map(|summary| &summary.workflow.title))
        }
        "workflows.handleChanged" => nothing(workflows.handle_changed(&given.at(0))),
        "workflows.showLinks" => {
            later(workflows.show_links(given.text(0), given.text(1), given.text(2)))
        }
        "workflows.previewLinks" => {
            later(workflows.preview_links(given.text(0), given.text(1), given.text(2)))
        }
        "workflows.endPreview" => nothing(workflows.end_preview(given.text(0))),
        "workflows.clearLinks" => nothing(workflows.clear_links()),
        "workflows.watch" => {
            let watch = workflows.watch_detail(given.text(0), given.text(1));
            nothing(watches.borrow_mut().push(watch))
        }
        "workflows.endWatch" => {
            let watch = watches.borrow_mut().remove(0);
            nothing(drop(watch))
        }
        "workflows.loadWatchedDetails" => later(workflows.load_watched_details()),
        "workflows.openAgent" => later(workflows.open_agent(grid(given))),
        "workflows.resumeAgent" => later(workflows.resume_agent(grid(given))),
        "workflows.pauseAgent" => later(workflows.pause_agent()),
        "workflows.clearAgentRefusal" => {
            nothing(workflows.set(|state| state.clear_agent_refusal(given.text(0))))
        }
        "workflows.setAgentPaneSessionId" => {
            nothing(workflows.set(|state| state.set_agent_pane_session_id(given.maybe_text(0))))
        }
        "workflows.setAgentPaneCollapsed" => {
            nothing(workflows.set(|state| state.set_agent_pane_collapsed(given.flag(0))))
        }
        _ => return None,
    })
}

fn change_open_workflow(
    Stage { workflows, .. }: &Stage,
    name: &str,
    given: &Arguments,
) -> Option<Gave> {
    let key = given.maybe_text(0).unwrap_or_default();
    Some(match name {
        "workflows.createWorkflow" => later(workflows.create_workflow(key, given.maybe_text(1))),
        "workflows.renameWorkflow" => later(workflows.rename_workflow(key)),
        "workflows.deleteWorkflow" => {
            let options: Option<WorkflowDeleteOptions> = given.at(0);
            later(workflows.delete_workflow(options.as_ref()))
        }
        "workflows.startWorkflow" => later(workflows.start_workflow(&given.at::<Vec<_>>(0))),
        "workflows.pauseWorkflow" => later(workflows.pause_workflow()),
        "workflows.resumeWorkflow" => later(workflows.resume_workflow()),
        "workflows.addTask" => later(workflows.add_task(&given.at(0))),
        "workflows.updateTask" => later(workflows.update_task(key, &given.at(1))),
        "workflows.removeTask" => later(workflows.remove_task(key)),
        "workflows.setLink" => later(workflows.set_link(key, given.text(1), given.flag(2))),
        "workflows.setRoute" => later(workflows.set_route(key, &given.at::<Vec<_>>(1))),
        "workflows.setWait" => later(workflows.set_wait(key, &given.at::<Vec<_>>(1))),
        "workflows.setTaskPlanApproval" => {
            later(workflows.set_task_plan_approval(key, given.at(1)))
        }
        "workflows.setPositions" => {
            let positions: Option<Vec<WorkflowCanvasPosition>> = given.at(0);
            later(workflows.set_positions(positions.as_deref()))
        }
        _ => return None,
    })
}

fn change_any_workflow(
    Stage { workflows, .. }: &Stage,
    name: &str,
    given: &Arguments,
) -> Option<Gave> {
    let text = |index| given.maybe_text(index).unwrap_or_default();
    let (project, id, key) = (text(0), text(1), text(2));
    Some(match name {
        "workflows.listJoinCandidates" => later(workflows.list_join_candidates(project, id, key)),
        "workflows.addCardBlockerIn" => {
            let card: Value = given.at(3);
            let card = BlockerCard {
                project_id: card["projectId"].as_str().unwrap().to_owned(),
                task_id: card["taskId"].as_str().unwrap().to_owned(),
            };
            later(workflows.add_card_blocker_in(project, id, key, &card))
        }
        "workflows.setLinkIn" => {
            later(workflows.set_link_in(project, id, key, text(3), given.flag(4)))
        }
        "workflows.setRouteIn" => {
            later(workflows.set_route_in(project, id, key, &given.at::<Vec<_>>(3)))
        }
        "workflows.setWaitIn" => {
            later(workflows.set_wait_in(project, id, key, &given.at::<Vec<_>>(3)))
        }
        "workflows.setTaskPlanApprovalIn" => {
            later(workflows.set_task_plan_approval_in(project, id, key, given.at(3)))
        }
        "workflows.removeTaskIn" => later(workflows.remove_task_in(project, id, key)),
        "workflows.setPositionsIn" => later(workflows.set_positions_in(
            project,
            id,
            &given.at::<Vec<WorkflowCanvasPosition>>(2),
        )),
        _ => return None,
    })
}

fn act_on_page(
    Stage { workflows_page, .. }: &Stage,
    name: &str,
    given: &Arguments,
) -> Option<Gave> {
    Some(match name {
        "workflowsPage.open" => nothing(workflows_page.open()),
        "workflowsPage.close" => nothing(workflows_page.close()),
        "workflowsPage.showList" => nothing(workflows_page.show_list()),
        "workflowsPage.openWorkflow" => nothing(workflows_page.open_workflow(
            given.text(0),
            given.text(1),
            given.maybe_text(2),
            given.at(3),
        )),
        "workflowsPage.toggleFromRail" => nothing(workflows_page.toggle_from_rail()),
        _ => return None,
    })
}

pub fn workflow_rows(now: &WorkflowsState, before: &WorkflowsState, field: &str) -> Option<Value> {
    (field == "entries").then(|| {
        rows_since(&now.entries, &before.entries, |entry| {
            &entry.home_project_id
        })
    })
}

recorded! {
    workflows "workflows",
    workflows_page "workflows-page",
}

impl WorkflowWindow for FakeWindow {
    fn list_workflows(&self, project_id: &str) -> Answer<Vec<WorkflowSummary>> {
        self.call("workflows.list", vec![json!(project_id)])
    }

    fn list_all_workflows(&self) -> Answer<Vec<WorkflowListEntry>> {
        self.call("workflows.listAll", Vec::new())
    }

    fn list_supersessions(&self, project_id: &str) -> Answer<Vec<WorkflowSupersession>> {
        self.call("workflows.listSupersessions", vec![json!(project_id)])
    }

    fn workflow_detail(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowDetail> {
        self.call("workflows.get", vec![json!(project_id), json!(workflow_id)])
    }

    fn create_workflow(&self, project_id: &str, source_task_id: Option<&str>) -> Answer<Workflow> {
        self.call_with_null(
            "workflows.create",
            vec![json!(project_id), json!(source_task_id)],
        )
    }

    fn rename_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        title: &str,
    ) -> Answer<Workflow> {
        self.call(
            "workflows.rename",
            vec![json!(project_id), json!(workflow_id), json!(title)],
        )
    }

    fn delete_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        options: Option<&WorkflowDeleteOptions>,
    ) -> Answer<WorkflowDeleteReport> {
        self.call(
            "workflows.delete",
            vec![json!(project_id), json!(workflow_id), json!(options)],
        )
    }

    fn start_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        reset_task_ids: &[String],
    ) -> Answer<WorkflowStartReport> {
        self.call(
            "workflows.start",
            vec![json!(project_id), json!(workflow_id), json!(reset_task_ids)],
        )
    }

    fn pause_workflow(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowPauseReport> {
        self.call(
            "workflows.pause",
            vec![json!(project_id), json!(workflow_id)],
        )
    }

    fn resume_workflow(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowResumeReport> {
        self.call(
            "workflows.resume",
            vec![json!(project_id), json!(workflow_id)],
        )
    }

    fn add_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        input: &WorkflowTaskInput,
    ) -> Answer<String> {
        self.call(
            "workflows.addTask",
            vec![json!(project_id), json!(workflow_id), json!(input)],
        )
    }

    fn update_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        edit: &WorkflowTaskEdit,
    ) -> Answer<()> {
        self.call(
            "workflows.updateTask",
            vec![
                json!(project_id),
                json!(workflow_id),
                json!(key),
                json!(edit),
            ],
        )
    }

    fn remove_workflow_task(&self, project_id: &str, workflow_id: &str, key: &str) -> Answer<()> {
        self.call(
            "workflows.removeTask",
            vec![json!(project_id), json!(workflow_id), json!(key)],
        )
    }

    fn set_workflow_link(
        &self,
        project_id: &str,
        workflow_id: &str,
        blocker_key: &str,
        blocked_key: &str,
        linked: bool,
    ) -> Answer<()> {
        let given = json!([project_id, workflow_id, blocker_key, blocked_key, linked]);
        self.call("workflows.setLink", given.as_array().unwrap().clone())
    }

    fn list_join_candidates(
        &self,
        project_id: &str,
        workflow_id: &str,
        board_project_id: &str,
    ) -> Answer<Vec<WorkflowJoinCandidate>> {
        self.call(
            "workflows.listJoinCandidates",
            vec![
                json!(project_id),
                json!(workflow_id),
                json!(board_project_id),
            ],
        )
    }

    fn add_card_blocker(
        &self,
        project_id: &str,
        workflow_id: &str,
        blocked_key: &str,
        card: &BlockerCard,
    ) -> Answer<()> {
        let given = json!([
            project_id,
            workflow_id,
            blocked_key,
            card.project_id,
            card.task_id
        ]);
        self.call(
            "workflows.addCardBlocker",
            given.as_array().unwrap().clone(),
        )
    }

    fn set_workflow_route(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Answer<()> {
        let given = json!([project_id, workflow_id, key, swimlane_ids]);
        self.call("workflows.setRoute", given.as_array().unwrap().clone())
    }

    fn set_workflow_wait(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Answer<()> {
        let given = json!([project_id, workflow_id, key, swimlane_ids]);
        self.call("workflows.setWait", given.as_array().unwrap().clone())
    }

    fn set_task_plan_approval(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Answer<()> {
        let given = json!([project_id, workflow_id, key, plan_approval]);
        self.call_with_null(
            "workflows.setTaskPlanApproval",
            given.as_array().unwrap().clone(),
        )
    }

    fn set_workflow_positions(
        &self,
        project_id: &str,
        workflow_id: &str,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Answer<()> {
        self.call_with_null(
            "workflows.setPositions",
            vec![json!(project_id), json!(workflow_id), json!(positions)],
        )
    }

    fn open_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        let (cols, rows) = (grid.map(|grid| grid.cols), grid.map(|grid| grid.rows));
        self.call(
            "workflows.agentOpen",
            vec![
                json!(project_id),
                json!(workflow_id),
                json!(cols),
                json!(rows),
            ],
        )
    }

    fn resume_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        let (cols, rows) = (grid.map(|grid| grid.cols), grid.map(|grid| grid.rows));
        self.call(
            "workflows.agentResume",
            vec![
                json!(project_id),
                json!(workflow_id),
                json!(cols),
                json!(rows),
            ],
        )
    }

    fn pause_workflow_agent(&self, project_id: &str, workflow_id: &str) -> Answer<()> {
        self.call(
            "workflows.agentPause",
            vec![json!(project_id), json!(workflow_id)],
        )
    }
}

impl WorkflowsPageWindow for FakeWindow {
    fn close_workflow_windows(&self) {
        self.log.borrow_mut().push(json!(["close windows"]));
    }

    fn focus_workflows_pop_out(&self) -> Answer<()> {
        self.call("popOut.focus", vec![json!("workflows"), json!({})])
    }
}

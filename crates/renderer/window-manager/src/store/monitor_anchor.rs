//! What names a task in a layer that shows more than one project: `project:task`.

#[must_use]
pub fn monitor_detail_anchor(project_id: &str, task_id: &str) -> String {
    format!("{project_id}:{task_id}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorAnchor<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
}

#[must_use]
pub fn parse_monitor_anchor(anchor: &str) -> Option<MonitorAnchor<'_>> {
    let (project_id, task_id) = anchor.split_once(':')?;
    (!project_id.is_empty()).then_some(MonitorAnchor {
        project_id,
        task_id,
    })
}

/// The task of an anchor. One without a project is the task itself.
#[must_use]
pub fn monitor_anchor_to_task_id(anchor: &str) -> &str {
    parse_monitor_anchor(anchor).map_or(anchor, |parsed| parsed.task_id)
}

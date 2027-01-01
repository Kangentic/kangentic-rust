//! Which project to show when the open one is gone.

use std::cmp::Ordering;

use kangentic_shared_domain::js;
use kangentic_shared_types::Project;

/// The project opened last, but for the one that is gone. The first of two opened at the same time.
#[must_use]
pub fn next_project_to_open<'a>(
    projects: &'a [Project],
    gone_project_id: Option<&str>,
) -> Option<&'a Project> {
    let mut left = projects
        .iter()
        .filter(|project| Some(project.id.as_str()) != gone_project_id);
    let first = left.next()?;
    Some(left.fold(first, |best, project| {
        match js::compare_units(&project.last_opened, &best.last_opened) {
            Ordering::Greater => project,
            _ => best,
        }
    }))
}

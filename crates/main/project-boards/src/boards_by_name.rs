//! Which project has a board of a given name, for an agent that named one (`boards-by-name.ts` of 0.77.0).
//!
//! A project that never had a second board has no named one, so "Default" is not found in every project at once.

use kangentic_shared_domain::project_boards::{FIRST_BOARD_NAME, is_same_board_name};
use kangentic_shared_types::Project;
use rusqlite::Connection;

use crate::tracker::read_board_rows;

/// A board as an agent names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedBoard {
    pub id: String,
    pub name: String,
}

/// A project's boards, in their order, when an agent has to say which one it means. Empty when there is only one and
/// nobody named it, for a database from before boards, and for one without a home board.
///
/// # Errors
/// When `SQLite` fails.
pub fn named_boards(connection: &Connection) -> rusqlite::Result<Vec<NamedBoard>> {
    let rows = read_board_rows(connection)?;
    if !rows.iter().any(|(.., is_home)| *is_home) {
        return Ok(Vec::new());
    }
    if let [(_, None, _)] = rows.as_slice() {
        return Ok(Vec::new());
    }
    let boards = rows.into_iter().map(|(id, name, _)| NamedBoard {
        id,
        name: name.unwrap_or_else(|| FIRST_BOARD_NAME.to_owned()),
    });
    Ok(boards.collect())
}

/// A board of the name a caller gave, in a project it did not name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardElsewhere {
    pub project_id: String,
    pub project_name: String,
    /// Another project has the same name, so only the id reaches this one.
    pub is_project_name_shared: bool,
    pub board_name: String,
}

/// Every board of this name. `projects` are all there are, and `except` is the one the caller already looked in.
pub fn find_boards_named(
    projects: &[Project],
    name: &str,
    except: Option<&str>,
    boards_of: impl Fn(&Project) -> Vec<NamedBoard>,
) -> Vec<BoardElsewhere> {
    let others = projects
        .iter()
        .filter(|project| Some(project.id.as_str()) != except);
    let found = others.flat_map(|project| {
        let boards = boards_of(project).into_iter();
        let boards = boards.filter(|board| is_same_board_name(&board.name, name));
        boards.map(|board| BoardElsewhere {
            project_id: project.id.clone(),
            project_name: project.name.clone(),
            is_project_name_shared: is_name_shared(project, projects),
            board_name: board.name,
        })
    });
    found.collect()
}

/// Whether another project has this one's name, the way a `project` argument is compared.
#[must_use]
pub fn is_name_shared(project: &Project, projects: &[Project]) -> bool {
    let name = project.name.to_lowercase();
    let mut others = projects.iter().filter(|other| other.id != project.id);
    others.any(|other| other.name.to_lowercase() == name)
}

/// The exact arguments that reach these boards. Ids once a name is not enough.
#[must_use]
pub fn boards_elsewhere_hint(matches: &[BoardElsewhere]) -> String {
    if let [only] = matches {
        let project = if only.is_project_name_shared {
            &only.project_id
        } else {
            &only.project_name
        };
        return format!(
            "\"{}\" has one: pass project: \"{project}\" and board: \"{}\".",
            only.project_name, only.board_name
        );
    }
    let choices: Vec<String> = matches
        .iter()
        .map(|board| {
            format!(
                "project: \"{}\" ({}) with board: \"{}\"",
                board.project_id, board.project_name, board.board_name
            )
        })
        .collect();
    format!(
        "Several projects have one: {}. Pass the one you mean, or ask the user.",
        choices.join(", or ")
    )
}

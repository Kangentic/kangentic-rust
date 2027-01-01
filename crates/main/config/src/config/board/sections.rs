//! Which board of the project each board in the file is (`board-sections.ts` of 0.77.0).
//!
//! The top level of `kangentic.json` is the home board, and `boards` has the others. Each computer makes its own
//! id for the home board until a file names one, so the two are not always called the same. A wrong answer here
//! replaces a board's columns for the whole team. So a file that is none of the boards is left alone.

use kangentic_db_repositories::{BoardRepository, RepositoryError};
use kangentic_i18n::{Text, text};
use kangentic_shared_domain::js::{to_number, trim};
use kangentic_shared_domain::project_boards::{FIRST_BOARD_NAME, is_same_board_name};
use kangentic_shared_types::{ProjectBoard, Swimlane};
use serde_json::Value;

use super::columns::StoredBoards;
use super::format::{all_file_columns, carries_columns, file_names_boards, other_board_sections};
use super::json::{is_nothing, is_truthy, list, object, objects, string_of, text as text_of};
use crate::config::Values;

/// What the top level of a file is.
#[derive(Debug, Clone, Copy)]
pub(super) enum TopLevelBoard<'a> {
    Board(&'a ProjectBoard),
    /// The file names a home board that this project never had.
    New,
    /// The columns are a board that this project has no more, and the file does not say which.
    Unknown,
}

/// What the board says when the columns of the file are a board that is gone.
pub(super) fn unknown_board_reason() -> Text {
    text!(
        "kangentic.json holds columns of a deleted board, so it was not applied and edits are not saved to it."
    )
}

fn has_name(board: &ProjectBoard, name: Option<&Value>) -> bool {
    let both = text_of(name).zip(board.name.as_deref());
    both.is_some_and(|(left, right)| is_same_board_name(left, right))
}

fn file_board<'a>(config: &'a Values, key: &str) -> Option<&'a Value> {
    object(config.get("board"))?.get(key)
}

/// The id a board has in the file. An empty text is one, and a null is none.
fn id_in_file(id: Option<&Value>) -> Option<&str> {
    text_of(id)
}

/// The name a board takes from the file.
fn name_in_file(name: Option<&Value>) -> &str {
    let name = trim(text_of(name).unwrap_or_default());
    if name.is_empty() {
        FIRST_BOARD_NAME
    } else {
        name
    }
}

/// The board that the top level of a file is. By the file's own id of it first. Then by the board that has the
/// most of its columns already, because the ids of the columns came from the file. Then by its name. A board that
/// the file lists under `boards` is not it.
///
/// `config` is the team's file alone. A column that only this computer has would make the file look like the board
/// that column is on.
///
/// A project that never had a second board takes any file. In another one, a file that is none of the boards comes
/// from a branch that is older than the delete of its board. To apply it to the home board of today would replace
/// that one's columns.
pub(super) fn resolve_top_level_board<'a>(
    boards: &'a [ProjectBoard],
    lanes: &[Swimlane],
    config: &Values,
) -> TopLevelBoard<'a> {
    let file_id = id_in_file(file_board(config, "id")).filter(|id| !id.is_empty());
    if let Some(board) = boards.iter().find(|board| file_id == Some(&board.id)) {
        return TopLevelBoard::Board(board);
    }
    let is_listed = |board: &ProjectBoard| {
        other_board_sections(config).any(|section| text_of(section.get("id")) == Some(&board.id))
    };
    let candidates: Vec<&ProjectBoard> = boards.iter().filter(|board| !is_listed(board)).collect();

    let mut shared: Vec<(&str, usize)> = Vec::new();
    for column in objects(config.get("columns")) {
        let id = text_of(column.get("id")).filter(|id| !id.is_empty());
        let Some(lane) = id.and_then(|id| lanes.iter().find(|lane| lane.id == id)) else {
            continue;
        };
        match shared.iter_mut().find(|(board, _)| *board == lane.board_id) {
            Some((_, count)) => *count += 1,
            None => shared.push((&lane.board_id, 1)),
        }
    }
    // Of two with as many, the one whose column comes first in the file.
    let most = shared
        .iter()
        .reduce(|most, next| if next.1 > most.1 { next } else { most });
    let by_columns =
        most.and_then(|(id, _)| candidates.iter().find(|candidate| candidate.id == *id));
    let by_name = || {
        let name = file_board(config, "name");
        candidates
            .iter()
            .find(|candidate| has_name(candidate, name))
    };
    if let Some(board) = by_columns.or_else(by_name) {
        return TopLevelBoard::Board(board);
    }

    if let Some(home) = candidates.iter().find(|candidate| candidate.is_home) {
        let never_had_a_second_board = boards.len() == 1 && home.name.is_none();
        let has_ids = || objects(config.get("columns")).any(|column| is_truthy(column.get("id")));
        if never_had_a_second_board || !has_ids() {
            return TopLevelBoard::Board(home);
        }
    }
    if file_names_boards(Some(config)) {
        TopLevelBoard::New
    } else {
        TopLevelBoard::Unknown
    }
}

/// Whether the file is none of the project's boards. Then it is neither applied nor written.
pub(super) fn is_unknown_board_file(
    boards: &[ProjectBoard],
    lanes: &[Swimlane],
    config: &Values,
) -> bool {
    carries_columns(config)
        && matches!(
            resolve_top_level_board(boards, lanes, config),
            TopLevelBoard::Unknown
        )
}

/// The merged file, with each column that only the local file has on the board it was made on.
///
/// The columns at the top of the local file name no board, and the merge gives them to the board at the top of
/// `kangentic.json`. Another branch, or the delete of a board by somebody else, changes which one that is. A column
/// whose board the file does not have is left out.
pub(super) fn with_local_columns_on_their_board(
    boards: &[ProjectBoard],
    lanes: &[Swimlane],
    team: &Values,
    mut effective: Values,
) -> Values {
    let top_id = match resolve_top_level_board(boards, lanes, team) {
        TopLevelBoard::Board(board) => Some(board.id.as_str()),
        TopLevelBoard::New | TopLevelBoard::Unknown => None,
    };
    let is_in_team =
        |id: &str| all_file_columns(team).any(|column| text_of(column.get("id")) == Some(id));
    let home_of = |column: &Values| {
        let id = text_of(column.get("id")).filter(|id| !id.is_empty() && !is_in_team(id))?;
        let lane = lanes.iter().find(|lane| lane.id == id)?;
        Some(lane.board_id.as_str()).filter(|board| Some(*board) != top_id)
    };
    let (moved, stay): (Vec<&Values>, Vec<&Values>) =
        objects(effective.get("columns")).partition(|column| home_of(column).is_some());
    if moved.is_empty() {
        return effective;
    }

    let sections = other_board_sections(&effective).map(|section| {
        let id = text_of(section.get("id"));
        let by_id = boards.iter().find(|board| id == Some(&board.id));
        let board = by_id.or_else(|| {
            let mut others = boards
                .iter()
                .filter(|board| Some(board.id.as_str()) != top_id);
            others.find(|board| has_name(board, section.get("name")))
        });
        let own = moved
            .iter()
            .filter(|column| board.is_some_and(|board| home_of(column) == Some(&board.id)));
        let own: Vec<Value> = own.map(|column| Value::Object((*column).clone())).collect();
        let mut columns = list(section.get("columns")).cloned().unwrap_or_default();
        let is_done = |column: &Value| text_of(column.get("role")) == Some("done");
        let place = columns.iter().position(is_done).unwrap_or(columns.len());
        columns.splice(place..place, own);
        let mut section = section.clone();
        section.insert("columns".to_owned(), columns.into());
        Value::Object(section)
    });
    let sections: Vec<Value> = sections.collect();
    let stay: Vec<Value> = stay.into_iter().cloned().map(Value::Object).collect();
    effective.insert("columns".to_owned(), stay.into());
    if file_names_boards(Some(&effective)) {
        effective.insert("boards".to_owned(), sections.into());
    }
    effective
}

/// The team's file with each copied board that it does not list yet. So the split can tell which settings of such a board
/// are only this computer's.
pub(super) fn with_unwritten_team_boards(team: &Values, unwritten: Vec<Values>) -> Values {
    let is_listed = |section: &Values| {
        let id = text_of(section.get("id"));
        let others = other_board_sections(team).map(|section| text_of(section.get("id")));
        std::iter::once(text_of(file_board(team, "id")))
            .chain(others)
            .any(|listed| listed == id)
    };
    let unwritten: Vec<Values> = unwritten
        .into_iter()
        .filter(|section| !is_listed(section))
        .collect();
    let mut team = team.clone();
    if !unwritten.is_empty() {
        let boards = other_board_sections(&team).cloned().chain(unwritten);
        let boards: Vec<Value> = boards.map(Value::Object).collect();
        team.insert("boards".to_owned(), boards.into());
    }
    team
}

/// The columns of one board in the file, and which board of the project it is.
pub(super) struct BoardSection {
    pub board_id: String,
    pub columns: Vec<Values>,
}

fn columns_of(config: &Values) -> Vec<Values> {
    objects(config.get("columns")).cloned().collect()
}

/// `value ?? 0` as a place in a list of this length. Nothing checks what a file says there.
fn place_in(length: usize, position: Option<&Value>) -> usize {
    let position = match position {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => to_number(text),
        // A list is its text, so `[1]` is 1.
        Some(value @ Value::Array(_)) => to_number(&string_of(value)),
        Some(Value::Bool(true)) => Some(1.0),
        _ => None,
    };
    let position = position.unwrap_or_default();
    (0..length)
        .take_while(|place| f64::from(u32::try_from(*place).unwrap_or(u32::MAX)) + 1.0 <= position)
        .count()
}

/// Finds the board of the project for each one in the file, makes those that it does not have, and takes the ids,
/// the names and the order of the file. The board at the top level comes first. It runs inside of the apply, for a
/// file that is not unknown. `team` is `config` before the local file was put over it.
pub(super) fn claim_board_sections(
    repository: &BoardRepository<'_>,
    lanes: &[Swimlane],
    config: &Values,
    team: &Values,
) -> Result<Vec<BoardSection>, RepositoryError> {
    let boards = repository.list()?;
    let top = match resolve_top_level_board(&boards, lanes, team) {
        TopLevelBoard::Board(board) => Some(board.id.clone()),
        TopLevelBoard::New | TopLevelBoard::Unknown => None,
    };
    if !file_names_boards(Some(config)) {
        let board_id = top.map_or_else(|| repository.home().map(|home| home.id), Ok)?;
        let columns = columns_of(config);
        return Ok(vec![BoardSection { board_id, columns }]);
    }

    let file_id = id_in_file(file_board(config, "id"));
    let name = name_in_file(file_board(config, "name"));
    let current_id = match top {
        Some(id) => id,
        None => {
            let made = repository.create(name.to_owned(), file_id.map(str::to_owned))?;
            made.id
        }
    };
    let top_id = file_id.unwrap_or(&current_id).to_owned();
    repository.take_file_identity(&current_id, &top_id, name)?;
    repository.set_home(&top_id)?;

    let ids_in_file: Vec<&str> = other_board_sections(config)
        .filter_map(|section| text_of(section.get("id")))
        .collect();
    let mut order: Vec<String> = Vec::new();
    let mut sections = vec![BoardSection {
        board_id: top_id.clone(),
        columns: columns_of(config),
    }];
    for section in other_board_sections(config) {
        let name = name_in_file(section.get("name"));
        let file_id = id_in_file(section.get("id"));
        let boards = repository.list()?;
        let is_free = |board: &&ProjectBoard| {
            board.id != top_id
                && !order.contains(&board.id)
                && !ids_in_file.contains(&board.id.as_str())
                && board
                    .name
                    .as_deref()
                    .is_some_and(|own| is_same_board_name(name, own))
        };
        let known = boards
            .iter()
            .find(|board| file_id == Some(&board.id))
            .or_else(|| boards.iter().find(is_free));
        let current_id = match known {
            Some(board) => board.id.clone(),
            None => {
                let made = repository.create(name.to_owned(), file_id.map(str::to_owned))?;
                made.id
            }
        };
        let board_id = file_id.unwrap_or(&current_id).to_owned();
        repository.take_file_identity(&current_id, &board_id, name)?;
        order.push(board_id.clone());
        sections.push(BoardSection {
            board_id,
            columns: columns_of(section),
        });
    }

    let position = file_board(config, "position").filter(|position| !is_nothing(Some(position)));
    order.insert(place_in(order.len(), position), top_id);
    let absent = repository.list()?.into_iter().map(|board| board.id);
    let absent: Vec<String> = absent.filter(|id| !order.contains(id)).collect();
    order.extend(absent);
    repository.reorder(&order)?;
    Ok(sections)
}

/// What a write puts into the team's file: the board at its top level, and the others when it lists them.
pub(super) struct BoardExportPlan<'a> {
    pub top: &'a ProjectBoard,
    /// The place of the home board among all of them.
    pub top_position: usize,
    /// None when the file lists no boards. Then both of their keys stay out of it.
    pub others: Option<Vec<&'a ProjectBoard>>,
}

/// Whether a write lists the boards of the project. A file that does so already keeps on. Another one gets the
/// list only when no board is in it that it could harm, or when a board has a change that never reached a file. So
/// to open an older branch never writes the boards into it.
///
/// A board that has nothing but ghosts left is one that the file dropped, and is not written back.
pub(super) fn plan_board_export<'a>(
    stored: &'a StoredBoards,
    existing_team: Option<&Values>,
) -> BoardExportPlan<'a> {
    let home = stored.home();
    let has_columns = |board: &ProjectBoard| {
        let mut lanes = stored.lanes.iter();
        lanes.any(|lane| lane.board_id == board.id && !lane.is_ghost)
    };
    let listed: Vec<&ProjectBoard> = stored
        .boards
        .iter()
        .filter(|board| board.is_home || has_columns(board))
        .collect();
    let starts_the_file = !existing_team.is_some_and(carries_columns);
    if file_names_boards(existing_team)
        || stored.needs_write
        || (starts_the_file && listed.len() > 1)
    {
        return BoardExportPlan {
            top: home,
            top_position: listed.iter().position(|board| board.is_home).unwrap_or(0),
            others: Some(listed.into_iter().filter(|board| !board.is_home).collect()),
        };
    }
    let resolved =
        existing_team.map(|team| resolve_top_level_board(&stored.boards, &stored.lanes, team));
    BoardExportPlan {
        top: match resolved {
            Some(TopLevelBoard::Board(board)) => board,
            _ => home,
        },
        top_position: 0,
        others: None,
    }
}

/// The columns that the file has for a board now, wherever they are. A board that only just became the home board
/// is still under `boards`.
pub(super) fn file_columns_of<'a>(
    config: Option<&'a Values>,
    board: &ProjectBoard,
    is_top: bool,
) -> Option<&'a Vec<Value>> {
    let config = config?;
    let section = other_board_sections(config).find(|section| {
        let id = section.get("id");
        text_of(id) == Some(&board.id) || !is_truthy(id) && has_name(board, section.get("name"))
    });
    if let Some(section) = section {
        return list(section.get("columns"));
    }
    let is_it = match file_board(config, "id") {
        None => is_top,
        id => text_of(id) == Some(&board.id),
    };
    list(config.get("columns")).filter(|_| is_it)
}

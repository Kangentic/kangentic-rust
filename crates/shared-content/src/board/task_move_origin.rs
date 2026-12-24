//! `src/shared/board/task-move-origin.ts`: which recorded moves a person made.

use kangentic_shared_types::TaskMoveRecordOrigin;

#[must_use]
pub const fn is_move_by_a_person(origin: TaskMoveRecordOrigin) -> bool {
    match origin {
        TaskMoveRecordOrigin::Renderer | TaskMoveRecordOrigin::Mobile => true,
        TaskMoveRecordOrigin::Agent
        | TaskMoveRecordOrigin::AutoMove
        | TaskMoveRecordOrigin::Workflow
        | TaskMoveRecordOrigin::Automation
        | TaskMoveRecordOrigin::Rollback
        | TaskMoveRecordOrigin::Unarchive
        | TaskMoveRecordOrigin::Create => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn knows_a_persons_moves() {
        let cases = load(env!("CARGO_MANIFEST_DIR"), "move-by-a-person");
        assert_eq!(cases.len(), TaskMoveRecordOrigin::ALL.len());
        for case in cases {
            case.assert_returns(&is_move_by_a_person(case.argument(0)));
        }
    }
}

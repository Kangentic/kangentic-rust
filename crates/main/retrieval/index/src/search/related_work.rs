//! The earlier work a question is about: tasks ranked by what their conversations, descriptions and commits say
//! (`related-work.ts`).

mod owners;
mod rank;
mod search;

pub use owners::{
    ConversationOwners, IndexedConversationNode, board_record_tasks, read_board_task_facts,
};
pub use rank::{
    CODE_FLOOR, CODE_IDENTIFIER_FLOOR, CODE_PASSAGES, CodePassage, KEYWORD_TERMS, MAX_HANDED,
    MIN_HANDED, Ranked, RelatedWorkNode, RelatedWorkTask, RollUp, SemanticRelevance,
    code_floor_for, related_keyword_query, related_task_key, roll_up_related_work,
    select_code_passages, select_handed_tasks,
};
pub use search::{
    ProjectCodePassage, ProjectNodes, ProjectRelatedWork, ProjectRelatedWorkTask, RelatedQuestion,
    RelatedWork, RelatedWorkTools, search_related_work, search_related_work_across,
    to_project_related_work,
};

/// A task of the board that may have no conversation (`RelatedWorkRecordTask`).
pub type RelatedWorkRecordTask = crate::store::BoardTaskTitle;

//! The owner's yes before an agent resets tasks that run, or does one thing only the owner may decide, read from the
//! conversation.

mod approval;
mod judge;
mod pending;

pub use approval::{
    APPROVAL_READ_INTERVAL, APPROVAL_READ_WAIT, ApprovalHost, ConversationAgent, ConversationFacts,
    ConversationSessions, OwnerApproval, OwnerApprovals, conversation_facts_of,
};
pub use judge::{ReplyVerdict, judge_deed_replies, judge_owner_replies};
pub use pending::{
    ASK_JOIN_WINDOW_MS, ApprovalDeed, ApprovalTask, DeedVerb, NamedInQuestion, PendingAsk,
    PendingAsks, ProjectInQuestion,
};

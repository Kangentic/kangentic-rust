//! The owner's yes before an agent resets tasks that run, or does one thing only the owner may decide, read from the
//! conversation.

mod approval;
mod judge;
mod pending;

pub use approval::{
    APPROVAL_READ_INTERVAL, APPROVAL_READ_WAIT, ApprovalHost, ConversationFacts,
    ConversationSessions, LiveSessionFacts, LiveSessions, OwnerApproval, OwnerApprovals,
    conversation_facts_of, live_session_facts,
};
pub use judge::{ReplyVerdict, judge_deed_replies, judge_owner_replies};
pub use pending::{
    ASK_JOIN_WINDOW_MS, ApprovalDeed, ApprovalTask, DeedVerb, NamedInQuestion, PendingAsk,
    PendingAsks, ProjectInQuestion,
};

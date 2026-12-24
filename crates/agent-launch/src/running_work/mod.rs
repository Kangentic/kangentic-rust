//! The owner's yes before an agent resets tasks that run, read from the conversation.

mod judge;
mod pending;

pub use judge::{OwnerReply, ReplyVerdict, judge_owner_replies};
pub use pending::{ASK_JOIN_WINDOW_MS, ApprovalTask, PendingAsk, PendingAsks};

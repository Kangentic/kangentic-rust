//! The turns of a conversation in a list that scrolls: `ConversationView.tsx`.

use std::rc::Rc;

use kangentic_ui_stores_board::Shared;

use super::conversation_paging::PagingWindow;
use super::use_conversation_paging::{ConversationPaging, EdgeStatus, Pager};

/// Where the list opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitialPosition {
    Bottom,
    Top,
    Uuid(String),
}

/// What the list needs of the history that is not loaded.
#[derive(Clone)]
pub struct ConversationViewPaging {
    pub top_edge: Option<EdgeStatus>,
    pub bottom_edge: Option<EdgeStatus>,
    pub window: Shared<PagingWindow>,
    pub pager: Rc<Pager>,
}

impl PartialEq for ConversationViewPaging {
    fn eq(&self, other: &Self) -> bool {
        self.top_edge == other.top_edge
            && self.bottom_edge == other.bottom_edge
            && self.window == other.window
            && Rc::ptr_eq(&self.pager, &other.pager)
    }
}

impl ConversationViewPaging {
    /// `None` for a conversation that is loaded whole.
    #[must_use]
    pub fn of(paging: &ConversationPaging) -> Option<Self> {
        Some(Self {
            top_edge: paging.top_edge,
            bottom_edge: paging.bottom_edge,
            window: paging.window.clone()?,
            pager: Rc::clone(&paging.pager),
        })
    }
}

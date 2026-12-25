//! The start of the app, for the crates that wait until it has calmed down.

use std::pin::Pin;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_core::agent_list;
use kangentic_app_messages::register_all::listeners;

use crate::start::{BootSettle, SettledAnywhere};

/// The start, for the messages of the pages.
pub struct BootOfApp(pub Rc<BootSettle>);

impl listeners::BootSettle for BootOfApp {
    fn note_agent_starting(&self) {
        self.0.note_agent_starting();
    }

    fn settled(&self) -> LocalBoxFuture<'static, ()> {
        self.0.when_settled()
    }
}

/// For the list of agents, which asks from any thread.
impl agent_list::BootSettle for SettledAnywhere {
    fn is_settled(&self) -> bool {
        self.is_settled()
    }

    fn when_settled(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(self.clone().wait())
    }
}

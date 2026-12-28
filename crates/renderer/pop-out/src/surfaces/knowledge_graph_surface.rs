use super::follow_agent_list;
use crate::app::PopOutApp;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::Life;

pub(crate) fn bootstrap(app: &PopOutApp, life: &Life) {
    app.stores.open_knowledge_graph();
    drop(app.stores.load_agent_list());
    follow_agent_list(app, life);
    let window = app.clone();
    life.keep(Subscription::new(move || {
        window.stores.close_knowledge_graph()
    }));
}

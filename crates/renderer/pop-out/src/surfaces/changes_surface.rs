use crate::app::PopOutApp;
use crate::load_ambient_board::load_ambient_board;
use kangentic_ui_stores_board::screen::Life;

pub(crate) fn bootstrap(app: &PopOutApp, life: &Life) {
    app.stores.load_projects();
    load_ambient_board(app, life);
}

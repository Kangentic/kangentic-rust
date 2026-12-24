use crate::pop_out::app::PopOutApp;
use crate::pop_out::load_ambient_board::load_ambient_board;
use crate::screen::Life;

pub(in crate::pop_out) fn bootstrap(app: &PopOutApp, life: &Life) {
    app.stores.load_projects();
    load_ambient_board(app, life);
}

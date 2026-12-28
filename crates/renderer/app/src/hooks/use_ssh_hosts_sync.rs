//! Keeps the list of SSH hosts the one the main process has.

use kangentic_artifact_viewer::bridge::messages::ssh::OnHostsChanged;
use kangentic_ui_hooks::reactive::use_effect_with;

use crate::frame::use_frame;

pub fn use_ssh_hosts_sync() {
    let frame = use_frame();
    use_effect_with((), move |()| {
        frame.host.load_ssh_hosts();
        let host = std::rc::Rc::clone(&frame.host);
        Some(frame.hear(move |_: OnHostsChanged| host.load_ssh_hosts()))
    });
}

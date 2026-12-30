//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod command_terminal_scenes;
mod demo_boot_contract;
mod dictation;
mod extensions;
mod focus_outline;
mod frame_clock;
mod host_messages;
mod knowledge_graph;
mod recordings_loaded;
mod scene_boots;
mod short_recording_opening;
mod terminal_grids;

pub const FILES: &[(&str, &File)] = &[
    ("command_terminal_scenes", &command_terminal_scenes::FILE),
    ("demo_boot_contract", &demo_boot_contract::FILE),
    ("dictation", &dictation::FILE),
    ("extensions", &extensions::FILE),
    ("focus_outline", &focus_outline::FILE),
    ("frame_clock", &frame_clock::FILE),
    ("host_messages", &host_messages::FILE),
    ("knowledge_graph", &knowledge_graph::FILE),
    ("recordings_loaded", &recordings_loaded::FILE),
    ("scene_boots", &scene_boots::FILE),
    ("short_recording_opening", &short_recording_opening::FILE),
    ("terminal_grids", &terminal_grids::FILE),
];

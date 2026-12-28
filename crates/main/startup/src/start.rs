//! The start of the app: what may happen before it is done, how long it took, and when it has calmed down.

mod boot_settle;
mod gate;
mod launch;
mod timer;

pub use boot_settle::{
    BOOT_SETTLE_CAP, BOOT_SETTLE_FLOOR, BOOT_SETTLE_QUIET, BootSettle, BootWork, SettledAnywhere,
};
pub use gate::{
    ActivateState, SecondInstanceAction, SecondInstanceState, StartupGate,
    decide_second_instance_action, should_create_window_on_activate,
};
pub use launch::{
    BACKGROUND_LAUNCH_ARG, BackgroundPreview, DEV_RESTART_BACKGROUND_LINE, DeveloperFlagKey,
    default_developer_flag,
};
pub use timer::StartupTimer;

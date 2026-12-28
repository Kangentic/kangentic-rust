//! This computer's own calls. Nothing here decides anything.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::SystemProc;
#[cfg(target_os = "macos")]
pub use macos::SystemLibProc;
#[cfg(unix)]
pub use unix::SystemSignals;
#[cfg(windows)]
pub use windows::{SystemTerminator, SystemWindows};

use crate::process_tag::paths::SystemFiles;
use crate::process_tag::scan::{ProcessReader, ToolRunner};

/// The reader of this computer. Only macOS runs a tool, for its list of windows.
#[cfg(windows)]
pub fn system_reader(_tools: impl ToolRunner) -> impl ProcessReader {
    super::windows::WindowsReader::new(SystemWindows, SystemTerminator, SystemFiles)
}

/// The reader of this computer. Only macOS runs a tool, for its list of windows.
#[cfg(target_os = "linux")]
pub fn system_reader(_tools: impl ToolRunner) -> impl ProcessReader {
    super::linux::LinuxReader {
        proc: SystemProc,
        signals: SystemSignals,
        files: SystemFiles,
        own_user: unix::own_user(),
        little_endian: cfg!(target_endian = "little"),
    }
}

/// The reader of this computer. Only macOS runs a tool, for its list of windows.
#[cfg(target_os = "macos")]
pub fn system_reader(tools: impl ToolRunner) -> impl ProcessReader {
    super::darwin::DarwinReader {
        kernel: super::libproc::LibProcKernel::new(SystemLibProc),
        tools,
        signals: SystemSignals,
        files: SystemFiles,
        own_user: unix::own_user(),
    }
}

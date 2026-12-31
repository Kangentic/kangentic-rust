//! The name by which the taskbar of Windows keeps the program's windows together, and with the shortcut in the Start menu.

use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{HSTRING, Result};

/// `app.setAppUserModelId(..)`. Call it before the first window is made.
pub fn name_process(app_id: &str) -> Result<()> {
    // SAFETY: the text lives until this returns, and Windows keeps a copy of its own.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(app_id)) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Shell::GetCurrentProcessExplicitAppUserModelID;

    use super::*;

    #[test]
    fn windows_knows_the_program_by_its_id() {
        name_process("com.kangentic.port.test").unwrap();
        // SAFETY: Windows gives a text that this process owns. It ends with the test.
        let known = unsafe {
            GetCurrentProcessExplicitAppUserModelID()
                .unwrap()
                .to_string()
        };
        assert_eq!(known.unwrap(), "com.kangentic.port.test");
    }
}

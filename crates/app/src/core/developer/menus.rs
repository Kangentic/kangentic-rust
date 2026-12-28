//! The menu of the system that a right click opened. The window's program shows it and tells of it, and the tools ask here.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_devtools::server::app::{NativeMenu, NativeMenuKind};
use kangentic_ipc_handlers::register_all::messages::Answers as _;

use crate::core::thread::Registry;
use crate::core::window_link::WindowLink;
use crate::window_messages::{SystemMenuTold, WindowCall};

#[derive(Default)]
pub struct OpenMenus(Mutex<Option<NativeMenu>>);

impl OpenMenus {
    /// Nothing under this lock can be left half written, so a poisoned one is still good.
    fn open(&self) -> MutexGuard<'_, Option<NativeMenu>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn current(&self) -> Option<NativeMenu> {
        self.open().clone()
    }

    /// False when none was open.
    pub fn close(&self, window: &WindowLink) -> bool {
        let was_open = self.open().take().is_some();
        if was_open {
            window.tell(WindowCall::CloseMenu);
        }
        was_open
    }

    fn hear(&self, told: SystemMenuTold) {
        let mut open = self.open();
        if told.is_open {
            *open = Some(NativeMenu {
                kind: if told.is_for_picture {
                    NativeMenuKind::Image
                } else {
                    NativeMenuKind::Edit
                },
                labels: told.labels,
                opened_at: told.opened_at,
            });
        } else if open
            .as_ref()
            .is_some_and(|menu| menu.opened_at == told.opened_at)
        {
            // Another one may have opened since.
            *open = None;
        }
    }
}

pub fn answer(to: &mut Registry, menus: &Arc<OpenMenus>) {
    let menus = Arc::clone(menus);
    to.answer(move |_, told: SystemMenuTold| {
        menus.hear(told);
        Box::pin(async { Ok(()) })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(is_open: bool, opened_at: i64) -> SystemMenuTold {
        SystemMenuTold {
            is_open,
            is_for_picture: false,
            labels: vec!["Copy".to_owned()],
            opened_at,
        }
    }

    #[test]
    fn a_menu_that_is_gone_does_not_take_the_next_one_with_it() {
        let menus = OpenMenus::default();
        menus.hear(told(true, 1));
        assert_eq!(menus.current().unwrap().labels, ["Copy"]);
        menus.hear(told(true, 2));
        menus.hear(told(false, 1));
        assert_eq!(menus.current().unwrap().opened_at, 2);
        menus.hear(told(false, 2));
        assert_eq!(menus.current(), None);
    }
}

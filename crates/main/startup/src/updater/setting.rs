//! Automatic updates in the settings, for the updater to follow (`updater-setting.ts`).

use std::cell::RefCell;
use std::rc::Rc;

type Listener = Rc<dyn Fn(bool)>;

/// Hands the setting on. The settings then need not know the updater, which may not run at all.
#[derive(Default)]
pub struct AutoUpdateSetting(RefCell<Option<Listener>>);

impl AutoUpdateSetting {
    /// `setAutoUpdateSettingListener(listener)`
    pub fn set_listener(&self, listener: Option<Listener>) {
        self.0.replace(listener);
    }

    /// `applyAutoUpdateSetting(enabled)`
    pub fn apply(&self, enabled: bool) {
        let listener = self.0.borrow().clone();
        if let Some(listener) = listener {
            listener(enabled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_one_who_listens_now() {
        let setting = AutoUpdateSetting::default();
        setting.apply(true);
        let heard = Rc::new(RefCell::new(Vec::new()));
        let listener = heard.clone();
        setting.set_listener(Some(Rc::new(move |enabled| {
            listener.borrow_mut().push(enabled)
        })));
        setting.apply(false);
        setting.apply(true);
        setting.set_listener(None);
        setting.apply(false);
        assert_eq!(*heard.borrow(), [false, true]);
    }
}

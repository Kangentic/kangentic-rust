use std::sync::Arc;

use crate::{
    Pane, PaneError, PaneProcess, PaneSetup, PaneSystem, ProfileName, Reply, SavedProfile,
};

/// The panes of a build that has no browser, as a checkout on macOS. Creating one answers
/// [`PaneError::Unavailable`]. There is no data to list, clear or delete, so those succeed.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnavailablePanes;

impl PaneSystem for UnavailablePanes {
    fn is_available(&self) -> bool {
        false
    }

    fn create(&self, _profile: &ProfileName, _setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        Reply::ready(Err(PaneError::Unavailable))
    }

    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        Ok(Vec::new())
    }

    fn clear_profile(&self, _profile: &ProfileName) -> Reply<()> {
        Reply::ready(Ok(()))
    }

    fn delete_profile(&self, _profile: &ProfileName) -> Reply<()> {
        Reply::ready(Ok(()))
    }

    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        Reply::ready(Ok(Vec::new()))
    }

    fn shut_down(&self) -> Reply<()> {
        Reply::ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PaneClient, PaneEvent, Place, Rect, WindowHandle};

    struct Deaf;

    impl PaneClient for Deaf {
        fn event(&self, _event: PaneEvent) {}
    }

    #[tokio::test]
    async fn says_so_instead_of_creating_a_pane() {
        let panes: Arc<dyn PaneSystem> = Arc::new(UnavailablePanes);
        let profile = ProfileName::from_jar("kangentic-browser").unwrap();
        let setup = PaneSetup {
            place: Place {
                window: WindowHandle(0),
                bounds: Rect::default(),
                is_shown: true,
            },
            client: Arc::new(Deaf),
            user_agent: None,
            start_scripts: Vec::new(),
            shows_dialogs: false,
        };
        assert!(!panes.is_available());
        assert_eq!(
            panes.create(&profile, setup).await.err(),
            Some(PaneError::Unavailable)
        );
        assert_eq!(panes.browser_version(), None);
        assert_eq!(panes.saved_profiles(), Ok(Vec::new()));
        // A task that is deleted deletes its jar, and that must not fail for want of a browser.
        assert_eq!(panes.clear_profile(&profile).await, Ok(()));
        assert_eq!(panes.delete_profile(&profile).await, Ok(()));
        assert_eq!(panes.processes().await, Ok(Vec::new()));
        assert_eq!(panes.shut_down().await, Ok(()));
    }
}

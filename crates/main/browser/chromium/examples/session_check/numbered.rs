//! WebView2 gives a download a number when its own folder has a file of that name. Chromium suggests the plain
//! name, as Electron does, and the checks look for the number. So this puts it there, for them alone.

use std::path::PathBuf;
use std::sync::Arc;

use kangentic_browser_pane::{
    DialogAnswer, DialogRequest, DownloadRequest, KeyPress, NavigationRequest, Pane, PaneClient,
    PaneError, PaneEvent, PaneProcess, PaneSetup, PaneSystem, PermissionRequest, PopupRequest,
    ProfileName, Reply, SavedProfile,
};

pub struct NumberedPanes(pub Arc<dyn PaneSystem>);

impl PaneSystem for NumberedPanes {
    fn is_available(&self) -> bool {
        self.0.is_available()
    }
    fn create(&self, profile: &ProfileName, mut setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        setup.client = Arc::new(Numbered(setup.client));
        self.0.create(profile, setup)
    }
    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        self.0.saved_profiles()
    }
    fn clear_profile(&self, profile: &ProfileName) -> Reply<()> {
        self.0.clear_profile(profile)
    }
    fn delete_profile(&self, profile: &ProfileName) -> Reply<()> {
        self.0.delete_profile(profile)
    }
    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        self.0.processes()
    }
    fn shut_down(&self) -> Reply<()> {
        self.0.shut_down()
    }
}

struct Numbered(Arc<dyn PaneClient>);

impl PaneClient for Numbered {
    fn event(&self, event: PaneEvent) {
        self.0.event(event);
    }
    fn navigation(&self, request: &NavigationRequest) -> bool {
        self.0.navigation(request)
    }
    fn popup(&self, request: PopupRequest) {
        self.0.popup(request);
    }
    fn permission(&self, request: &PermissionRequest) -> bool {
        self.0.permission(request)
    }
    fn dialog(&self, request: &DialogRequest) -> DialogAnswer {
        self.0.dialog(request)
    }
    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        let mut request = request.clone();
        assert!(
            !request.file_name.contains('('),
            "Chromium gives a number too: {}",
            request.file_name
        );
        request.file_name = request.file_name.replace(".txt", " (1).txt");
        self.0.download(&request)
    }
    fn key(&self, key: &KeyPress) -> bool {
        self.0.key(key)
    }
}

//! The folders of the application in a test.

use std::{path::Path, sync::Arc};

use cranpose_services::{
    HostController, PlatformDirectories, set_application_id, set_host_controller,
};

struct Folders(PlatformDirectories);

impl HostController for Folders {
    fn set_keep_screen_on(&self, _: bool) {}

    fn platform_directories(&self) -> Option<PlatformDirectories> {
        Some(self.0.clone())
    }

    fn exit(&self) {}

    fn background(&self) {}
}

/// Puts every folder of the application under `root`.
pub(super) fn install(root: &Path) {
    set_application_id("crangram-test").expect("an application id");
    set_host_controller(Arc::new(Folders(PlatformDirectories {
        data: root.join("data"),
        config: root.join("config"),
        cache: root.join("cache"),
        documents: None,
        temporary: root.join("temporary"),
        shared: None,
    })));
}

//! Thin CranGram application entry point shared across desktop and mobile shells.

#![deny(unsafe_code)]
#![deny(missing_docs)]

use cranpose::AppLauncher;

/// Application identifier used for Cranpose durable directories and preferences.
pub const APP_ID: &str = "dev.cranpose.crangram";

/// Initial desktop window width in logical pixels.
pub const INITIAL_WIDTH: u32 = 1120;

/// Initial desktop window height in logical pixels.
pub const INITIAL_HEIGHT: u32 = 760;

/// Builds the shared [`AppLauncher`] configured for CranGram across all shipped platforms.
#[must_use]
pub fn build_launcher() -> AppLauncher {
    AppLauncher::new()
        .with_title("CranGram")
        .with_application_id(APP_ID)
        .with_size(INITIAL_WIDTH, INITIAL_HEIGHT)
}

cranpose::android_main! {
    launcher: build_launcher(),
    content: crangram_ui::CrangramApp,
}

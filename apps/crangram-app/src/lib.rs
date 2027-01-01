//! Thin CranGram application entry point shared across desktop and mobile shells.

#![deny(unsafe_code)]
#![deny(missing_docs)]

use cranpose::{AppFonts, AppLauncher, prelude::ImageBitmap};

cranpose::app_capabilities!();

/// Application identifier used for Cranpose durable directories and preferences.
pub const APP_ID: &str = "dev.cranpose.crangram";

/// Initial desktop window width in logical pixels.
pub const INITIAL_WIDTH: u32 = 1120;

/// Initial desktop window height in logical pixels.
pub const INITIAL_HEIGHT: u32 = 760;

const WINDOW_ICON_SIZE: u32 = 64;

static WINDOW_ICON_RGBA: &[u8] = include_bytes!("../assets/crangram-icon-64.rgba");

static CRANGRAM_FONTS: &[&[u8]] = &[
    include_bytes!("../assets/NotoSansMerged.ttf"),
    include_bytes!("../assets/NotoSansMedium.ttf"),
    include_bytes!("../assets/NotoSansBold.ttf"),
    include_bytes!("../assets/TwemojiMozilla.ttf"),
];

/// Builds the shared [`AppLauncher`] configured for CranGram across all shipped platforms.
#[must_use]
pub fn build_launcher() -> AppLauncher<AppFonts> {
    let launcher = AppLauncher::new()
        // Native packages declare links in their manifests. The portable desktop host
        // also needs the scheme at launch to offer the app in Default Apps.
        .with_capabilities(&CAPABILITIES.linking(&["tg"]))
        .with_title("CranGram")
        .with_application_id(APP_ID)
        .with_size(INITIAL_WIDTH, INITIAL_HEIGHT)
        .with_fonts(CRANGRAM_FONTS)
        .with_system_fallback_fonts();
    if let Ok(icon) = ImageBitmap::from_rgba8(
        WINDOW_ICON_SIZE,
        WINDOW_ICON_SIZE,
        WINDOW_ICON_RGBA.to_vec(),
    ) {
        launcher.with_window_icon(icon)
    } else {
        launcher
    }
}

cranpose::android_main! {
    launcher: build_launcher(),
    content: crangram_ui::CrangramApp,
}

// Keeps the glass that the user tuned.

#[cfg(feature = "preview")]
use coroflow::MutableStateFlow;
use crangram_client::storage::{load_glass_tuning, save_glass_tuning};

use super::glass_tuning::GlassTuning;

pub(crate) struct GlassStore {
    // A preview keeps its glass here and leaves the storage of the user alone.
    #[cfg(feature = "preview")]
    preview: Option<MutableStateFlow<String>>,
}

impl GlassStore {
    pub(crate) fn live() -> Self {
        Self {
            #[cfg(feature = "preview")]
            preview: None,
        }
    }

    #[cfg(feature = "preview")]
    pub(crate) fn preview(text: MutableStateFlow<String>) -> Self {
        Self {
            preview: Some(text),
        }
    }

    pub(crate) fn load(&self) -> GlassTuning {
        #[cfg(feature = "preview")]
        if let Some(text) = &self.preview {
            return GlassTuning::from_text(&text.value());
        }
        match load_glass_tuning() {
            Ok(text) => GlassTuning::from_text(&text.unwrap_or_default()),
            Err(err) => {
                log::warn!("failed to load the glass settings: {err}");
                GlassTuning::default()
            }
        }
    }

    pub(crate) fn save(&self, tuning: GlassTuning) {
        let text = tuning.to_text();
        #[cfg(feature = "preview")]
        if let Some(kept) = &self.preview {
            kept.set(text);
            return;
        }
        if let Err(err) = save_glass_tuning(&text) {
            log::warn!("failed to save the glass settings: {err}");
        }
    }
}

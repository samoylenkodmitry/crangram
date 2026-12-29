// Settings that the app keeps as a text between two starts.

#[cfg(feature = "preview")]
use coroflow::MutableStateFlow;
use crangram_client::storage;

pub(crate) enum SavedText {
    /// The numbers of the glass.
    Glass,
    /// The material behind the glass and the colour of the glass.
    Appearance,
    /// A preview keeps its text here and leaves the storage of the user alone.
    #[cfg(feature = "preview")]
    Preview(MutableStateFlow<String>),
}

impl SavedText {
    /// The saved text. It is empty while the user changed nothing.
    pub(crate) fn load(&self) -> String {
        let text = match self {
            Self::Glass => storage::load_glass_tuning(),
            Self::Appearance => storage::load_appearance(),
            #[cfg(feature = "preview")]
            Self::Preview(text) => return text.value(),
        };
        text.unwrap_or_else(|err| {
            log::warn!("failed to load a look of the app: {err}");
            None
        })
        .unwrap_or_default()
    }

    pub(crate) fn save(&self, text: &str) {
        let saved = match self {
            Self::Glass => storage::save_glass_tuning(text),
            Self::Appearance => storage::save_appearance(text),
            #[cfg(feature = "preview")]
            Self::Preview(kept) => {
                kept.set(text.to_owned());
                return;
            }
        };
        if let Err(err) = saved {
            log::warn!("failed to save a look of the app: {err}");
        }
    }
}

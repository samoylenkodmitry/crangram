// Application services and reactive repositories isolated from Cranpose UI types.

mod telegram_repository;

#[cfg(feature = "preview")]
use crangram_client::model::AppSnapshot;
pub(crate) use telegram_repository::{
    AuthSlice, DialogsSlice, MessagesSlice, RecordingSlice, SessionsSlice, TelegramRepository,
};

pub(crate) struct AppServices {
    pub(crate) telegram: TelegramRepository,
}

impl AppServices {
    pub(crate) fn live() -> Self {
        Self {
            telegram: TelegramRepository::live(),
        }
    }

    #[cfg(feature = "preview")]
    pub(crate) fn from_snapshot(
        snapshot: AppSnapshot,
        observer: crate::preview::PreviewCommands,
    ) -> Self {
        Self {
            telegram: TelegramRepository::from_snapshot(snapshot, observer),
        }
    }
}

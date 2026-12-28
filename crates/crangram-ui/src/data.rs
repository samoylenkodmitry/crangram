// Application services and reactive repositories isolated from Cranpose UI types.

mod glass_store;
mod glass_tuning;
mod telegram_repository;

use std::rc::Rc;

#[cfg(feature = "preview")]
use crangram_client::model::AppSnapshot;
use glass_store::GlassStore;
pub(crate) use glass_tuning::{
    GlassKnob, GlassLook, GlassSurface, GlassTarget, GlassTuning, KnobGroup,
};
pub(crate) use telegram_repository::{
    AuthSlice, DialogsSlice, MessagesSlice, RecordingSlice, SessionsSlice, TelegramRepository,
};

pub(crate) struct AppServices {
    pub(crate) telegram: TelegramRepository,
    pub(crate) glass: Rc<GlassStore>,
}

impl AppServices {
    pub(crate) fn live() -> Self {
        Self {
            telegram: TelegramRepository::live(),
            glass: Rc::new(GlassStore::live()),
        }
    }

    #[cfg(feature = "preview")]
    pub(crate) fn from_snapshot(
        snapshot: AppSnapshot,
        observer: crate::preview::PreviewCommands,
    ) -> Self {
        let glass = Rc::new(GlassStore::preview(observer.glass.clone()));
        Self {
            telegram: TelegramRepository::from_snapshot(snapshot, observer),
            glass,
        }
    }
}

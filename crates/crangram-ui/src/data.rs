// Application services and reactive repositories isolated from Cranpose UI types.

mod appearance;
mod conference_refresh;
mod folder_tags;
mod glass_style;
mod glass_tuning;
mod incoming_file;
pub(crate) use incoming_file::{
    IncomingAccess, IncomingFile, PickerAccess, SharedItem, mime_from_file_name,
};
mod notification_clips;
mod saved_text;
mod telegram_repository;

use std::rc::Rc;

pub(crate) use appearance::{
    Appearance, AppearanceRepository, AutoNightMode, Backdrop, ChatSwipeAction, GlassTint,
    PowerSavingPrefs, PowerSavingThreshold,
};
#[cfg(feature = "preview")]
use crangram_client::model::AppSnapshot;
pub(crate) use crangram_client::{COUNTRIES, Country};
pub(crate) use folder_tags::{FolderLabel, FolderTags};
pub(crate) use glass_style::GlassStyle;
pub(crate) use glass_tuning::{
    GlassChoice, GlassKnob, GlassLook, GlassSurface, GlassTarget, GlassTuning, KnobGroup,
};
use saved_text::SavedText;
pub(crate) use telegram_repository::{
    AuthSlice, DeletionScopes, DialogsSlice, MessagesSlice, ReactionsSlice, RecordingSlice,
    SessionsSlice, TelegramRepository,
};

pub(crate) struct AppServices {
    pub(crate) telegram: TelegramRepository,
    pub(crate) appearance: AppearanceRepository,
    pub(crate) glass: Rc<SavedText>,
}

impl AppServices {
    pub(crate) fn for_visit(&self, visit: telegram_repository::AccountVisit) -> Self {
        Self {
            telegram: self.telegram.for_visit(visit),
            appearance: self.appearance.clone(),
            glass: Rc::clone(&self.glass),
        }
    }

    pub(crate) fn live() -> Self {
        Self {
            telegram: TelegramRepository::live(),
            appearance: AppearanceRepository::new(SavedText::Appearance),
            glass: Rc::new(SavedText::Glass),
        }
    }

    #[cfg(feature = "preview")]
    pub(crate) fn from_snapshot(
        snapshot: AppSnapshot,
        observer: crate::preview::PreviewCommands,
    ) -> Self {
        let glass = Rc::new(SavedText::Preview(observer.glass.clone()));
        let appearance = SavedText::Preview(observer.appearance.clone());
        Self {
            telegram: TelegramRepository::from_snapshot(snapshot, observer),
            appearance: AppearanceRepository::new(appearance),
            glass,
        }
    }
}

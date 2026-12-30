use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{ChatId, ClientCommand, EffectsDiceEmojiState};

use crate::data::TelegramRepository;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EffectTarget {
    Text(ChatId),
    Album(ChatId),
}

pub(crate) struct EffectPickerViewModel {
    _scope: MainScope,
    telegram: TelegramRepository,
    target: EffectTarget,
}

impl EffectPickerViewModel {
    pub(crate) fn new(
        scope: MainScope,
        telegram: TelegramRepository,
        target: EffectTarget,
    ) -> Self {
        Self {
            _scope: scope,
            telegram,
            target,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<EffectsDiceEmojiState>> {
        self.telegram.effects_dice_emoji()
    }

    pub(crate) fn on_open(&self) {
        self.telegram.dispatch(ClientCommand::LoadMessageEffects);
    }

    pub(crate) fn on_effect_visible(&self, sticker_id: i64) {
        self.telegram
            .dispatch(ClientCommand::LoadEffectPreview(sticker_id));
    }

    pub(crate) fn on_select_message_effect(&self, effect_id: Option<i64>) {
        self.telegram.dispatch(match self.target {
            EffectTarget::Text(_) => ClientCommand::SelectMessageEffect(effect_id),
            EffectTarget::Album(chat) => ClientCommand::SetAlbumEffect { chat, effect_id },
        });
    }
}

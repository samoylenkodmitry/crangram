// Store-scoped ViewModel for the multi-photo/video album composer (`M01`).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AlbumCaptionPosition, AlbumComposerState, AlbumMoveDirection, AlbumSendSilence,
    AlbumSpoilerMode, ClientCommand,
};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct AlbumComposerViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl AlbumComposerViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<AlbumComposerState>> {
        self.telegram.album_composer()
    }

    pub(crate) fn on_move_item(&self, item_id: u64, direction: AlbumMoveDirection) {
        self.telegram
            .dispatch(ClientCommand::MoveAlbumItem { item_id, direction });
    }

    pub(crate) fn on_remove_item(&self, item_id: u64) {
        self.telegram
            .dispatch(ClientCommand::RemoveAlbumItem { item_id });
    }

    pub(crate) fn on_update_caption(&self, item_id: u64, caption: String) {
        self.telegram
            .dispatch(ClientCommand::UpdateAlbumItemCaption { item_id, caption });
    }

    pub(crate) fn on_set_spoiler(&self, item_id: u64, spoiler: AlbumSpoilerMode) {
        self.telegram
            .dispatch(ClientCommand::SetAlbumItemSpoiler { item_id, spoiler });
    }

    pub(crate) fn on_set_caption_position(&self, position: AlbumCaptionPosition) {
        self.telegram
            .dispatch(ClientCommand::SetAlbumCaptionPosition(position));
    }

    pub(crate) fn on_set_silence(&self, silence: AlbumSendSilence) {
        self.telegram
            .dispatch(ClientCommand::SetAlbumSendSilence(silence));
    }

    pub(crate) fn on_schedule(
        &self,
        chat: crangram_client::ChatId,
        date: Option<crangram_client::ScheduleDate>,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetAlbumSchedule { chat, date });
    }

    pub(crate) fn can_send_when_online(&self) -> StateFlow<bool> {
        self.telegram.can_send_when_online()
    }

    pub(crate) fn on_clear_reply(
        &self,
        chat: crangram_client::ChatId,
        reply: crangram_client::DraftReply,
    ) {
        self.telegram
            .dispatch(ClientCommand::ClearAlbumReply { chat, reply });
    }

    pub(crate) fn on_send(&self) {
        self.telegram.dispatch(ClientCommand::SendAlbum);
    }

    pub(crate) fn on_confirm_payment(&self, id: i64) {
        self.telegram
            .dispatch(ClientCommand::ConfirmAlbumPayment(id));
    }

    pub(crate) fn on_cancel_payment(&self, id: i64) {
        self.telegram
            .dispatch(ClientCommand::CancelAlbumPayment(id));
    }

    pub(crate) fn on_dismiss(&self, keep: bool) {
        self.telegram.dispatch(if keep {
            ClientCommand::KeepAlbumForLater
        } else {
            ClientCommand::CloseAlbumComposer
        });
    }
}

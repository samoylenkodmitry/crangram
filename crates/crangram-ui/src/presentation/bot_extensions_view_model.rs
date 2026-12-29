// Store-scoped ViewModel for bot URL login confirmation, requested peer selection,
// and Telegram Games leaderboard / score sharing (B03).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    BotExtensionsState, ChatId, ClientCommand, GameScoreUpdate, UrlAuthDecision,
};

use crate::data::TelegramRepository;

pub(crate) struct BotExtensionsViewModel {
    telegram: TelegramRepository,
}

impl BotExtensionsViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<BotExtensionsState>> {
        self.telegram.bot_extensions()
    }

    pub(crate) fn on_accept_url_auth(&self, decision: UrlAuthDecision) {
        self.telegram
            .dispatch(ClientCommand::AcceptBotUrlAuth(decision));
    }

    pub(crate) fn on_cancel_url_auth(&self) {
        self.telegram.dispatch(ClientCommand::CancelBotUrlAuth);
    }

    pub(crate) fn on_open_url(&self, url: String) {
        self.telegram.dispatch(ClientCommand::OpenTelegramLink(url));
    }

    pub(crate) fn on_submit_requested_peers(&self, selected: Vec<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::SubmitBotRequestedPeers(selected));
    }

    pub(crate) fn on_close_requested_peer_picker(&self) {
        self.telegram
            .dispatch(ClientCommand::CloseBotRequestedPeerPicker);
    }

    pub(crate) fn on_refresh_game_scores(&self) {
        self.telegram.dispatch(ClientCommand::RefreshBotGameScores);
    }

    pub(crate) fn on_submit_game_score(&self, update: GameScoreUpdate) {
        self.telegram
            .dispatch(ClientCommand::SubmitBotGameScore(update));
    }

    pub(crate) fn on_share_game_score(&self, target_chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::ShareBotGameScore { target_chat });
    }

    pub(crate) fn on_close_game(&self) {
        self.telegram.dispatch(ClientCommand::CloseBotGame);
    }
}

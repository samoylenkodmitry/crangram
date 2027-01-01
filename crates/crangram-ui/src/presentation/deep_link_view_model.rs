//! Store-scoped ViewModel driving the Telegram deep-link & private-invite preview modal (`D09`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChatId, ClientCommand, DeepLinkPreviewState,
    deep_link_preview::{GiftDecision, GiftOffer, SubscriptionDecision, SubscriptionOffer},
};

use crate::data::{AppServices, DialogsSlice, TelegramRepository};

pub(crate) struct DeepLinkViewModel {
    telegram: TelegramRepository,
    state: StateFlow<DeepLinkPreviewState>,
    dialogs: StateFlow<DialogsSlice>,
    _scope: MainScope,
}

impl DeepLinkViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            state: services.telegram.deep_link_preview(),
            dialogs: services.telegram.dialogs(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<DeepLinkPreviewState> {
        self.state.clone()
    }

    pub(crate) fn dialogs(&self) -> StateFlow<DialogsSlice> {
        self.dialogs.clone()
    }

    pub(crate) fn on_gift_decision(&self, offer: GiftOffer, decision: GiftDecision) {
        self.telegram
            .dispatch(ClientCommand::DecideGift { offer, decision });
    }

    pub(crate) fn on_subscription(&self, offer: SubscriptionOffer, decision: SubscriptionDecision) {
        self.telegram
            .dispatch(ClientCommand::DecideSubscription { offer, decision });
    }

    pub(crate) fn on_confirm_invite(&self, hash: String) {
        self.telegram
            .dispatch(ClientCommand::ConfirmPrivateInviteJoin { hash });
    }

    pub(crate) fn on_open_story(&self, peer: ChatId, id: i32) {
        self.telegram.dispatch(ClientCommand::OpenStoryViewer {
            peer,
            story_id: Some(id),
        });
        self.telegram.dispatch(ClientCommand::CloseDeepLinkPreview);
    }

    pub(crate) fn on_open_chat(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::CloseDeepLinkPreview);
        self.telegram.dispatch(ClientCommand::OpenChat(Some(chat)));
    }

    pub(crate) fn on_confirm_bot_start(&self, target_chat: Option<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::ConfirmBotStart { target_chat });
    }

    pub(crate) fn on_install_sticker_pack(&self, short_name: String) {
        self.telegram
            .dispatch(ClientCommand::ConfirmInstallStickerPack { short_name });
    }

    pub(crate) fn on_join_folder(&self, slug: String) {
        self.telegram
            .dispatch(ClientCommand::ConfirmJoinFolderInvite { slug });
    }

    pub(crate) fn on_refresh_auction(&self, slug: &str) {
        if matches!(&self.state.value().preview, Some(crangram_client::DeepLinkPreview::Auction {slug: current, ..}) if current == slug)
        {
            self.telegram
                .dispatch(ClientCommand::OpenTelegramLink(format!(
                    "tg://stargift_auction?slug={slug}"
                )));
        }
    }

    pub(crate) fn on_open_business_draft(&self, preview_id: u64) {
        self.telegram
            .dispatch(ClientCommand::OpenBusinessDraft { preview_id });
    }

    pub(crate) fn on_apply_share(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::ApplyShareIntent { chat });
    }

    pub(crate) fn on_open_conference_link(&self, slug: String) {
        self.telegram.dispatch(ClientCommand::CloseDeepLinkPreview);
        self.telegram
            .dispatch(ClientCommand::OpenConferenceCallLink(slug));
    }

    pub(crate) fn on_open_settings(
        &self,
        page: crangram_client::SettingsLink,
        messages: &super::AppMessages,
    ) {
        if self.state.value().preview == Some(crangram_client::DeepLinkPreview::Settings(page)) {
            self.on_close();
            messages.open_settings(&self.telegram, page);
        }
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseDeepLinkPreview);
    }
}

//! Store-scoped ViewModel for group/channel invite links and pending join requests (`G06`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChatId, ChatInvitesState, ClientCommand, CreateInviteLinkSpec, EditInviteLinkSpec,
    JoinRequestDecision,
};

use crate::data::TelegramRepository;

pub(crate) struct ChatInvitesViewModel {
    _scope: MainScope,
    telegram: TelegramRepository,
}

impl ChatInvitesViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            telegram,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Option<ChatInvitesState>> {
        self.telegram.chat_invites()
    }

    pub(crate) fn on_open(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::LoadChatInvites(chat));
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseChatInvites);
    }

    pub(crate) fn on_create(&self, spec: CreateInviteLinkSpec) {
        self.telegram
            .dispatch(ClientCommand::CreateInviteLink(spec));
    }

    pub(crate) fn on_edit(&self, spec: EditInviteLinkSpec) {
        self.telegram.dispatch(ClientCommand::EditInviteLink(spec));
    }

    pub(crate) fn on_delete_revoked(&self, chat: ChatId, link: String) {
        self.telegram
            .dispatch(ClientCommand::DeleteRevokedInviteLink { chat, link });
    }

    pub(crate) fn on_decide_request(
        &self,
        chat: ChatId,
        user_id: i64,
        decision: JoinRequestDecision,
    ) {
        self.telegram.dispatch(ClientCommand::DecideJoinRequest {
            chat,
            user_id,
            decision,
        });
    }

    pub(crate) fn on_decide_all_requests(
        &self,
        chat: ChatId,
        link: Option<String>,
        decision: JoinRequestDecision,
        review: crangram_client::JoinRequestReview,
    ) {
        self.telegram
            .dispatch(ClientCommand::DecideAllJoinRequests {
                review,
                chat,
                link,
                decision,
            });
    }

    pub(crate) fn on_load_more_active_links(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::LoadMoreInviteLinks {
            chat,
            revoked: false,
        });
    }

    pub(crate) fn on_load_more_revoked_links(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::LoadMoreInviteLinks {
            chat,
            revoked: true,
        });
    }

    pub(crate) fn on_review_invite(&self, chat: ChatId, link: Option<String>) {
        self.telegram
            .dispatch(ClientCommand::ReviewInviteRequests { chat, link });
    }

    pub(crate) fn on_search_requests(&self, chat: ChatId, query: String) {
        self.telegram
            .dispatch(ClientCommand::SearchJoinRequests { chat, query });
    }

    pub(crate) fn on_load_more_requests(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadMoreJoinRequests { chat });
    }
}

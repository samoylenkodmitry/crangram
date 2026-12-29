// Store-scoped ViewModel for paginated member/administrator search, invites, and removals (G04).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ChatId, ClientCommand, MemberActionsState, MemberSearchFilter};

use crate::data::TelegramRepository;

pub(crate) struct MemberActionsViewModel {
    telegram: TelegramRepository,
}

impl MemberActionsViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<MemberActionsState> {
        self.telegram.member_actions()
    }

    pub(crate) fn on_search(&self, chat: ChatId, filter: MemberSearchFilter, query: String) {
        self.telegram.dispatch(ClientCommand::SearchGroupMembers {
            chat,
            filter,
            query,
        });
    }

    pub(crate) fn on_load_more(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadMoreGroupMembers { chat });
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseGroupMembers);
    }

    pub(crate) fn on_invite(&self, chat: ChatId, user_ids: Vec<i64>) {
        self.telegram
            .dispatch(ClientCommand::InviteGroupMembers { chat, user_ids });
    }

    pub(crate) fn on_remove_keep_history(&self, chat: ChatId, user_id: i64) {
        self.telegram.dispatch(ClientCommand::RemoveGroupMember {
            chat,
            user_id,
            revoke_history: false,
        });
    }

    pub(crate) fn on_remove_revoke_history(&self, chat: ChatId, user_id: i64) {
        self.telegram.dispatch(ClientCommand::RemoveGroupMember {
            chat,
            user_id,
            revoke_history: true,
        });
    }
}

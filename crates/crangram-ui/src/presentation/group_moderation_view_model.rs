//! Store-scoped ViewModel for group/channel moderation, admins, default permissions,
//! restrictions, bans, slow mode, and member tags (`G05`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AdminPermissions, AssignGuardBotRequest, ChatId, ClientCommand, GroupModerationState,
    GuardJoinPolicy, MemberRestrictions, ModerationParticipantKind, OwnershipTransferDeparture,
};

use crate::data::TelegramRepository;

pub(crate) struct GroupModerationViewModel {
    _scope: MainScope,
    telegram: TelegramRepository,
}

impl GroupModerationViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            telegram,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<GroupModerationState> {
        self.telegram.group_moderation()
    }

    pub(crate) fn on_open(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::OpenGroupModeration(chat));
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseGroupModeration);
    }

    pub(crate) fn on_load_more(&self, chat: ChatId, kind: ModerationParticipantKind) {
        self.telegram
            .dispatch(ClientCommand::LoadMoreModerationParticipants { chat, kind });
    }

    pub(crate) fn on_update_defaults(&self, chat: ChatId, restrictions: MemberRestrictions) {
        self.telegram
            .dispatch(ClientCommand::UpdateDefaultPermissions { chat, restrictions });
    }

    pub(crate) fn on_set_slow_mode(&self, chat: ChatId, seconds: i32) {
        self.telegram
            .dispatch(ClientCommand::SetSlowMode { chat, seconds });
    }

    pub(crate) fn on_edit_admin(
        &self,
        chat: ChatId,
        user_id: i64,
        rights: AdminPermissions,
        rank: String,
    ) {
        self.telegram.dispatch(ClientCommand::EditAdminRole {
            chat,
            user_id,
            rights,
            rank,
        });
    }

    pub(crate) fn on_edit_restriction(
        &self,
        chat: ChatId,
        user_id: i64,
        restrictions: MemberRestrictions,
    ) {
        self.telegram
            .dispatch(ClientCommand::EditMemberRestriction {
                chat,
                user_id,
                restrictions,
            });
    }

    pub(crate) fn on_edit_rank(&self, chat: ChatId, user_id: i64, rank: String) {
        self.telegram.dispatch(ClientCommand::EditMemberRank {
            chat,
            user_id,
            rank,
        });
    }

    pub(crate) fn on_transfer_ownership(
        &self,
        chat: ChatId,
        user_id: i64,
        password: Option<String>,
        departure: OwnershipTransferDeparture,
    ) {
        self.telegram
            .dispatch(ClientCommand::TransferGroupOwnership {
                chat,
                user_id,
                password,
                departure,
            });
    }

    pub(crate) fn on_assign_guard_bot(
        &self,
        chat: ChatId,
        policy: GuardJoinPolicy,
        guard_bot_id: Option<i64>,
    ) {
        self.telegram
            .dispatch(ClientCommand::AssignGuardBot(AssignGuardBotRequest {
                chat,
                policy,
                guard_bot_id,
            }));
    }

    pub(crate) fn on_open_admin_log(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::OpenAdminLog {
            chat,
            filter: crangram_client::AdminLogFilter::default(),
            query: String::new(),
            admin_ids: Vec::new(),
        });
    }
}

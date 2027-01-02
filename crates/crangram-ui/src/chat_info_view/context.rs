//! What the parts of a profile share.

use crangram_client::{
    MemberSearchFilter,
    model::{ChatId, ClientCommand},
};
use cranpose::prelude::MutableState;
use cranpose_coroflow::Handle;

use crate::{
    data::AppServices,
    presentation::{
        AdminLogViewModel, AppMessages, ChannelBoostViewModel, ChatInvitesViewModel,
        ChatSettingsViewModel, GroupModerationViewModel, MemberActionsViewModel,
        NotifySettingsViewModel,
    },
    theme::CrangramPalette,
};

/// What lies over a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProfilePart {
    /// The photo on a page of its own.
    Photo,
    /// The sheet with the rarer actions.
    More,
    /// The page for those who run the chat.
    Manage,
    Wallpaper,
    Cleanup(crate::presentation::HistoryReview),
    AutoDelete(crate::presentation::HistoryReview),
}

/// The chat of a profile and what its parts act through.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ProfileContext {
    pub(super) chat: ChatId,
    pub(super) is_channel: bool,
    pub(super) services: Handle<AppServices>,
    pub(super) messages: Handle<AppMessages>,
    pub(super) boosts: Handle<ChannelBoostViewModel>,
    pub(super) admin_log: Handle<AdminLogViewModel>,
    pub(super) members: Handle<MemberActionsViewModel>,
    pub(super) settings: Handle<ChatSettingsViewModel>,
    pub(super) moderation: Handle<GroupModerationViewModel>,
    pub(super) invites: Handle<ChatInvitesViewModel>,
    pub(super) notify: Handle<NotifySettingsViewModel>,
    pub(super) part: MutableState<Option<ProfilePart>>,
    /// Whether the cards that few people need are on the page.
    pub(super) has_details: MutableState<bool>,
    pub(super) palette: CrangramPalette,
}

impl ProfileContext {
    pub(super) fn send(&self, command: ClientCommand) {
        self.services.get().telegram.dispatch(command);
    }

    /// Leaves the profile and sends `command`.
    pub(super) fn leave_with(&self, command: ClientCommand) {
        self.send(ClientCommand::CloseChatInfo);
        self.send(command);
    }

    /// Lists the people of the chat.
    pub(super) fn search_members(&self, filter: MemberSearchFilter) {
        self.members
            .get()
            .on_search(self.chat, filter, String::new());
    }

    /// Whether the user `id` is the one who reads this.
    pub(super) fn is_self(&self, id: i64) -> bool {
        let me = self.services.get().telegram.profile().value();
        me.is_some_and(|me| me.user_id == id)
    }

    pub(super) fn open(&self, part: ProfilePart) {
        self.part.set(Some(part));
    }

    pub(super) fn close_part(&self) {
        self.part.set(None);
    }
}

// Store-scoped ViewModel for similar channel recommendations, joined communities, and linked community navigation (G11).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChannelMembershipAction, ChatId, ClientCommand, CommunityCollapseState, CommunityDiscoveryState,
};

use crate::data::TelegramRepository;

pub(crate) struct CommunityDiscoveryViewModel {
    telegram: TelegramRepository,
}

impl CommunityDiscoveryViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<CommunityDiscoveryState>> {
        self.telegram.community_discovery()
    }

    pub(crate) fn on_open_similar(&self, channel: Option<ChatId>) {
        self.telegram
            .dispatch(ClientCommand::OpenSimilarChannels { channel });
    }

    pub(crate) fn on_open_communities(&self) {
        self.telegram.dispatch(ClientCommand::OpenJoinedCommunities);
    }

    pub(crate) fn on_open_community(&self, community_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenCommunity { community_id });
    }

    pub(crate) fn on_toggle_membership(&self, channel_id: i64, action: ChannelMembershipAction) {
        self.telegram
            .dispatch(ClientCommand::ToggleCommunityMembership { channel_id, action });
    }

    pub(crate) fn on_set_collapsed(&self, community_id: i64, state: CommunityCollapseState) {
        self.telegram
            .dispatch(ClientCommand::SetCommunityCollapsed {
                community_id,
                state,
            });
    }

    pub(crate) fn on_open_peer(&self, chat: ChatId, username: Option<&str>) {
        self.telegram
            .dispatch(ClientCommand::CloseCommunityDiscovery);
        self.telegram.dispatch(ClientCommand::CloseChatInfo);
        if let Some(un) = username.filter(|u| !u.is_empty()) {
            self.telegram
                .dispatch(ClientCommand::OpenTelegramLink(format!(
                    "https://t.me/{un}"
                )));
        } else {
            self.telegram.dispatch(ClientCommand::OpenChat(Some(chat)));
        }
    }

    pub(crate) fn on_close_detail(&self) {
        self.telegram.dispatch(ClientCommand::CloseCommunityDetail);
    }

    pub(crate) fn on_close(&self) {
        self.telegram
            .dispatch(ClientCommand::CloseCommunityDiscovery);
    }
}

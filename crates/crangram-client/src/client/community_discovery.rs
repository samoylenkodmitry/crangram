//! Client orchestration for `G11`: similar channel recommendations, joined communities,
//! community membership & dialog-list collapse, and linked community navigation.

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error};
use crate::{
    ChannelMembershipAction, ChatId, CommunityCollapseState, CommunityDetailView,
    CommunityDiscoveryState, CommunityDiscoveryTab, CommunityLinkedPeer, CommunitySummary,
    DirtySlices, LinkedCommunityRef, RecommendedChannelSummary,
    updates::{extract_chat_record, extract_user_record, peer_display_name, peer_to_chat_id},
};

#[derive(Default)]
pub(crate) struct CommunityDiscoveryStore {
    pub(crate) state: CommunityDiscoveryState,
    pub(crate) recommendations_seq: u64,
    pub(crate) communities_seq: u64,
    pub(crate) detail_seq: u64,
    pub(crate) action_seq: u64,
    pub(crate) pending_detail_community_id: Option<i64>,
}

impl CommunityDiscoveryStore {
    pub(crate) fn clear(&mut self) {
        self.state = CommunityDiscoveryState::default();
        self.recommendations_seq = self.recommendations_seq.wrapping_add(1);
        self.communities_seq = self.communities_seq.wrapping_add(1);
        self.detail_seq = self.detail_seq.wrapping_add(1);
        self.action_seq = self.action_seq.wrapping_add(1);
        self.pending_detail_community_id = None;
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    if c.community_discovery.state.recommendations_loading {
        c.community_discovery.state.recommendations_loading = false;
        c.community_discovery.state.recommendations_error =
            Some("Disconnected before similar channels loaded".to_owned());
        c.community_discovery.recommendations_seq =
            c.community_discovery.recommendations_seq.wrapping_add(1);
        changed = true;
    }
    if c.community_discovery.state.communities_loading {
        c.community_discovery.state.communities_loading = false;
        c.community_discovery.state.communities_error =
            Some("Disconnected before joined communities loaded".to_owned());
        c.community_discovery.communities_seq =
            c.community_discovery.communities_seq.wrapping_add(1);
        c.community_discovery.pending_detail_community_id = None;
        changed = true;
    }
    if let Some(detail) = &mut c.community_discovery.state.active_community
        && detail.loading
    {
        detail.loading = false;
        detail.error = Some("Disconnected before community details loaded".to_owned());
        c.community_discovery.detail_seq = c.community_discovery.detail_seq.wrapping_add(1);
        changed = true;
    }
    if c.community_discovery.state.busy_target_id.is_some() {
        c.community_discovery.state.busy_target_id = None;
        c.community_discovery.action_seq = c.community_discovery.action_seq.wrapping_add(1);
        changed = true;
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

pub(crate) fn sync_linked_community_for_chat(c: &mut TelegramClient, chat: Option<ChatId>) {
    let next = chat.and_then(|target| {
        let community_id = match target {
            ChatId::Channel(cid) | ChatId::Group(cid) => {
                c.chats.get(&cid).and_then(|r| r.linked_community_id)
            }
            ChatId::User(uid) => c.users.get(&uid).and_then(|u| u.linked_community_id),
            ChatId::Secret(_) => None,
        }?;
        let title = c
            .chats
            .get(&community_id)
            .map(|r| r.title.clone())
            .or_else(|| {
                c.community_discovery
                    .state
                    .joined_communities
                    .iter()
                    .find(|cm| cm.community_id == community_id)
                    .map(|cm| cm.title.clone())
            });
        Some(LinkedCommunityRef {
            for_chat: target,
            community_id,
            title,
        })
    });
    if c.community_discovery.state.linked_community != next {
        c.community_discovery.state.linked_community = next;
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

pub(crate) fn handle_open_similar_channels(c: &mut TelegramClient, channel: Option<ChatId>) {
    c.community_discovery.recommendations_seq =
        c.community_discovery.recommendations_seq.wrapping_add(1);
    let seq = c.community_discovery.recommendations_seq;

    c.community_discovery.state.open = true;
    c.community_discovery.state.active_tab = CommunityDiscoveryTab::SimilarChannels;
    c.community_discovery.state.active_community = None;
    c.community_discovery.state.source_channel = channel;
    c.community_discovery.state.recommendations_error = None;
    c.community_discovery.state.status_message = None;

    let input_channel = match channel {
        None => {
            "Recommended Channels".clone_into(&mut c.community_discovery.state.source_title);
            None
        }
        Some(ChatId::Channel(cid)) => {
            let Some(record) = c.chats.get(&cid) else {
                "Similar Channels".clone_into(&mut c.community_discovery.state.source_title);
                c.community_discovery.state.recommendations_loading = false;
                c.community_discovery.state.recommendations_error =
                    Some("Channel metadata is not loaded yet".to_owned());
                c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
                return;
            };
            c.community_discovery
                .state
                .source_title
                .clone_from(&record.title);
            if !record.is_broadcast || record.is_megagroup {
                c.community_discovery.state.recommendations_loading = false;
                c.community_discovery.state.recommendations.clear();
                c.community_discovery.state.recommendations_total = None;
                c.community_discovery.state.recommendations_error =
                    Some("Similar channels are available for broadcast channels".to_owned());
                c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
                return;
            }
            Some(enums::InputChannel::InputChannel(types::InputChannel {
                channel_id: cid,
                access_hash: record.access_hash,
            }))
        }
        Some(_) => {
            "Similar Channels".clone_into(&mut c.community_discovery.state.source_title);
            c.community_discovery.state.recommendations_loading = false;
            c.community_discovery.state.recommendations.clear();
            c.community_discovery.state.recommendations_total = None;
            c.community_discovery.state.recommendations_error =
                Some("Similar channels are available for broadcast channels".to_owned());
            c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
            return;
        }
    };

    c.community_discovery.state.recommendations_loading = true;
    c.community_discovery.state.recommendations.clear();
    c.community_discovery.state.recommendations_total = None;

    let req = functions::channels::GetChannelRecommendations {
        channel: input_channel,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetChannelRecommendations { seq });
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_channel_recommendations(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.community_discovery.recommendations_seq {
        return;
    }
    c.community_discovery.state.recommendations_loading = false;
    let Ok(chats_enum) = enums::messages::Chats::from_bytes(body) else {
        c.community_discovery.state.recommendations_error =
            Some("Unable to decode recommended channels".to_owned());
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };

    let (total, raw_chats) = match chats_enum {
        enums::messages::Chats::Chats(ch) => (Some(ch.chats.len() as i32), ch.chats),
        enums::messages::Chats::Slice(sl) => (Some(sl.count), sl.chats),
    };

    let mut items = Vec::new();
    for raw in &raw_chats {
        if let Some(rec) = extract_chat_record(raw) {
            c.chats.insert(rec.id, rec);
        }
        if let enums::Chat::Channel(ch) = raw {
            let joined = !ch.left || c.dialogs.contains_key(&ChatId::Channel(ch.id).stable_key());
            items.push(RecommendedChannelSummary {
                channel_id: ch.id,
                access_hash: ch.access_hash.unwrap_or(0),
                title: ch.title.clone(),
                username: ch.username.clone().filter(|u| !u.is_empty()),
                subscribers_count: ch.participants_count,
                verified: ch.verified,
                joined,
                linked_community_id: ch.linked_community_id,
            });
        }
    }

    c.community_discovery.state.recommendations_total = total;
    c.community_discovery.state.recommendations = items;
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_recommendations_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.community_discovery.recommendations_seq {
        return;
    }
    c.community_discovery.state.recommendations_loading = false;
    c.community_discovery.state.recommendations_error = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_open_joined_communities(c: &mut TelegramClient) {
    c.community_discovery.communities_seq = c.community_discovery.communities_seq.wrapping_add(1);
    let seq = c.community_discovery.communities_seq;
    c.community_discovery.state.open = true;
    c.community_discovery.state.active_tab = CommunityDiscoveryTab::Communities;
    c.community_discovery.state.active_community = None;
    c.community_discovery.state.communities_loading = true;
    c.community_discovery.state.communities_error = None;
    c.community_discovery.state.status_message = None;
    c.community_discovery.pending_detail_community_id = None;

    c.send_rpc_tracked(
        &functions::communities::GetJoinedCommunities,
        PendingRpc::GetJoinedCommunities { seq },
    );
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_joined_communities(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.community_discovery.communities_seq {
        return;
    }
    c.community_discovery.state.communities_loading = false;
    let Ok(chats_enum) = enums::messages::Chats::from_bytes(body) else {
        c.community_discovery.state.communities_error =
            Some("Unable to decode joined communities".to_owned());
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };

    let raw_chats = match chats_enum {
        enums::messages::Chats::Chats(ch) => ch.chats,
        enums::messages::Chats::Slice(sl) => sl.chats,
    };

    let mut list = Vec::new();
    for raw in &raw_chats {
        if let Some(rec) = extract_chat_record(raw) {
            c.chats.insert(rec.id, rec);
        }
        if let enums::Chat::Community(cm) = raw {
            list.push(CommunitySummary {
                community_id: cm.id,
                access_hash: cm.access_hash.unwrap_or(0),
                title: cm.title.clone(),
                creator: cm.creator,
                joined: !cm.left,
                collapsed_in_dialogs: cm.collapsed_in_dialogs,
                can_manage: cm.creator || cm.admin_rights.is_some(),
            });
        }
    }

    c.community_discovery.state.joined_communities = list;
    if let Some(link) = &mut c.community_discovery.state.linked_community
        && link.title.is_none()
        && let Some(found) = c
            .community_discovery
            .state
            .joined_communities
            .iter()
            .find(|cm| cm.community_id == link.community_id)
    {
        link.title = Some(found.title.clone());
    }

    if let Some(pending_id) = c.community_discovery.pending_detail_community_id.take() {
        dispatch_community_full(c, pending_id);
        return;
    }

    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_communities_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.community_discovery.communities_seq {
        return;
    }
    c.community_discovery.state.communities_loading = false;
    c.community_discovery.state.communities_error = Some(format_rpc_error(error));
    if let Some(pending_id) = c.community_discovery.pending_detail_community_id.take()
        && let Some(detail) = &mut c.community_discovery.state.active_community
        && detail.community.community_id == pending_id
    {
        detail.loading = false;
        detail.error = Some(format_rpc_error(error));
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_open_community(c: &mut TelegramClient, community_id: i64) {
    c.community_discovery.state.open = true;
    c.community_discovery.state.active_tab = CommunityDiscoveryTab::Communities;
    c.community_discovery.state.status_message = None;

    let cached_summary = community_summary_from_cache(c, community_id);
    if cached_summary.access_hash == 0 {
        c.community_discovery.state.active_community = Some(CommunityDetailView {
            community: cached_summary,
            about: String::new(),
            admins_count: None,
            kicked_count: None,
            pending_link_requests: 0,
            linked_peers: Vec::new(),
            loading: true,
            error: None,
        });
        c.community_discovery.communities_seq =
            c.community_discovery.communities_seq.wrapping_add(1);
        let seq = c.community_discovery.communities_seq;
        c.community_discovery.state.communities_loading = true;
        c.community_discovery.pending_detail_community_id = Some(community_id);
        c.send_rpc_tracked(
            &functions::communities::GetJoinedCommunities,
            PendingRpc::GetJoinedCommunities { seq },
        );
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    }

    dispatch_community_full(c, community_id);
}

fn dispatch_community_full(c: &mut TelegramClient, community_id: i64) {
    let summary = community_summary_from_cache(c, community_id);
    if summary.access_hash == 0 {
        c.community_discovery.state.active_community = Some(CommunityDetailView {
            community: summary,
            about: String::new(),
            admins_count: None,
            kicked_count: None,
            pending_link_requests: 0,
            linked_peers: Vec::new(),
            loading: false,
            error: Some("Community metadata is not available on this account".to_owned()),
        });
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    }

    c.community_discovery.detail_seq = c.community_discovery.detail_seq.wrapping_add(1);
    let seq = c.community_discovery.detail_seq;
    let access_hash = summary.access_hash;
    c.community_discovery.state.active_community = Some(CommunityDetailView {
        community: summary,
        about: String::new(),
        admins_count: None,
        kicked_count: None,
        pending_link_requests: 0,
        linked_peers: Vec::new(),
        loading: true,
        error: None,
    });

    let req = functions::channels::GetFullChannel {
        channel: enums::InputChannel::InputChannel(types::InputChannel {
            channel_id: community_id,
            access_hash,
        }),
    };
    c.send_rpc_tracked(&req, PendingRpc::GetCommunityFull { community_id, seq });
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_community_full(c: &mut TelegramClient, community_id: i64, seq: u64, body: &[u8]) {
    if seq != c.community_discovery.detail_seq {
        return;
    }
    let Ok(full) = types::messages::ChatFull::from_bytes(body) else {
        if let Some(detail) = &mut c.community_discovery.state.active_community
            && detail.community.community_id == community_id
        {
            detail.loading = false;
            detail.error = Some("Unable to decode community details".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };

    let mut resp_chats = HashMap::new();
    for ch in &full.chats {
        if let Some(rec) = extract_chat_record(ch) {
            c.chats.insert(rec.id, rec.clone());
            resp_chats.insert(rec.id, rec);
        }
    }
    let mut resp_users = HashMap::new();
    for u in &full.users {
        if let Some(rec) = extract_user_record(u, 0) {
            c.users.insert(rec.id, rec.clone());
            resp_users.insert(rec.id, rec);
        }
    }

    let enums::ChatFull::CommunityFull(cf) = full.full_chat else {
        if let Some(detail) = &mut c.community_discovery.state.active_community
            && detail.community.community_id == community_id
        {
            detail.loading = false;
            detail.error = Some("Server did not return community details".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };

    let mut linked_peers = Vec::new();
    for lp in cf.linked_peers {
        let chat_id = peer_to_chat_id(&lp.peer);
        let title = match &lp.peer {
            enums::Peer::Channel(p) => resp_chats
                .get(&p.channel_id)
                .or_else(|| c.chats.get(&p.channel_id))
                .map_or_else(
                    || peer_display_name(&resp_users, &resp_chats, &lp.peer),
                    |r| r.title.clone(),
                ),
            enums::Peer::Chat(p) => resp_chats
                .get(&p.chat_id)
                .or_else(|| c.chats.get(&p.chat_id))
                .map_or_else(
                    || peer_display_name(&resp_users, &resp_chats, &lp.peer),
                    |r| r.title.clone(),
                ),
            enums::Peer::User(p) => resp_users
                .get(&p.user_id)
                .or_else(|| c.users.get(&p.user_id))
                .map_or_else(
                    || peer_display_name(&resp_users, &resp_chats, &lp.peer),
                    crate::updates::UserRecord::display_name,
                ),
        };
        let (username, subscribers_count, is_broadcast, joined) = match chat_id {
            ChatId::Channel(cid) | ChatId::Group(cid) => {
                let rec = resp_chats.get(&cid).or_else(|| c.chats.get(&cid));
                let joined =
                    rec.is_some_and(|r| !r.left) || c.dialogs.contains_key(&chat_id.stable_key());
                (
                    rec.and_then(|r| r.username.clone())
                        .filter(|u| !u.is_empty()),
                    rec.and_then(|r| r.participants_count),
                    rec.is_some_and(|r| r.is_broadcast && !r.is_megagroup),
                    joined,
                )
            }
            ChatId::User(uid) => {
                let rec = resp_users.get(&uid).or_else(|| c.users.get(&uid));
                (
                    rec.and_then(|u| u.username.clone())
                        .filter(|u| !u.is_empty()),
                    None,
                    false,
                    c.dialogs.contains_key(&chat_id.stable_key()),
                )
            }
            ChatId::Secret(_) => (None, None, false, false),
        };
        linked_peers.push(CommunityLinkedPeer {
            chat_id,
            title,
            username,
            subscribers_count,
            is_broadcast,
            can_view_history: lp.can_view_history,
            visible: lp.visible.unwrap_or(true),
            joined,
        });
    }

    let updated_summary = community_summary_from_cache(c, community_id);
    if let Some(detail) = &mut c.community_discovery.state.active_community
        && detail.community.community_id == community_id
    {
        detail.community = updated_summary;
        detail.about = cf.about;
        detail.admins_count = cf.admins_count;
        detail.kicked_count = cf.kicked_count;
        detail.pending_link_requests = cf.peer_link_requests_pending.unwrap_or(0);
        detail.linked_peers = linked_peers;
        detail.loading = false;
        detail.error = None;
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_community_detail_error(
    c: &mut TelegramClient,
    community_id: i64,
    seq: u64,
    error: &RpcErrorInfo,
) {
    if seq != c.community_discovery.detail_seq {
        return;
    }
    if let Some(detail) = &mut c.community_discovery.state.active_community
        && detail.community.community_id == community_id
    {
        detail.loading = false;
        detail.error = Some(format_rpc_error(error));
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_toggle_membership(
    c: &mut TelegramClient,
    channel_id: i64,
    action: ChannelMembershipAction,
) {
    if c.community_discovery.state.busy_target_id.is_some() {
        return;
    }
    let Some(access_hash) = resolve_channel_access_hash(c, channel_id) else {
        c.community_discovery.state.status_message =
            Some("Channel access hash is missing — reload and try again".to_owned());
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };

    c.community_discovery.action_seq = c.community_discovery.action_seq.wrapping_add(1);
    let seq = c.community_discovery.action_seq;
    c.community_discovery.state.busy_target_id = Some(channel_id);
    c.community_discovery.state.status_message = None;

    let channel = enums::InputChannel::InputChannel(types::InputChannel {
        channel_id,
        access_hash,
    });
    match action {
        ChannelMembershipAction::Join => {
            let req = functions::channels::JoinChannel {
                for_news: false,
                channel,
            };
            c.send_rpc_tracked(
                &req,
                PendingRpc::ToggleDiscoveryMembership {
                    channel_id,
                    action,
                    seq,
                },
            );
        }
        ChannelMembershipAction::Leave => {
            let req = functions::channels::LeaveChannel { channel };
            c.send_rpc_tracked(
                &req,
                PendingRpc::ToggleDiscoveryMembership {
                    channel_id,
                    action,
                    seq,
                },
            );
        }
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_membership_updated(
    c: &mut TelegramClient,
    channel_id: i64,
    action: ChannelMembershipAction,
    seq: u64,
    body: &[u8],
    now_ms: u64,
) {
    if seq != c.community_discovery.action_seq {
        return;
    }
    c.community_discovery.state.busy_target_id = None;
    let joined = matches!(action, ChannelMembershipAction::Join);

    super::sync::handle_updates_bytes(c, body, now_ms);
    if let Some(rec) = c.chats.get_mut(&channel_id) {
        rec.left = !joined;
    }
    for rec in &mut c.community_discovery.state.recommendations {
        if rec.channel_id == channel_id {
            rec.joined = joined;
        }
    }
    for cm in &mut c.community_discovery.state.joined_communities {
        if cm.community_id == channel_id {
            cm.joined = joined;
        }
    }
    if let Some(detail) = &mut c.community_discovery.state.active_community {
        if detail.community.community_id == channel_id {
            detail.community.joined = joined;
        }
        for peer in &mut detail.linked_peers {
            if peer.chat_id == ChatId::Channel(channel_id) {
                peer.joined = joined;
            }
        }
    }
    c.community_discovery.state.status_message = Some(if joined {
        "Joined successfully".to_owned()
    } else {
        "Left successfully".to_owned()
    });
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_set_collapsed(
    c: &mut TelegramClient,
    community_id: i64,
    state: CommunityCollapseState,
) {
    if c.community_discovery.state.busy_target_id.is_some() {
        return;
    }
    let Some(access_hash) = resolve_channel_access_hash(c, community_id) else {
        c.community_discovery.state.status_message =
            Some("Community access hash is missing — reload and try again".to_owned());
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };

    c.community_discovery.action_seq = c.community_discovery.action_seq.wrapping_add(1);
    let seq = c.community_discovery.action_seq;
    c.community_discovery.state.busy_target_id = Some(community_id);
    c.community_discovery.state.status_message = None;

    let req = functions::communities::ToggleCommunityCollapsedInDialogs {
        collapsed: state.is_collapsed(),
        community: enums::InputChannel::InputChannel(types::InputChannel {
            channel_id: community_id,
            access_hash,
        }),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::ToggleCommunityCollapsed {
            community_id,
            state,
            seq,
        },
    );
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_collapse_updated(
    c: &mut TelegramClient,
    community_id: i64,
    state: CommunityCollapseState,
    seq: u64,
    body: &[u8],
    now_ms: u64,
) {
    if seq != c.community_discovery.action_seq {
        return;
    }
    c.community_discovery.state.busy_target_id = None;
    let collapsed = state.is_collapsed();

    super::sync::handle_updates_bytes(c, body, now_ms);
    if let Some(rec) = c.chats.get_mut(&community_id) {
        rec.collapsed_in_dialogs = collapsed;
    }
    for cm in &mut c.community_discovery.state.joined_communities {
        if cm.community_id == community_id {
            cm.collapsed_in_dialogs = collapsed;
        }
    }
    if let Some(detail) = &mut c.community_discovery.state.active_community
        && detail.community.community_id == community_id
    {
        detail.community.collapsed_in_dialogs = collapsed;
    }
    c.community_discovery.state.status_message = Some(if collapsed {
        "Community collapsed in chat list".to_owned()
    } else {
        "Community expanded in chat list".to_owned()
    });
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_action_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.community_discovery.action_seq {
        return;
    }
    c.community_discovery.state.busy_target_id = None;
    c.community_discovery.state.status_message = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_close_community_detail(c: &mut TelegramClient) {
    c.community_discovery.detail_seq = c.community_discovery.detail_seq.wrapping_add(1);
    c.community_discovery.pending_detail_community_id = None;
    c.community_discovery.state.active_community = None;
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    let linked = c.community_discovery.state.linked_community.clone();
    c.community_discovery.clear();
    c.community_discovery.state.linked_community = linked;
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

fn resolve_channel_access_hash(c: &TelegramClient, id: i64) -> Option<i64> {
    if let Some(rec) = c.chats.get(&id)
        && rec.access_hash != 0
    {
        return Some(rec.access_hash);
    }
    if let Some(rec) = c
        .community_discovery
        .state
        .recommendations
        .iter()
        .find(|r| r.channel_id == id && r.access_hash != 0)
    {
        return Some(rec.access_hash);
    }
    if let Some(cm) = c
        .community_discovery
        .state
        .joined_communities
        .iter()
        .find(|cm| cm.community_id == id && cm.access_hash != 0)
    {
        return Some(cm.access_hash);
    }
    None
}

fn community_summary_from_cache(c: &TelegramClient, community_id: i64) -> CommunitySummary {
    if let Some(cm) = c
        .community_discovery
        .state
        .joined_communities
        .iter()
        .find(|cm| cm.community_id == community_id)
    {
        return cm.clone();
    }
    if let Some(rec) = c.chats.get(&community_id) {
        return CommunitySummary {
            community_id,
            access_hash: rec.access_hash,
            title: rec.title.clone(),
            creator: rec.is_creator,
            joined: !rec.left,
            collapsed_in_dialogs: rec.collapsed_in_dialogs,
            can_manage: rec.is_creator || rec.can_change_info,
        };
    }
    CommunitySummary {
        community_id,
        access_hash: 0,
        title: format!("Community #{community_id}"),
        creator: false,
        joined: false,
        collapsed_in_dialogs: false,
        can_manage: false,
    }
}

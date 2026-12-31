//! Client orchestration for channel/supergroup statistics, async graph loading, and
//! paginated public post forwards (`G10`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error};
use crate::{
    BroadcastStatsSummary, ChatId, ChatStatsPayload, ChatStatsState, DirtySlices,
    MegagroupStatsSummary, MessageStatsSummary, PUBLIC_FORWARDS_PAGE_LIMIT, PostInteractionRow,
    PublicForwardEntry, StatsDateRange, StatsGraphCard, StatsGraphSlot, StatsGraphState,
    StatsMetricValue, StatsPercentMetric, TopGroupAdmin, TopGroupInviter, TopGroupPoster,
    parse_stats_graph_json,
    updates::{peer_display_name, peer_to_chat_id},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForwardsPageMode {
    Replace,
    Append,
}

#[derive(Default)]
pub(crate) struct ChatStatsStore {
    pub(crate) state: ChatStatsState,
    pub(crate) overview_seq: u64,
    pub(crate) revenue_seq: u64,
    pub(crate) message_seq: u64,
}

impl ChatStatsStore {
    pub(crate) fn clear(&mut self) {
        self.state = ChatStatsState::default();
        self.overview_seq = self.overview_seq.wrapping_add(1);
        self.message_seq = self.message_seq.wrapping_add(1);
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    if let Some(ChatStatsPayload::Broadcast(summary)) = &mut c.chat_stats.state.payload
        && matches!(
            *summary.revenue,
            crate::ChannelRevenue::Loading(_) | crate::ChannelRevenue::Ready(_)
        )
    {
        summary.revenue = crate::ChannelRevenue::Unloaded.into();
        changed = true;
    }
    if c.chat_stats.state.loading {
        c.chat_stats.state.loading = false;
        c.chat_stats.state.error = Some("Disconnected before statistics loaded".to_owned());
        c.chat_stats.overview_seq = c.chat_stats.overview_seq.wrapping_add(1);
        changed = true;
    }
    if let Some(graphs) = overview_graphs_mut(c) {
        for card in graphs {
            if let StatsGraphState::AsyncPending { loading, .. } = &mut card.state
                && *loading
            {
                *loading = false;
                changed = true;
            }
        }
    }
    if let Some(msg_stats) = &mut c.chat_stats.state.message_stats {
        if msg_stats.loading || msg_stats.loading_more_forwards {
            msg_stats.loading = false;
            msg_stats.loading_more_forwards = false;
            msg_stats.error = Some("Disconnected before post statistics loaded".to_owned());
            c.chat_stats.message_seq = c.chat_stats.message_seq.wrapping_add(1);
            changed = true;
        }
        if let StatsGraphState::AsyncPending { loading, .. } = &mut msg_stats.views_graph
            && *loading
        {
            *loading = false;
            changed = true;
        }
        if let StatsGraphState::AsyncPending { loading, .. } = &mut msg_stats.reactions_graph
            && *loading
        {
            *loading = false;
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
    }
}

pub(crate) fn handle_open_chat_stats(c: &mut TelegramClient, chat: ChatId) {
    let title = c
        .dialogs
        .get(&chat.stable_key())
        .map(|d| d.title.clone())
        .or_else(|| {
            if let ChatId::Channel(cid) = chat {
                c.chats.get(&cid).map(|ch| ch.title.clone())
            } else {
                None
            }
        })
        .unwrap_or_else(|| "Statistics".to_owned());

    c.chat_stats.overview_seq = c.chat_stats.overview_seq.wrapping_add(1);
    let seq = c.chat_stats.overview_seq;
    c.chat_stats.message_seq = c.chat_stats.message_seq.wrapping_add(1);

    let ChatId::Channel(channel_id) = chat else {
        c.chat_stats.state = ChatStatsState {
            open: true,
            chat: Some(chat),
            title,
            loading: false,
            error: Some(
                "Statistics are available for broadcast channels and supergroups".to_owned(),
            ),
            payload: None,
            message_stats: None,
        };
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
        return;
    };

    let Some(record) = c.chats.get(&channel_id) else {
        c.chat_stats.state = ChatStatsState {
            open: true,
            chat: Some(chat),
            title,
            loading: false,
            error: Some("Channel metadata is not loaded yet".to_owned()),
            payload: None,
            message_stats: None,
        };
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
        return;
    };

    let is_broadcast = record.is_broadcast && !record.is_megagroup;
    let channel = enums::InputChannel::InputChannel(types::InputChannel {
        channel_id,
        access_hash: record.access_hash,
    });
    let dark = c.dark_theme_override.unwrap_or(false);

    c.chat_stats.state = ChatStatsState {
        open: true,
        chat: Some(chat),
        title,
        loading: true,
        error: None,
        payload: None,
        message_stats: None,
    };

    if is_broadcast {
        let req = functions::stats::GetBroadcastStats { dark, channel };
        c.send_rpc_tracked(&req, PendingRpc::GetBroadcastStats { chat, seq });
    } else {
        let req = functions::stats::GetMegagroupStats { dark, channel };
        c.send_rpc_tracked(&req, PendingRpc::GetMegagroupStats { chat, seq });
    }
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn handle_close_chat_stats(c: &mut TelegramClient) {
    c.chat_stats.overview_seq = c.chat_stats.overview_seq.wrapping_add(1);
    c.chat_stats.message_seq = c.chat_stats.message_seq.wrapping_add(1);
    c.chat_stats.state = ChatStatsState::default();
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_broadcast_stats(c: &mut TelegramClient, chat: ChatId, seq: u64, body: &[u8]) {
    if seq != c.chat_stats.overview_seq || c.chat_stats.state.chat != Some(chat) {
        return;
    }
    c.chat_stats.state.loading = false;
    let Ok(stats) = types::stats::BroadcastStats::from_bytes(body) else {
        c.chat_stats.state.error = Some("Unable to decode channel statistics".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
        return;
    };

    let graphs = vec![
        graph_card(StatsGraphSlot::Growth, "Growth", stats.growth_graph),
        graph_card(
            StatsGraphSlot::Followers,
            "Followers",
            stats.followers_graph,
        ),
        graph_card(StatsGraphSlot::Mute, "Notifications", stats.mute_graph),
        graph_card(
            StatsGraphSlot::TopHours,
            "Views by Hour",
            stats.top_hours_graph,
        ),
        graph_card(
            StatsGraphSlot::Interactions,
            "Interactions",
            stats.interactions_graph,
        ),
        graph_card(
            StatsGraphSlot::ViewsBySource,
            "Views by Source",
            stats.views_by_source_graph,
        ),
        graph_card(
            StatsGraphSlot::NewFollowersBySource,
            "New Followers by Source",
            stats.new_followers_by_source_graph,
        ),
        graph_card(
            StatsGraphSlot::Languages,
            "Languages",
            stats.languages_graph,
        ),
        graph_card(
            StatsGraphSlot::ReactionsByEmotion,
            "Reactions by Emotion",
            stats.reactions_by_emotion_graph,
        ),
    ];

    let recent_posts = stats
        .recent_posts_interactions
        .into_iter()
        .map(|row| match row {
            enums::PostInteractionCounters::Message(m) => PostInteractionRow {
                message_id: m.msg_id,
                is_story: false,
                views: m.views,
                forwards: m.forwards,
                reactions: m.reactions,
            },
            enums::PostInteractionCounters::Story(s) => PostInteractionRow {
                message_id: s.story_id,
                is_story: true,
                views: s.views,
                forwards: s.forwards,
                reactions: s.reactions,
            },
        })
        .collect();

    c.chat_stats.state.payload = Some(ChatStatsPayload::Broadcast(BroadcastStatsSummary {
        revenue: super::channel_revenue::initial(c, chat).into(),
        period: StatsDateRange {
            min_date: stats.period.min_date,
            max_date: stats.period.max_date,
        },
        followers: abs_metric(stats.followers),
        views_per_post: abs_metric(stats.views_per_post),
        shares_per_post: abs_metric(stats.shares_per_post),
        reactions_per_post: abs_metric(stats.reactions_per_post),
        views_per_story: abs_metric(stats.views_per_story),
        shares_per_story: abs_metric(stats.shares_per_story),
        reactions_per_story: abs_metric(stats.reactions_per_story),
        enabled_notifications: StatsPercentMetric::from_ratio(
            stats.enabled_notifications.part,
            stats.enabled_notifications.total,
        ),
        graphs,
        recent_posts,
    }));
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_megagroup_stats(c: &mut TelegramClient, chat: ChatId, seq: u64, body: &[u8]) {
    if seq != c.chat_stats.overview_seq || c.chat_stats.state.chat != Some(chat) {
        return;
    }
    c.chat_stats.state.loading = false;
    let Ok(stats) = types::stats::MegagroupStats::from_bytes(body) else {
        c.chat_stats.state.error = Some("Unable to decode supergroup statistics".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
        return;
    };

    let mut names: HashMap<i64, String> = HashMap::new();
    for user in &stats.users {
        if let enums::User::User(u) = user {
            let full = format!(
                "{} {}",
                u.first_name.as_deref().unwrap_or(""),
                u.last_name.as_deref().unwrap_or("")
            )
            .trim()
            .to_owned();
            let label = if !full.is_empty() {
                full
            } else if let Some(un) = u.username.as_deref().filter(|s| !s.is_empty()) {
                format!("@{un}")
            } else {
                format!("User {}", u.id)
            };
            names.insert(u.id, label);
        }
    }
    let resolve_user = |uid: i64| -> String {
        names
            .get(&uid)
            .cloned()
            .or_else(|| {
                c.users
                    .get(&uid)
                    .map(crate::updates::UserRecord::display_name)
            })
            .unwrap_or_else(|| format!("User {uid}"))
    };

    let graphs = vec![
        graph_card(StatsGraphSlot::Growth, "Growth", stats.growth_graph),
        graph_card(StatsGraphSlot::Followers, "Members", stats.members_graph),
        graph_card(
            StatsGraphSlot::NewFollowersBySource,
            "New Members by Source",
            stats.new_members_by_source_graph,
        ),
        graph_card(
            StatsGraphSlot::Languages,
            "Languages",
            stats.languages_graph,
        ),
        graph_card(StatsGraphSlot::Messages, "Messages", stats.messages_graph),
        graph_card(StatsGraphSlot::Actions, "Actions", stats.actions_graph),
        graph_card(StatsGraphSlot::TopHours, "Top Hours", stats.top_hours_graph),
        graph_card(StatsGraphSlot::Weekdays, "Top Days", stats.weekdays_graph),
    ];

    let top_posters = stats
        .top_posters
        .into_iter()
        .map(|p| TopGroupPoster {
            user_id: p.user_id,
            display_name: resolve_user(p.user_id),
            messages: p.messages,
            avg_chars: p.avg_chars,
        })
        .collect();
    let top_admins = stats
        .top_admins
        .into_iter()
        .map(|a| TopGroupAdmin {
            user_id: a.user_id,
            display_name: resolve_user(a.user_id),
            deleted: a.deleted,
            kicked: a.kicked,
            banned: a.banned,
        })
        .collect();
    let top_inviters = stats
        .top_inviters
        .into_iter()
        .map(|i| TopGroupInviter {
            user_id: i.user_id,
            display_name: resolve_user(i.user_id),
            invitations: i.invitations,
        })
        .collect();

    c.chat_stats.state.payload = Some(ChatStatsPayload::Megagroup(MegagroupStatsSummary {
        period: StatsDateRange {
            min_date: stats.period.min_date,
            max_date: stats.period.max_date,
        },
        members: abs_metric(stats.members),
        messages: abs_metric(stats.messages),
        viewers: abs_metric(stats.viewers),
        posters: abs_metric(stats.posters),
        graphs,
        top_posters,
        top_admins,
        top_inviters,
    }));
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn handle_load_async_graph(c: &mut TelegramClient, slot: StatsGraphSlot, token: String) {
    if token.is_empty() || !c.link.is_ready() {
        return;
    }
    let seq = if matches!(
        slot,
        StatsGraphSlot::MessageViews | StatsGraphSlot::MessageReactions
    ) {
        c.chat_stats.message_seq
    } else {
        c.chat_stats.overview_seq
    };
    set_graph_loading(c, slot);
    let req = functions::stats::LoadAsyncGraph { token, x: None };
    c.send_rpc_tracked(&req, PendingRpc::LoadStatsAsyncGraph { slot, seq });
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_async_graph(c: &mut TelegramClient, slot: StatsGraphSlot, seq: u64, body: &[u8]) {
    let expected = if matches!(
        slot,
        StatsGraphSlot::MessageViews | StatsGraphSlot::MessageReactions
    ) {
        c.chat_stats.message_seq
    } else {
        c.chat_stats.overview_seq
    };
    if seq != expected {
        return;
    }
    let next = match enums::StatsGraph::from_bytes(body) {
        Ok(graph) => decode_graph(graph),
        Err(_) => StatsGraphState::Unavailable("Unable to decode chart data".to_owned()),
    };
    apply_graph_state(c, slot, next);
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn handle_open_message_stats(c: &mut TelegramClient, chat: ChatId, message_id: i32) {
    let ChatId::Channel(channel_id) = chat else {
        c.chat_stats.state.error =
            Some("Post statistics are available for broadcast channel posts".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
        return;
    };
    let Some(record) = c.chats.get(&channel_id) else {
        return;
    };
    let channel = enums::InputChannel::InputChannel(types::InputChannel {
        channel_id,
        access_hash: record.access_hash,
    });
    let dark = c.dark_theme_override.unwrap_or(false);
    c.chat_stats.message_seq = c.chat_stats.message_seq.wrapping_add(1);
    let seq = c.chat_stats.message_seq;

    c.chat_stats.state.open = true;
    c.chat_stats.state.chat = Some(chat);
    if c.chat_stats.state.title.is_empty() {
        c.chat_stats.state.title.clone_from(&record.title);
    }
    c.chat_stats.state.message_stats = Some(MessageStatsSummary {
        message_id,
        loading: true,
        error: None,
        views_graph: StatsGraphState::Unavailable("Loading…".to_owned()),
        reactions_graph: StatsGraphState::Unavailable("Loading…".to_owned()),
        public_forwards_total: 0,
        public_forwards: Vec::new(),
        next_offset: None,
        loading_more_forwards: false,
    });

    c.send_rpc_tracked(
        &functions::stats::GetMessageStats {
            dark,
            channel: channel.clone(),
            msg_id: message_id,
        },
        PendingRpc::GetMessageStats {
            chat,
            message_id,
            seq,
        },
    );
    c.send_rpc_tracked(
        &functions::stats::GetMessagePublicForwards {
            channel,
            msg_id: message_id,
            offset: String::new(),
            limit: PUBLIC_FORWARDS_PAGE_LIMIT,
        },
        PendingRpc::GetMessagePublicForwards {
            chat,
            message_id,
            seq,
            mode: ForwardsPageMode::Replace,
        },
    );
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn handle_load_more_public_forwards(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i32,
) {
    let ChatId::Channel(channel_id) = chat else {
        return;
    };
    let Some(record) = c.chats.get(&channel_id) else {
        return;
    };
    let Some(msg_stats) = &mut c.chat_stats.state.message_stats else {
        return;
    };
    if msg_stats.message_id != message_id || msg_stats.loading_more_forwards {
        return;
    }
    let Some(offset) = msg_stats.next_offset.clone().filter(|o| !o.is_empty()) else {
        return;
    };
    msg_stats.loading_more_forwards = true;
    let seq = c.chat_stats.message_seq;
    let channel = enums::InputChannel::InputChannel(types::InputChannel {
        channel_id,
        access_hash: record.access_hash,
    });
    c.send_rpc_tracked(
        &functions::stats::GetMessagePublicForwards {
            channel,
            msg_id: message_id,
            offset,
            limit: PUBLIC_FORWARDS_PAGE_LIMIT,
        },
        PendingRpc::GetMessagePublicForwards {
            chat,
            message_id,
            seq,
            mode: ForwardsPageMode::Append,
        },
    );
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn handle_close_message_stats(c: &mut TelegramClient) {
    c.chat_stats.message_seq = c.chat_stats.message_seq.wrapping_add(1);
    c.chat_stats.state.message_stats = None;
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_message_stats(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i32,
    seq: u64,
    body: &[u8],
) {
    if seq != c.chat_stats.message_seq || c.chat_stats.state.chat != Some(chat) {
        return;
    }
    let Some(msg_stats) = &mut c.chat_stats.state.message_stats else {
        return;
    };
    if msg_stats.message_id != message_id {
        return;
    }
    msg_stats.loading = false;
    match types::stats::MessageStats::from_bytes(body) {
        Ok(stats) => {
            msg_stats.views_graph = decode_graph(stats.views_graph);
            msg_stats.reactions_graph = decode_graph(stats.reactions_by_emotion_graph);
        }
        Err(_) => {
            msg_stats.error = Some("Unable to decode post statistics".to_owned());
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_public_forwards(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i32,
    seq: u64,
    mode: ForwardsPageMode,
    body: &[u8],
) {
    if seq != c.chat_stats.message_seq || c.chat_stats.state.chat != Some(chat) {
        return;
    }
    let Ok(resp) = types::stats::PublicForwards::from_bytes(body) else {
        if let Some(msg_stats) = &mut c.chat_stats.state.message_stats {
            msg_stats.loading_more_forwards = false;
        }
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
        return;
    };

    let mut resp_chats = HashMap::new();
    for ch in &resp.chats {
        if let Some(rec) = crate::updates::extract_chat_record(ch) {
            resp_chats.insert(rec.id, rec);
        }
    }
    let mut resp_users = HashMap::new();
    for u in &resp.users {
        if let Some(rec) = crate::updates::extract_user_record(u, 0) {
            resp_users.insert(rec.id, rec);
        }
    }

    let mut parsed_rows = Vec::new();
    for fwd in resp.forwards {
        if let enums::PublicForward::Message(pf) = fwd
            && let enums::Message::Message(m) = pf.message
        {
            let fwd_chat = peer_to_chat_id(&m.peer_id);
            let channel_title = match &m.peer_id {
                enums::Peer::Channel(p) => resp_chats
                    .get(&p.channel_id)
                    .or_else(|| c.chats.get(&p.channel_id))
                    .map_or_else(
                        || peer_display_name(&resp_users, &resp_chats, &m.peer_id),
                        |r| r.title.clone(),
                    ),
                enums::Peer::Chat(p) => resp_chats
                    .get(&p.chat_id)
                    .or_else(|| c.chats.get(&p.chat_id))
                    .map_or_else(
                        || peer_display_name(&resp_users, &resp_chats, &m.peer_id),
                        |r| r.title.clone(),
                    ),
                enums::Peer::User(p) => resp_users
                    .get(&p.user_id)
                    .or_else(|| c.users.get(&p.user_id))
                    .map_or_else(
                        || peer_display_name(&resp_users, &resp_chats, &m.peer_id),
                        crate::updates::UserRecord::display_name,
                    ),
            };
            let channel_username = match fwd_chat {
                ChatId::Channel(cid) => resp_chats
                    .get(&cid)
                    .or_else(|| c.chats.get(&cid))
                    .and_then(|r| r.username.clone()),
                _ => None,
            };
            let snippet = m.message.lines().next().unwrap_or("").trim().to_owned();
            parsed_rows.push(PublicForwardEntry {
                chat_id: fwd_chat,
                channel_title,
                channel_username,
                message_id: m.id,
                date: m.date,
                views: m.views,
                forwards: m.forwards,
                snippet,
            });
        }
    }

    if let Some(msg_stats) = &mut c.chat_stats.state.message_stats
        && msg_stats.message_id == message_id
    {
        msg_stats.loading_more_forwards = false;
        msg_stats.public_forwards_total = resp.count;
        msg_stats.next_offset = resp.next_offset.filter(|o| !o.is_empty());
        if mode == ForwardsPageMode::Replace {
            msg_stats.public_forwards.clear();
        }
        for row in parsed_rows {
            if !msg_stats
                .public_forwards
                .iter()
                .any(|e| e.chat_id == row.chat_id && e.message_id == row.message_id)
            {
                msg_stats.public_forwards.push(row);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_overview_error(
    c: &mut TelegramClient,
    chat: ChatId,
    seq: u64,
    error: &RpcErrorInfo,
) {
    if seq != c.chat_stats.overview_seq || c.chat_stats.state.chat != Some(chat) {
        return;
    }
    c.chat_stats.state.loading = false;
    c.chat_stats.state.error = Some(friendly_stats_error(error));
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_async_graph_error(
    c: &mut TelegramClient,
    slot: StatsGraphSlot,
    seq: u64,
    error: &RpcErrorInfo,
) {
    let expected = if matches!(
        slot,
        StatsGraphSlot::MessageViews | StatsGraphSlot::MessageReactions
    ) {
        c.chat_stats.message_seq
    } else {
        c.chat_stats.overview_seq
    };
    if seq != expected {
        return;
    }
    apply_graph_state(
        c,
        slot,
        StatsGraphState::Unavailable(friendly_stats_error(error)),
    );
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

pub(crate) fn on_message_stats_error(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i32,
    seq: u64,
    error: &RpcErrorInfo,
) {
    if seq != c.chat_stats.message_seq || c.chat_stats.state.chat != Some(chat) {
        return;
    }
    if let Some(msg_stats) = &mut c.chat_stats.state.message_stats
        && msg_stats.message_id == message_id
    {
        msg_stats.loading = false;
        msg_stats.loading_more_forwards = false;
        msg_stats.error = Some(friendly_stats_error(error));
    }
    c.mark_dirty_slices(DirtySlices::CHAT_STATS);
}

fn friendly_stats_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "CHAT_ADMIN_REQUIRED" => "Administrator rights are required to view statistics".to_owned(),
        "BROADCAST_REQUIRED" => {
            "Statistics require a broadcast channel or eligible supergroup".to_owned()
        }
        "STATS_NOT_AVAILABLE" | "CHANNEL_TOO_SMALL" => {
            "Statistics are not yet available for this channel or group".to_owned()
        }
        msg if msg.starts_with("STATS_MIGRATE_") => {
            "Statistics are hosted on a separate stats data center".to_owned()
        }
        _ => format_rpc_error(error),
    }
}

fn abs_metric(v: types::StatsAbsValueAndPrev) -> StatsMetricValue {
    StatsMetricValue::from_pair(v.current, v.previous)
}

fn graph_card(slot: StatsGraphSlot, title: &str, graph: enums::StatsGraph) -> StatsGraphCard {
    StatsGraphCard {
        slot,
        title: title.to_owned(),
        state: decode_graph(graph),
    }
}

fn decode_graph(graph: enums::StatsGraph) -> StatsGraphState {
    match graph {
        enums::StatsGraph::StatsGraph(g) => StatsGraphState::Ready {
            series: parse_stats_graph_json(&g.json.data),
            zoom_token: g.zoom_token,
        },
        enums::StatsGraph::Async(a) => StatsGraphState::AsyncPending {
            token: a.token,
            loading: false,
        },
        enums::StatsGraph::Error(e) => StatsGraphState::Unavailable(e.error),
    }
}

fn set_graph_loading(c: &mut TelegramClient, slot: StatsGraphSlot) {
    let update_state = |state: &mut StatsGraphState| {
        if let StatsGraphState::AsyncPending { loading, .. } = state {
            *loading = true;
        }
    };
    match slot {
        StatsGraphSlot::MessageViews => {
            if let Some(m) = &mut c.chat_stats.state.message_stats {
                update_state(&mut m.views_graph);
            }
        }
        StatsGraphSlot::MessageReactions => {
            if let Some(m) = &mut c.chat_stats.state.message_stats {
                update_state(&mut m.reactions_graph);
            }
        }
        _ => {
            if let Some(graphs) = overview_graphs_mut(c)
                && let Some(card) = graphs.iter_mut().find(|g| g.slot == slot)
            {
                update_state(&mut card.state);
            }
        }
    }
}

fn apply_graph_state(c: &mut TelegramClient, slot: StatsGraphSlot, next: StatsGraphState) {
    match slot {
        StatsGraphSlot::MessageViews => {
            if let Some(m) = &mut c.chat_stats.state.message_stats {
                m.views_graph = next;
            }
        }
        StatsGraphSlot::MessageReactions => {
            if let Some(m) = &mut c.chat_stats.state.message_stats {
                m.reactions_graph = next;
            }
        }
        _ => {
            if let Some(graphs) = overview_graphs_mut(c)
                && let Some(card) = graphs.iter_mut().find(|g| g.slot == slot)
            {
                card.state = next;
            }
        }
    }
}

fn overview_graphs_mut(c: &mut TelegramClient) -> Option<&mut Vec<StatsGraphCard>> {
    match c.chat_stats.state.payload.as_mut()? {
        ChatStatsPayload::Broadcast(b) => Some(&mut b.graphs),
        ChatStatsPayload::Megagroup(m) => Some(&mut m.graphs),
    }
}

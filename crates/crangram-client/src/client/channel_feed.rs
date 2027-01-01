//! Client RPC orchestration for Telegram's personalized channel feed (`feed.*`, `L836`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error};
use crate::{
    ChannelFeedAvailability, ChannelFeedDensity, ChannelFeedState, ChannelFeedTab, ChatId,
    DirtySlices, FeedChannelVisibility, FeedInterestCategory, FeedPostEntry, FeedPostFeedback,
    HiddenFeedChannel,
    updates::{extract_chat_record, peer_display_name, peer_to_chat_id},
};

const FEED_PAGE_LIMIT: i32 = 30;

#[derive(Default)]
pub(crate) struct ChannelFeedStore {
    pub(crate) state: ChannelFeedState,
    pub(crate) seq: u64,
}

impl ChannelFeedStore {
    pub(crate) fn clear(&mut self) {
        self.state = ChannelFeedState::default();
        self.seq = self.seq.wrapping_add(1);
    }
}

pub(crate) fn handle_open(c: &mut TelegramClient, tab: ChannelFeedTab) {
    c.channel_feed.state.open = true;
    c.channel_feed.state.tab = tab;
    c.channel_feed.state.error = None;
    c.channel_feed.state.status_message = None;
    if !c.link.is_ready() {
        populate_local_fallback(c, "Offline — showing cached subscribed channel posts");
        return;
    }
    c.channel_feed.seq = c.channel_feed.seq.wrapping_add(1);
    let seq = c.channel_feed.seq;
    c.channel_feed.state.loading = true;
    c.send_rpc_tracked(
        &functions::feed::GetSettings,
        PendingRpc::GetFeedSettings { seq },
    );
    c.send_rpc_tracked(
        &functions::feed::GetInterestCategories { hash: 0 },
        PendingRpc::GetFeedInterestCategories { seq },
    );
    c.send_rpc_tracked(
        &functions::feed::GetHiddenChannels {
            query: None,
            offset: String::new(),
            limit: 50,
        },
        PendingRpc::GetFeedHiddenChannels { seq },
    );
    request_tab_posts(c, tab, seq);
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    if c.channel_feed.state.open {
        c.channel_feed.seq = c.channel_feed.seq.wrapping_add(1);
        c.channel_feed.state.open = false;
        c.channel_feed.state.loading = false;
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

pub(crate) fn handle_select_tab(c: &mut TelegramClient, tab: ChannelFeedTab) {
    c.channel_feed.state.tab = tab;
    c.channel_feed.state.error = None;
    c.channel_feed.state.status_message = None;
    if !c.link.is_ready() {
        populate_local_fallback(c, "Offline — showing cached subscribed channel posts");
        return;
    }
    c.channel_feed.seq = c.channel_feed.seq.wrapping_add(1);
    let seq = c.channel_feed.seq;
    c.channel_feed.state.loading = true;
    c.send_rpc_tracked(
        &functions::feed::SetSelectedTab {
            open_added: tab.open_added(),
        },
        PendingRpc::SetFeedSettings { seq },
    );
    request_tab_posts(c, tab, seq);
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_set_density(c: &mut TelegramClient, density: ChannelFeedDensity) {
    c.channel_feed.state.density = density;
    c.channel_feed.state.status_message = Some(if density.is_expanded() {
        "Switched feed to expanded posts".into()
    } else {
        "Switched feed to compact summaries".into()
    });
    if c.link.is_ready() {
        let seq = c.channel_feed.seq;
        c.send_rpc_tracked(
            &functions::feed::SetExpandedView {
                expanded_view: density.is_expanded(),
            },
            PendingRpc::SetFeedSettings { seq },
        );
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_post_feedback(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    feedback: FeedPostFeedback,
) {
    if let Some(post) = c
        .channel_feed
        .state
        .posts
        .iter_mut()
        .find(|p| p.chat == chat && p.msg_id == msg_id)
    {
        post.feedback = feedback;
    }
    c.channel_feed.state.status_message = Some(match feedback {
        FeedPostFeedback::Liked => "Saved positive feed preference".into(),
        FeedPostFeedback::Disliked => "Will show fewer posts like this".into(),
        FeedPostFeedback::None => "Cleared post preference".into(),
    });
    if c.link.is_ready()
        && let Some(peer) = c.input_peer_for(chat)
    {
        let seq = c.channel_feed.seq;
        match feedback {
            FeedPostFeedback::Liked => {
                c.send_rpc_tracked(
                    &functions::feed::LikePost { peer, msg_id },
                    PendingRpc::FeedPostFeedback { seq },
                );
            }
            FeedPostFeedback::Disliked => {
                c.send_rpc_tracked(
                    &functions::feed::DislikePost { peer, msg_id },
                    PendingRpc::FeedPostFeedback { seq },
                );
            }
            FeedPostFeedback::None => {}
        }
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_toggle_interest_category(c: &mut TelegramClient, category_id: i32) {
    if let Some(cat) = c
        .channel_feed
        .state
        .categories
        .iter_mut()
        .find(|item| item.id == category_id)
    {
        cat.selected = !cat.selected;
    }
    let selected_ids: Vec<i32> = c
        .channel_feed
        .state
        .categories
        .iter()
        .filter(|item| item.selected)
        .map(|item| item.id)
        .collect();
    if c.link.is_ready() {
        let seq = c.channel_feed.seq;
        c.send_rpc_tracked(
            &functions::feed::SetInterestCategories {
                category_ids: selected_ids,
            },
            PendingRpc::FeedPostFeedback { seq },
        );
    }
    c.channel_feed.state.status_message = Some("Feed interests updated".into());
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn handle_set_channel_visibility(
    c: &mut TelegramClient,
    chat: ChatId,
    visibility: FeedChannelVisibility,
) {
    let ChatId::Channel(channel_id) = chat else {
        return;
    };
    let title = c
        .chats
        .get(&channel_id)
        .map_or_else(|| format!("Channel {channel_id}"), |ch| ch.title.clone());
    if visibility.is_hidden() {
        c.channel_feed.state.posts.retain(|p| p.chat != chat);
        if !c
            .channel_feed
            .state
            .hidden_channels
            .iter()
            .any(|h| h.chat == chat)
        {
            c.channel_feed
                .state
                .hidden_channels
                .push(HiddenFeedChannel {
                    chat,
                    title: title.clone(),
                    hidden_at: 0,
                });
        }
        c.channel_feed.state.status_message = Some(format!("Hidden {title} from feed"));
    } else {
        c.channel_feed
            .state
            .hidden_channels
            .retain(|h| h.chat != chat);
        c.channel_feed.state.status_message = Some(format!("Restored {title} to feed"));
    }
    if c.link.is_ready()
        && let Some(ch) = c.chats.get(&channel_id)
    {
        let seq = c.channel_feed.seq;
        c.send_rpc_tracked(
            &functions::feed::SetChannelHidden {
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id,
                    access_hash: ch.access_hash,
                }),
                hidden: visibility.is_hidden(),
            },
            PendingRpc::FeedPostFeedback { seq },
        );
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_settings_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.channel_feed.seq {
        return;
    }
    if let Ok(settings) = types::FeedSettings::from_bytes(body) {
        c.channel_feed.state.density = if settings.expanded_view {
            ChannelFeedDensity::Expanded
        } else {
            ChannelFeedDensity::Compact
        };
        c.channel_feed.state.exclude_archive = settings.exclude_archive;
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

pub(crate) fn on_feed_messages_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.channel_feed.seq {
        return;
    }
    c.channel_feed.state.loading = false;
    let resp = match enums::feed::FeedMessages::from_bytes(body) {
        Ok(resp) => resp,
        Err(err) => {
            c.channel_feed.state.error =
                Some(format!("Unable to decode channel feed messages: {err}"));
            c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
            return;
        }
    };
    c.channel_feed.state.availability = ChannelFeedAvailability::Available;
    match resp {
        enums::feed::FeedMessages::NotModified(nm) => {
            c.channel_feed.state.density = if nm.settings.expanded_view {
                ChannelFeedDensity::Expanded
            } else {
                ChannelFeedDensity::Compact
            };
            c.channel_feed.state.exclude_archive = nm.settings.exclude_archive;
        }
        enums::feed::FeedMessages::FeedMessages(feed) => {
            c.channel_feed.state.density = if feed.settings.expanded_view {
                ChannelFeedDensity::Expanded
            } else {
                ChannelFeedDensity::Compact
            };
            c.channel_feed.state.exclude_archive = feed.settings.exclude_archive;
            let chats = ingest_feed_chats(c, &feed.chats);
            c.channel_feed.state.posts = feed
                .messages
                .iter()
                .filter_map(|msg| decode_feed_message(c, &chats, msg))
                .collect();
        }
    }
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_for_you_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.channel_feed.seq {
        return;
    }
    c.channel_feed.state.loading = false;
    let Ok(resp) = types::feed::ForYouFeed::from_bytes(body) else {
        c.channel_feed.state.error = Some("Unable to decode personalized recommendations".into());
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
        return;
    };
    c.channel_feed.state.availability = ChannelFeedAvailability::Available;
    let chats = ingest_feed_chats(c, &resp.chats);
    let mut posts = Vec::new();
    for item in &resp.items {
        match item {
            enums::FeedItem::Message(m) => {
                if let Some(entry) = decode_feed_message(c, &chats, &m.message) {
                    posts.push(entry);
                }
            }
            enums::FeedItem::MessageGroup(g) => {
                for msg in &g.messages {
                    if let Some(entry) = decode_feed_message(c, &chats, msg) {
                        posts.push(entry);
                    }
                }
            }
            enums::FeedItem::InterestCategories(_) => {}
        }
    }
    c.channel_feed.state.posts = posts;
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

pub(crate) fn on_interest_categories_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.channel_feed.seq {
        return;
    }
    if let Ok(enums::feed::InterestCategories::InterestCategories(cats)) =
        enums::feed::InterestCategories::from_bytes(body)
    {
        c.channel_feed.state.categories = cats
            .categories
            .into_iter()
            .map(|cat| FeedInterestCategory {
                selected: cats.selected.contains(&cat.id),
                id: cat.id,
                title: cat.title,
                emoji: cat.emoji,
            })
            .collect();
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

pub(crate) fn on_hidden_channels_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.channel_feed.seq {
        return;
    }
    if let Ok(hidden) = types::feed::HiddenChannels::from_bytes(body) {
        let chats = ingest_feed_chats(c, &hidden.chats);
        c.channel_feed.state.hidden_channels = hidden
            .items
            .into_iter()
            .map(|item| {
                let chat = peer_to_chat_id(&item.peer);
                let title = peer_display_name(&c.users, &chats, &item.peer);
                HiddenFeedChannel {
                    chat,
                    title,
                    hidden_at: item.hidden_at,
                }
            })
            .collect();
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

pub(crate) fn on_feed_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.channel_feed.seq {
        return;
    }
    c.channel_feed.state.loading = false;
    let reason = format_rpc_error(error);
    if matches!(
        error.message.as_str(),
        "METHOD_INVALID" | "FEED_UNAVAILABLE" | "CHANNEL_FEED_DISABLED" | "FEATURE_DISABLED"
    ) || error.code == 400
    {
        populate_local_fallback(
            c,
            &format!(
                "Personalized feed is unavailable on this Telegram server ({reason}). Showing subscribed channels."
            ),
        );
    } else {
        c.channel_feed.state.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
    }
}

fn request_tab_posts(c: &mut TelegramClient, tab: ChannelFeedTab, seq: u64) {
    match tab {
        ChannelFeedTab::Subscribed => {
            let req = functions::feed::GetFeed {
                offset_to_max_read: false,
                filter_id: 0,
                settings: None,
                offset_position: None,
                add_offset: 0,
                limit: FEED_PAGE_LIMIT,
                max_position: None,
                min_position: None,
                hash: 0,
            };
            c.send_rpc_tracked(&req, PendingRpc::GetFeedMessages { seq });
        }
        ChannelFeedTab::ForYou => {
            let req = functions::feed::GetForYou {
                refresh: false,
                query: None,
                limit: FEED_PAGE_LIMIT,
            };
            c.send_rpc_tracked(&req, PendingRpc::GetFeedForYou { seq });
        }
    }
}

fn ingest_feed_chats(
    c: &mut TelegramClient,
    chats: &[enums::Chat],
) -> HashMap<i64, crate::updates::ChatRecord> {
    let mut map = HashMap::new();
    for ch in chats {
        if let Some(rec) = extract_chat_record(ch) {
            c.chats.insert(rec.id, rec.clone());
            map.insert(rec.id, rec);
        }
    }
    map
}

fn decode_feed_message(
    c: &TelegramClient,
    chats: &HashMap<i64, crate::updates::ChatRecord>,
    msg: &enums::Message,
) -> Option<FeedPostEntry> {
    let enums::Message::Message(m) = msg else {
        return None;
    };
    let chat = peer_to_chat_id(&m.peer_id);
    let channel_title = match chat {
        ChatId::Channel(cid) | ChatId::Group(cid) => chats
            .get(&cid)
            .or_else(|| c.chats.get(&cid))
            .map_or_else(|| format!("Channel {cid}"), |r| r.title.clone()),
        _ => peer_display_name(&c.users, chats, &m.peer_id),
    };
    Some(FeedPostEntry {
        chat,
        channel_title,
        msg_id: m.id,
        date: m.date,
        text: crate::updates::wire_preview(&m.message, m.entities.as_deref()).into_owned(),
        views: m.views.unwrap_or(0),
        feedback: FeedPostFeedback::None,
    })
}

fn populate_local_fallback(c: &mut TelegramClient, reason: &str) {
    c.channel_feed.state.loading = false;
    c.channel_feed.state.availability = ChannelFeedAvailability::Unavailable(reason.to_owned());
    let mut local_posts = Vec::new();
    for dialog in c.dialogs.values() {
        let ChatId::Channel(cid) = dialog.id else {
            continue;
        };
        if !c.chats.get(&cid).is_some_and(|ch| ch.is_broadcast) {
            continue;
        }
        if c.channel_feed
            .state
            .hidden_channels
            .iter()
            .any(|h| h.chat == dialog.id)
        {
            continue;
        }
        if let Some(msgs) = c.messages.get(&dialog.id.stable_key()) {
            for msg in msgs.iter().rev().take(3) {
                if let Ok(msg_id) = i32::try_from(msg.id) {
                    local_posts.push(FeedPostEntry {
                        chat: dialog.id,
                        channel_title: dialog.title.clone(),
                        msg_id,
                        date: msg.date,
                        text: crate::rich_text::preview_text(&msg.text, &msg.entities).into_owned(),
                        views: msg.views.unwrap_or(0),
                        feedback: FeedPostFeedback::None,
                    });
                }
            }
        }
    }
    local_posts.sort_by_key(|a| std::cmp::Reverse(a.date));
    c.channel_feed.state.posts = local_posts;
    c.mark_dirty_slices(DirtySlices::COMMUNITY_DISCOVERY);
}

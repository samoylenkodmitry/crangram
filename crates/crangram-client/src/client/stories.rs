//! Client orchestration for Telegram Stories (`B04` + `B05`): tray loading, full-screen viewer,
//! read receipts & view counting, replies, reactions, mute, reporting, media-uploaded publishing,
//! editing, deletion, highlights pinning, archive, and paginated viewer lists.

pub(super) mod live;
pub(super) mod reactions;
pub(super) mod tray;

use std::collections::{HashMap, HashSet};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i64, sync};
use crate::{
    ActiveStoryViewer, ChannelStoryQuota, ChatId, DirtySlices, MAX_STORY_MEDIA_BYTES,
    PeerStoriesTrayItem, STORY_COLLECTION_PAGE_LIMIT, STORY_VIEWS_PAGE_LIMIT, SharedBytes,
    StoriesState, StoryAudience, StoryCollectionKind, StoryDraft, StoryEditDraft, StoryEntry,
    StoryMediaKind, StoryMuteAction, StoryPinAction, StoryPublishUpload, StoryStepDirection,
    StoryViewerRow, StoryViewersPage, StoryViewersState,
    media::{NewUpload, UploadPayload},
    updates::{expand_stripped_jpeg, peer_display_name, peer_to_chat_id},
    validate_story_draft,
};

pub(crate) struct PendingStoryReaction {
    pub(crate) peer: ChatId,
    pub(crate) story_id: i32,
    pub(crate) emoji: Option<String>,
}

pub(crate) struct PendingStoryEdit {
    pub(crate) peer: ChatId,
    pub(crate) story_id: i32,
    pub(crate) caption: String,
    pub(crate) audience: StoryAudience,
    pub(crate) overlays: crate::StoryOverlays,
    pub(crate) seq: u64,
}

pub(super) struct StoryAlert {
    pub(super) id: i32,
    pub(super) expires: i32,
    pub(super) key: String,
}

#[derive(Default)]
pub(crate) struct StoriesStore {
    pub(crate) state: StoriesState,
    pub(super) preview: Option<StoryEntry>,
    pub(super) alerts: HashMap<ChatId, StoryAlert>,
    reaction_alerts: HashMap<(ChatId, i32), String>,
    pub(super) pending_reactions: HashMap<(ChatId, i32), types::UpdateNewStoryReaction>,
    latest: HashMap<ChatId, i32>,
    read_through: HashMap<ChatId, i32>,
    tray_changes: HashMap<ChatId, HashSet<i32>>,
    ended_calls: HashSet<(Option<ChatId>, i64)>,
    next_story_expiry: Option<u64>,
    pub(crate) tray_seq: u64,
    pub(crate) publish_seq: u64,
    pub(crate) collection_seq: u64,
    pub(crate) viewers_seq: u64,
    pub(crate) action_seq: u64,
    pub(crate) channel_quota_seq: u64,
}

impl StoriesStore {
    pub(super) fn clear_reaction_alerts(&mut self) {
        for (_, tag) in self.reaction_alerts.drain() {
            cranpose_services::default_notifier().cancel(&tag);
        }
    }

    pub(super) fn withdraw_alerts(&mut self) {
        self.clear_reaction_alerts();
        for (_, alert) in self.alerts.drain() {
            cranpose_services::default_notifier().cancel(&alert.key);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.withdraw_alerts();
        self.pending_reactions.clear();
        self.latest.clear();
        self.tray_changes.clear();
        self.ended_calls.clear();
        self.next_story_expiry = None;
        self.read_through.clear();
        self.preview = None;
        self.state = StoriesState::default();
        self.tray_seq = self.tray_seq.wrapping_add(1);
        self.publish_seq = self.publish_seq.wrapping_add(1);
        self.collection_seq = self.collection_seq.wrapping_add(1);
        self.viewers_seq = self.viewers_seq.wrapping_add(1);
        self.action_seq = self.action_seq.wrapping_add(1);
        self.channel_quota_seq = self.channel_quota_seq.wrapping_add(1);
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = super::story_extras::live::disconnected(c);
    if c.stories.state.tray_loading {
        c.stories.state.tray_loading = false;
        c.stories.state.tray_error = Some("Disconnected before stories loaded".to_owned());
        c.stories.tray_seq = c.stories.tray_seq.wrapping_add(1);
        changed = true;
    }
    if c.stories.state.publishing {
        c.stories.state.publishing = false;
        c.stories.state.publish_error = Some("Disconnected before story published".to_owned());
        c.stories.publish_seq = c.stories.publish_seq.wrapping_add(1);
        changed = true;
    }
    if c.stories.state.collection_loading {
        c.stories.state.collection_loading = false;
        c.stories.state.collection_error =
            Some("Disconnected before story collection loaded".to_owned());
        c.stories.collection_seq = c.stories.collection_seq.wrapping_add(1);
        changed = true;
    }
    if c.stories.state.action_busy {
        c.stories.state.action_busy = false;
        c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
        changed = true;
    }
    if let Some(viewer) = &mut c.stories.state.viewer {
        if viewer.reply_sending {
            viewer.reply_sending = false;
            changed = true;
        }
        if let Some(v) = &mut viewer.viewers
            && (v.loading || v.loading_more)
        {
            v.loading = false;
            v.loading_more = false;
            v.error = Some("Disconnected before story viewers loaded".to_owned());
            c.stories.viewers_seq = c.stories.viewers_seq.wrapping_add(1);
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayFetchMode {
    Refresh,
    NextPage,
    Hidden,
}

pub(crate) fn handle_load_tray(c: &mut TelegramClient, mode: TrayFetchMode) {
    if !c.link.is_ready() || !c.app_lock.admits_content() || c.stories.state.tray_loading {
        return;
    }
    if mode == TrayFetchMode::NextPage
        && (!c.stories.state.has_more_tray || c.stories.state.tray_state_token.is_none())
    {
        return;
    }
    c.stories.tray_seq = c.stories.tray_seq.wrapping_add(1);
    let seq = c.stories.tray_seq;
    c.stories.tray_changes.clear();
    c.stories.ended_calls.clear();
    c.stories.state.tray_loading = true;
    c.stories.state.tray_error = None;

    let (next, hidden, state) = match mode {
        TrayFetchMode::Refresh => (false, false, None),
        TrayFetchMode::NextPage => (true, false, c.stories.state.tray_state_token.clone()),
        TrayFetchMode::Hidden => (false, true, None),
    };
    let req = functions::stories::GetAllStories {
        next,
        hidden,
        state,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetAllStories { mode, seq });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_all_stories(c: &mut TelegramClient, mode: TrayFetchMode, seq: u64, body: &[u8]) {
    if seq != c.stories.tray_seq {
        return;
    }
    c.stories.state.tray_loading = false;
    let Ok(resp) = enums::stories::AllStories::from_bytes(body) else {
        c.stories.state.tray_error = Some("Unable to decode stories feed".to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };

    match resp {
        enums::stories::AllStories::NotModified(nm) => {
            c.stories.state.tray_state_token = Some(nm.state);
        }
        enums::stories::AllStories::AllStories(all) => {
            sync::ingest_users_chats(c, &all.users, &all.chats);

            let self_uid = c.session.user_id;
            let mut parsed = Vec::new();
            let now = cranpose_services::unix_time_secs() as i64;
            for ps in all.peer_stories {
                let peer = peer_to_chat_id(&ps.peer);
                if c.restricted_peers.contains_key(&peer) {
                    continue;
                }
                let mut stories = Vec::with_capacity(ps.stories.len());
                for item in ps.stories {
                    let id = match &item {
                        enums::StoryItem::StoryItem(row) => row.id,
                        enums::StoryItem::Deleted(row) => row.id,
                        enums::StoryItem::Skipped(_) => continue,
                    };
                    if c.stories
                        .tray_changes
                        .get(&peer)
                        .is_some_and(|ids| ids.contains(&id))
                    {
                        continue;
                    }
                    if self_uid.map(ChatId::User) == Some(peer)
                        && c.stories
                            .state
                            .live_story
                            .as_ref()
                            .is_some_and(|live| live.target.is_some())
                    {
                        super::story_extras::live::observe(c, peer, &item);
                    }
                    super::group_calls::listener::observe(c, peer, &item);
                    if let enums::StoryItem::Deleted(row) = &item {
                        live::remove(c, peer, row.id);
                        continue;
                    }
                    if let Some(entry) = decode_story_item(peer, &item, self_uid)
                        && i64::from(entry.expire_date) > now
                        && !entry.broadcast().is_some_and(|s| {
                            c.stories
                                .ended_calls
                                .contains(&(Some(peer), s.target.call.id))
                                || c.stories.ended_calls.contains(&(None, s.target.call.id))
                        })
                    {
                        stories.push(entry);
                    }
                }
                if stories.is_empty() {
                    continue;
                }
                let title = peer_display_name(&c.users, &c.chats, &ps.peer);
                let username = resolve_peer_username(c, peer);
                let is_self = matches!(peer, ChatId::User(uid) if Some(uid) == self_uid);
                let key = peer.stable_key();
                parsed.push(PeerStoriesTrayItem {
                    peer,
                    title,
                    username,
                    avatar_color: (key.unsigned_abs() % 8) as u8,
                    max_read_id: ps.max_read_id.unwrap_or(0).max(
                        c.stories
                            .read_through
                            .get(&peer)
                            .copied()
                            .unwrap_or_default(),
                    ),
                    muted: mode == TrayFetchMode::Hidden,
                    is_self,
                    stories,
                });
            }

            c.stories.state.tray_state_token = Some(all.state);
            c.stories.state.has_more_tray = all.has_more;
            c.stories.apply_tray(mode, parsed);
        }
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_tray_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.stories.tray_seq {
        return;
    }
    c.stories.state.tray_loading = false;
    c.stories.state.tray_error = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_open_viewer(c: &mut TelegramClient, peer: ChatId, story_id: Option<i32>) {
    if !c.app_lock.admits_content() || c.restricted_peers.contains_key(&peer) {
        return;
    }
    let now = cranpose_services::unix_time_ms();
    tray::expire(c, now);
    let mut saved = None;
    if let Some(entry) = c
        .stories
        .preview
        .take_if(|entry| entry.peer == peer && Some(entry.id) == story_id)
    {
        if tray::deadline(entry.expire_date) <= now {
            if !entry.pinned || matches!(entry.media_kind, StoryMediaKind::Live(_)) {
                return;
            }
            saved = Some(live::single(c, entry));
        } else {
            live::merge(c, entry);
        }
    } else if let (Some(kind), Some(id)) = (c.stories.state.collection_open, story_id) {
        let items = match kind {
            StoryCollectionKind::Archive => &c.stories.state.archive_stories,
            StoryCollectionKind::Highlights => &c.stories.state.highlight_stories,
        };
        if let Some(entry) = items.iter().find(|s| {
            s.peer == peer && s.id == id && !matches!(s.media_kind, StoryMediaKind::Live(_))
        }) {
            saved = Some(live::single(c, entry.clone()));
        }
    }
    let Some(peer_item) = saved
        .as_ref()
        .or_else(|| c.stories.state.peers.iter().find(|p| p.peer == peer))
    else {
        return;
    };
    if peer_item.stories.is_empty() {
        return;
    }
    let idx = if let Some(id) = story_id {
        let Some(index) = peer_item.stories.iter().position(|s| s.id == id) else {
            return;
        };
        index
    } else {
        peer_item
            .stories
            .iter()
            .position(|s| s.id > peer_item.max_read_id)
            .unwrap_or_default()
    };

    c.stories.state.viewer = Some(ActiveStoryViewer {
        saved,
        peer,
        story_index: idx,
        reply_sending: false,
        report_submitted: false,
        viewers: None,
    });
    c.stories.state.status_message = None;
    mark_active_story_viewed(c, peer, idx);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_step_viewer(c: &mut TelegramClient, direction: StoryStepDirection) {
    tray::expire(c, cranpose_services::unix_time_ms());
    let Some(viewer) = c.stories.state.viewer.as_ref() else {
        return;
    };
    if viewer.saved.is_some() {
        handle_close_viewer(c);
        return;
    }
    let Some(peer_idx) = c
        .stories
        .state
        .peers
        .iter()
        .position(|p| p.peer == viewer.peer)
    else {
        c.stories.state.viewer = None;
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };
    let story_count = c.stories.state.peers[peer_idx].stories.len();
    let next_target = match direction {
        StoryStepDirection::Next => {
            if viewer.story_index + 1 < story_count {
                Some((viewer.peer, viewer.story_index + 1))
            } else if peer_idx + 1 < c.stories.state.peers.len() {
                let next_peer = &c.stories.state.peers[peer_idx + 1];
                let idx = next_peer
                    .stories
                    .iter()
                    .position(|s| s.id > next_peer.max_read_id)
                    .unwrap_or(0);
                Some((next_peer.peer, idx))
            } else {
                None
            }
        }
        StoryStepDirection::Previous => {
            if viewer.story_index > 0 {
                Some((viewer.peer, viewer.story_index - 1))
            } else if peer_idx > 0 {
                let prev_peer = &c.stories.state.peers[peer_idx - 1];
                let last_idx = prev_peer.stories.len().saturating_sub(1);
                Some((prev_peer.peer, last_idx))
            } else {
                Some((viewer.peer, 0))
            }
        }
    };

    if let Some((next_peer, next_idx)) = next_target {
        c.stories.state.viewer = Some(ActiveStoryViewer {
            saved: None,
            peer: next_peer,
            story_index: next_idx,
            reply_sending: false,
            report_submitted: false,
            viewers: None,
        });
        mark_active_story_viewed(c, next_peer, next_idx);
    } else {
        c.stories.state.viewer = None;
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_close_viewer(c: &mut TelegramClient) {
    c.stories.viewers_seq = c.stories.viewers_seq.wrapping_add(1);
    c.stories.state.viewer = None;
    c.mark_dirty_slices(DirtySlices::STORIES);
}

fn mark_active_story_viewed(c: &mut TelegramClient, peer: ChatId, story_index: usize) {
    let Some(viewer) = c.stories.state.viewer.as_ref().filter(|v| v.peer == peer) else {
        return;
    };
    let Some(peer_item) = viewer.source(&c.stories.state.peers) else {
        return;
    };
    let Some(story) = peer_item.stories.get(story_index) else {
        return;
    };
    let story_id = story.id;
    let is_self = peer_item.is_self || story.outgoing;
    let should_mark_read = viewer.saved.is_none() && story_id > peer_item.max_read_id;
    reactions::dismiss(c, peer, |id| id == story_id);
    if !is_self
        && c.available_reactions.is_empty()
        && !c.reaction_catalog_loading
        && c.link.is_ready()
    {
        super::reactions::handle_load_catalog(c);
    }
    if should_mark_read {
        live::read(c, peer, story_id);
    }

    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    if should_mark_read {
        let read_req = functions::stories::ReadStories {
            peer: input_peer.clone(),
            max_id: story_id,
        };
        c.send_rpc_tracked(&read_req, PendingRpc::ReadStories);
    }
    if !is_self {
        let inc_req = functions::stories::IncrementStoryViews {
            peer: input_peer,
            id: vec![story_id],
        };
        c.send_rpc_tracked(&inc_req, PendingRpc::IncrementStoryViews);
    }
}

pub(crate) fn handle_react_to_story(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    emoji: Option<String>,
) {
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    let reaction = match emoji.as_deref().filter(|e| !e.is_empty()) {
        Some(emoticon) => enums::Reaction::Emoji(types::ReactionEmoji {
            emoticon: emoticon.to_owned(),
        }),
        None => enums::Reaction::Empty(types::ReactionEmpty),
    };
    // Only the latest local intent for this story can supply a missing server echo.
    reactions::supersede(c, peer, story_id);
    let req = functions::stories::SendReaction {
        add_to_recent: true,
        peer: input_peer,
        story_id,
        reaction,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SendStoryReaction(Box::new(PendingStoryReaction {
            peer,
            story_id,
            emoji,
        })),
    );
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_reaction_sent(
    c: &mut TelegramClient,
    pending: PendingStoryReaction,
    body: &[u8],
    now_ms: u64,
) {
    // A server echo can replace the requested emoji. Apply it last.
    reactions::set_sent(c, pending.peer, pending.story_id, pending.emoji);
    sync::handle_updates_bytes(c, body, now_ms);
}

pub(crate) fn handle_reply_to_story(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    text: String,
) {
    let trimmed = text.trim().to_owned();
    if trimmed.is_empty() {
        return;
    }
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    if let Some(viewer) = &mut c.stories.state.viewer {
        viewer.reply_sending = true;
    }
    c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
    let seq = c.stories.action_seq;

    let req = functions::messages::SendMessage {
        no_webpage: false,
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer: input_peer.clone(),
        reply_to: Some(enums::InputReplyTo::Story(types::InputReplyToStory {
            peer: input_peer,
            story_id,
        })),
        message: trimmed,
        random_id: random_i64(),
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
        rich_message: None,
    };
    c.send_rpc_tracked(&req, PendingRpc::ReplyToStory { seq });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_reply_sent(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.stories.action_seq {
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(viewer) = &mut c.stories.state.viewer {
        viewer.reply_sending = false;
    }
    c.stories.state.status_message = Some("Reply sent".to_owned());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_set_peer_muted(c: &mut TelegramClient, peer: ChatId, action: StoryMuteAction) {
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
    let seq = c.stories.action_seq;
    c.stories.state.action_busy = true;
    let req = functions::stories::TogglePeerStoriesHidden {
        peer: input_peer,
        hidden: action.is_hidden(),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::TogglePeerStoriesHidden { peer, action, seq },
    );
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_peer_muted(
    c: &mut TelegramClient,
    peer: ChatId,
    action: StoryMuteAction,
    seq: u64,
    body: &[u8],
) {
    if seq != c.stories.action_seq {
        return;
    }
    c.stories.state.action_busy = false;
    if matches!(bool::from_bytes(body), Ok(true)) {
        if let Some(p) = c.stories.state.peers.iter_mut().find(|p| p.peer == peer) {
            p.muted = action.is_hidden();
        }
        if action.is_hidden() {
            live::dismiss(c, peer, |_| true);
        }
        c.stories.state.status_message = Some(if action.is_hidden() {
            "Stories muted for this contact".to_owned()
        } else {
            "Stories unmuted".to_owned()
        });
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_report_story(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    message: String,
) {
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
    let seq = c.stories.action_seq;
    c.stories.state.action_busy = true;
    let req = functions::stories::Report {
        peer: input_peer,
        id: vec![story_id],
        option: Vec::new(),
        message: message.trim().to_owned(),
    };
    c.send_rpc_tracked(&req, PendingRpc::ReportStory { seq });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_reported(c: &mut TelegramClient, seq: u64) {
    if seq != c.stories.action_seq {
        return;
    }
    c.stories.state.action_busy = false;
    if let Some(viewer) = &mut c.stories.state.viewer {
        viewer.report_submitted = true;
    }
    c.stories.state.status_message = Some("Story reported to Telegram".to_owned());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_open_composer(c: &mut TelegramClient) {
    c.stories.state.composer_open = true;
    c.stories.state.composer_target = None;
    c.stories.state.channel_quota = None;
    c.stories.state.publish_error = None;
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_open_channel_composer(c: &mut TelegramClient, channel: ChatId) {
    let ChatId::Channel(channel_id) = channel else {
        c.status_banner = Some("Channel stories are only available for broadcast channels.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    let record = c.chats.get(&channel_id);
    let title = record.map_or_else(|| format!("Channel {channel_id}"), |r| r.title.clone());
    let is_broadcast = record.is_some_and(|r| r.is_broadcast);
    let can_post_stories = record.is_some_and(|r| r.can_post_stories);

    c.stories.state.composer_open = true;
    c.stories.state.composer_target = Some(channel);
    c.stories.state.publish_error = None;

    if !is_broadcast || !can_post_stories {
        c.stories.state.channel_quota = Some(ChannelStoryQuota {
            channel,
            channel_title: title,
            loading: false,
            can_post: false,
            remaining_count: 0,
            level: 0,
            boosts: 0,
            next_level_boosts: None,
            boost_url: None,
            error: Some(
                "Only broadcast channel admins with Post Stories permission can publish channel stories."
                    .to_owned(),
            ),
        });
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }

    let Some(peer) = c.input_peer_for(channel) else {
        c.stories.state.channel_quota = Some(ChannelStoryQuota {
            channel,
            channel_title: title,
            loading: false,
            can_post: false,
            remaining_count: 0,
            level: 0,
            boosts: 0,
            next_level_boosts: None,
            boost_url: None,
            error: Some("Channel access hash unavailable.".to_owned()),
        });
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };

    c.stories.channel_quota_seq = c.stories.channel_quota_seq.wrapping_add(1);
    let seq = c.stories.channel_quota_seq;
    c.stories.state.channel_quota = Some(ChannelStoryQuota {
        channel,
        channel_title: title,
        loading: true,
        can_post: false,
        remaining_count: 0,
        level: 0,
        boosts: 0,
        next_level_boosts: None,
        boost_url: None,
        error: None,
    });
    if c.link.is_ready() {
        let can_send = functions::stories::CanSendStory { peer: peer.clone() };
        c.send_rpc_tracked(&can_send, PendingRpc::CanSendStory { channel, seq });
        let boosts = functions::premium::GetBoostsStatus { peer };
        c.send_rpc_tracked(&boosts, PendingRpc::GetBoostsStatus { channel, seq });
    } else if let Some(quota) = &mut c.stories.state.channel_quota {
        quota.loading = false;
        quota.error = Some("Reconnect to check channel story eligibility.".to_owned());
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_can_send_story(c: &mut TelegramClient, channel: ChatId, seq: u64, body: &[u8]) {
    if seq != c.stories.channel_quota_seq {
        return;
    }
    let Some(quota) = &mut c.stories.state.channel_quota else {
        return;
    };
    if quota.channel != channel {
        return;
    }
    quota.loading = false;
    match types::stories::CanSendStoryCount::from_bytes(body) {
        Ok(count) => {
            quota.remaining_count = count.count_remains.max(0);
            quota.can_post = quota.remaining_count > 0;
            quota.error = if quota.can_post {
                None
            } else {
                Some(
                    "No remaining free channel story slots today. Paid boosts and giveaways are not supported."
                        .to_owned(),
                )
            };
        }
        Err(_) => {
            quota.can_post = false;
            quota.error = Some("Could not decode channel story quota.".to_owned());
        }
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_can_send_story_error(
    c: &mut TelegramClient,
    channel: ChatId,
    seq: u64,
    err: &RpcErrorInfo,
) {
    if seq != c.stories.channel_quota_seq {
        return;
    }
    let Some(quota) = &mut c.stories.state.channel_quota else {
        return;
    };
    if quota.channel != channel {
        return;
    }
    quota.loading = false;
    quota.can_post = false;
    quota.error = Some(if err.message.contains("BOOSTS_REQUIRED") {
        "Telegram requires channel boosts before posting stories here. Paid boosts and giveaways are not supported."
            .to_owned()
    } else {
        format_rpc_error(err)
    });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_boosts_status(c: &mut TelegramClient, channel: ChatId, seq: u64, body: &[u8]) {
    if seq != c.stories.channel_quota_seq {
        return;
    }
    let Some(quota) = &mut c.stories.state.channel_quota else {
        return;
    };
    if quota.channel != channel {
        return;
    }
    if let Ok(status) = types::premium::BoostsStatus::from_bytes(body) {
        quota.level = status.level.max(0);
        quota.boosts = status.boosts.max(0);
        quota.next_level_boosts = status.next_level_boosts;
        quota.boost_url = (!status.boost_url.is_empty()).then_some(status.boost_url);
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}

pub(crate) fn on_boosts_status_error(c: &mut TelegramClient, channel: ChatId, seq: u64) {
    if seq != c.stories.channel_quota_seq {
        return;
    }
    if let Some(quota) = &mut c.stories.state.channel_quota
        && quota.channel == channel
    {
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}

pub(crate) fn handle_close_composer(c: &mut TelegramClient) {
    c.stories.state.composer_open = false;
    c.stories.state.composer_target = None;
    c.stories.state.channel_quota = None;
    c.stories.state.pending_repost = None;
    c.stories.state.publish_error = None;
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_publish_story(c: &mut TelegramClient, draft: StoryDraft) {
    publish_story_for(c, None, draft);
}

pub(crate) fn handle_publish_channel_story(
    c: &mut TelegramClient,
    channel: ChatId,
    draft: StoryDraft,
) {
    let ChatId::Channel(channel_id) = channel else {
        c.stories.state.publish_error =
            Some("Channel stories require a broadcast channel.".to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };
    let allowed = c
        .chats
        .get(&channel_id)
        .is_some_and(|r| r.is_broadcast && r.can_post_stories);
    if !allowed {
        c.stories.state.publish_error =
            Some("You do not have permission to post stories in this channel.".to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    if let Some(quota) = &c.stories.state.channel_quota
        && quota.channel == channel
        && !quota.loading
        && !quota.can_post
    {
        c.stories.state.publish_error = Some(quota.error.clone().unwrap_or_else(|| {
            "This channel cannot publish stories right now. Paid boosts are not supported."
                .to_owned()
        }));
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    publish_story_for(c, Some(channel), draft);
}

fn publish_story_for(c: &mut TelegramClient, target_peer: Option<ChatId>, draft: StoryDraft) {
    if c.stories.state.publishing {
        return;
    }
    if let Err(err) = validate_story_draft(&draft) {
        c.stories.state.publish_error = Some(err.to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    if draft.media_bytes.len() > MAX_STORY_MEDIA_BYTES {
        return;
    }
    if !c.link.is_ready() {
        c.stories.state.publish_error = Some("Reconnect before publishing a story".to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }

    c.stories.publish_seq = c.stories.publish_seq.wrapping_add(1);
    let seq = c.stories.publish_seq;
    c.stories.state.publishing = true;
    c.stories.state.publish_error = None;
    c.stories.state.status_message = None;

    let is_video = draft.mime_type.starts_with("video/")
        || draft.file_name.to_ascii_lowercase().ends_with(".mp4")
        || draft.file_name.to_ascii_lowercase().ends_with(".mov");
    let spec = StoryPublishUpload {
        seq,
        target_peer,
        is_video,
        mime_type: draft.mime_type,
        file_name: draft.file_name.clone(),
        caption: draft.caption,
        audience: draft.audience,
        period_secs: draft.period_secs,
        pinned: draft.pinned,
        noforwards: draft.noforwards,
        overlays: draft.overlays,
        repost_source: draft
            .repost_source
            .or_else(|| c.stories.state.pending_repost.clone()),
        random_id: random_i64(),
    };
    if spec
        .repost_source
        .as_ref()
        .is_some_and(crate::StoryRepostSource::is_protected)
    {
        c.stories.state.publishing = false;
        c.stories.state.publish_error =
            Some("Protected content cannot be reposted to stories.".to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: draft.file_name,
        bytes: draft.media_bytes,
        payload: UploadPayload::StoryMedia(Box::new(spec)),
    }) {
        c.stories.state.publishing = false;
        c.stories.state.publish_error = Some(err.to_string());
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn send_uploaded_story(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    spec: StoryPublishUpload,
) {
    if spec.seq != c.stories.publish_seq {
        return;
    }
    let media = if spec.is_video {
        enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: false,
            spoiler: false,
            file: input_file,
            thumb: None,
            mime_type: spec.mime_type,
            attributes: vec![enums::DocumentAttribute::Filename(
                types::DocumentAttributeFilename {
                    file_name: spec.file_name,
                },
            )],
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }))
    } else {
        enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file: input_file,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }))
    };

    let parsed = crate::parse_markdown(&spec.caption);
    let entities = crate::rich_text::encode_entities(&parsed.text, &parsed.entities);
    let caption_opt = (!parsed.text.is_empty()).then_some(parsed.text);
    let entities_opt = (!entities.is_empty()).then_some(entities);
    let privacy_rules = encode_story_audience(c, &spec.audience);

    let peer = match spec.target_peer {
        Some(target) => match c.input_peer_for(target) {
            Some(peer) => peer,
            None => {
                c.stories.state.publishing = false;
                c.stories.state.publish_error =
                    Some("Target channel is no longer available.".to_owned());
                c.mark_dirty_slices(DirtySlices::STORIES);
                return;
            }
        },
        None => enums::InputPeer::Self_(types::InputPeerSelf),
    };

    let media_areas = super::story_extras::encode_story_media_areas(
        c,
        &spec.overlays,
        spec.repost_source.as_ref(),
    );
    let music = super::story_extras::encode_story_music(&spec.overlays);
    let (fwd_from_id, fwd_from_story, fwd_modified) =
        super::story_extras::encode_story_repost_fwd(c, spec.repost_source.as_ref());

    let req = functions::stories::SendStory {
        pinned: spec.pinned,
        noforwards: spec.noforwards,
        fwd_modified,
        peer,
        media,
        media_areas,
        caption: caption_opt,
        entities: entities_opt,
        privacy_rules,
        random_id: spec.random_id,
        period: Some(spec.period_secs),
        fwd_from_id,
        fwd_from_story,
        albums: None,
        music,
    };
    c.send_rpc_tracked(&req, PendingRpc::SendStory { seq: spec.seq });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_upload_failed(c: &mut TelegramClient, seq: u64) {
    if seq != c.stories.publish_seq {
        return;
    }
    c.stories.state.publishing = false;
    c.stories.state.publish_error = Some("Story media upload failed".to_owned());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_published(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.stories.publish_seq {
        return;
    }
    c.stories.state.publishing = false;
    c.stories.state.composer_open = false;
    c.stories.state.pending_repost = None;
    c.stories.state.publish_error = None;
    c.stories.state.publish_completed_seq = c.stories.state.publish_completed_seq.wrapping_add(1);
    c.stories.state.status_message = Some("Story published".to_owned());
    sync::handle_updates_bytes(c, body, now_ms);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_publish_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.stories.publish_seq {
        return;
    }
    c.stories.state.publishing = false;
    c.stories.state.publish_error = Some(friendly_story_error(error));
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_edit_story(c: &mut TelegramClient, draft: StoryEditDraft) {
    let Some(input_peer) = input_peer_for_story(c, draft.peer) else {
        return;
    };
    c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
    let seq = c.stories.action_seq;
    c.stories.state.action_busy = true;

    let parsed = crate::parse_markdown(&draft.caption);
    let entities = crate::rich_text::encode_entities(&parsed.text, &parsed.entities);
    let privacy_rules = encode_story_audience(c, &draft.audience);
    let media_areas = super::story_extras::encode_story_media_areas(c, &draft.overlays, None);
    let music = super::story_extras::encode_story_music(&draft.overlays);

    let req = functions::stories::EditStory {
        peer: input_peer,
        id: draft.story_id,
        media: None,
        media_areas,
        caption: Some(parsed.text.clone()),
        entities: Some(entities),
        privacy_rules: Some(privacy_rules),
        music,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::EditStory(Box::new(PendingStoryEdit {
            peer: draft.peer,
            story_id: draft.story_id,
            caption: parsed.text,
            audience: draft.audience,
            overlays: draft.overlays,
            seq,
        })),
    );
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_edited(
    c: &mut TelegramClient,
    pending: PendingStoryEdit,
    body: &[u8],
    now_ms: u64,
) {
    if pending.seq != c.stories.action_seq {
        return;
    }
    c.stories.state.action_busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    update_story_in_all_lists(c, pending.peer, pending.story_id, |story| {
        story.caption.clone_from(&pending.caption);
        story.audience.clone_from(&pending.audience);
        story.overlays.clone_from(&pending.overlays);
        story.edited = true;
    });
    c.stories.state.status_message = Some("Story updated".to_owned());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_delete_story(c: &mut TelegramClient, peer: ChatId, story_id: i32) {
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
    let seq = c.stories.action_seq;
    c.stories.state.action_busy = true;
    let req = functions::stories::DeleteStories {
        peer: input_peer,
        id: vec![story_id],
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::DeleteStory {
            peer,
            story_id,
            seq,
        },
    );
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_deleted(c: &mut TelegramClient, peer: ChatId, story_id: i32, seq: u64) {
    if seq != c.stories.action_seq {
        return;
    }
    c.stories.state.action_busy = false;
    live::remove(c, peer, story_id);
    c.stories.state.status_message = Some("Story deleted".to_owned());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_toggle_highlight(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    action: StoryPinAction,
) {
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
    let seq = c.stories.action_seq;
    c.stories.state.action_busy = true;
    let req = functions::stories::TogglePinned {
        peer: input_peer,
        id: vec![story_id],
        pinned: action.is_pinned(),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::ToggleStoryHighlight {
            peer,
            story_id,
            action,
            seq,
        },
    );
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_highlight_toggled(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    action: StoryPinAction,
    seq: u64,
) {
    if seq != c.stories.action_seq {
        return;
    }
    c.stories.state.action_busy = false;
    let pinned = action.is_pinned();
    update_story_in_all_lists(c, peer, story_id, |story| {
        story.pinned = pinned;
    });
    if !pinned {
        c.stories
            .state
            .highlight_stories
            .retain(|s| !(s.peer == peer && s.id == story_id));
    }
    c.stories.state.status_message = Some(if pinned {
        "Pinned to profile highlights".to_owned()
    } else {
        "Removed from highlights".to_owned()
    });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_open_collection(c: &mut TelegramClient, kind: StoryCollectionKind) {
    if !c.link.is_ready() {
        return;
    }
    c.stories.collection_seq = c.stories.collection_seq.wrapping_add(1);
    let seq = c.stories.collection_seq;
    c.stories.state.collection_open = Some(kind);
    c.stories.state.collection_loading = true;
    c.stories.state.collection_error = None;

    let peer = enums::InputPeer::Self_(types::InputPeerSelf);
    match kind {
        StoryCollectionKind::Archive => {
            let req = functions::stories::GetStoriesArchive {
                peer,
                offset_id: 0,
                limit: STORY_COLLECTION_PAGE_LIMIT,
            };
            c.send_rpc_tracked(&req, PendingRpc::GetStoriesCollection { kind, seq });
        }
        StoryCollectionKind::Highlights => {
            let req = functions::stories::GetPinnedStories {
                peer,
                offset_id: 0,
                limit: STORY_COLLECTION_PAGE_LIMIT,
            };
            c.send_rpc_tracked(&req, PendingRpc::GetStoriesCollection { kind, seq });
        }
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_close_collection(c: &mut TelegramClient) {
    c.stories.collection_seq = c.stories.collection_seq.wrapping_add(1);
    c.stories.state.collection_open = None;
    c.stories.state.collection_loading = false;
    c.stories.state.collection_error = None;
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_stories_collection(
    c: &mut TelegramClient,
    kind: StoryCollectionKind,
    seq: u64,
    body: &[u8],
) {
    if seq != c.stories.collection_seq {
        return;
    }
    c.stories.state.collection_loading = false;
    let Ok(resp) = types::stories::Stories::from_bytes(body) else {
        c.stories.state.collection_error = Some("Unable to decode stories collection".to_owned());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };
    let self_uid = c.session.user_id;
    let self_peer = ChatId::User(self_uid.unwrap_or(0));
    let items: Vec<StoryEntry> = resp
        .stories
        .into_iter()
        .filter_map(|item| decode_story_item(self_peer, &item, self_uid))
        .collect();
    match kind {
        StoryCollectionKind::Archive => c.stories.state.archive_stories = items,
        StoryCollectionKind::Highlights => c.stories.state.highlight_stories = items,
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_collection_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.stories.collection_seq {
        return;
    }
    c.stories.state.collection_loading = false;
    c.stories.state.collection_error = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_load_viewers(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    page: StoryViewersPage,
) {
    let Some(input_peer) = input_peer_for_story(c, peer) else {
        return;
    };
    let offset = match page {
        StoryViewersPage::FirstPage => String::new(),
        StoryViewersPage::NextPage => {
            let Some(next) = c
                .stories
                .state
                .viewer
                .as_ref()
                .and_then(|v| v.viewers.as_ref())
                .filter(|vs| vs.story_id == story_id && !vs.loading_more)
                .and_then(|vs| vs.next_offset.clone())
                .filter(|o| !o.is_empty())
            else {
                return;
            };
            next
        }
    };

    c.stories.viewers_seq = c.stories.viewers_seq.wrapping_add(1);
    let seq = c.stories.viewers_seq;

    if let Some(viewer) = &mut c.stories.state.viewer {
        match page {
            StoryViewersPage::FirstPage => {
                viewer.viewers = Some(StoryViewersState {
                    peer,
                    story_id,
                    loading: true,
                    loading_more: false,
                    error: None,
                    views_count: 0,
                    forwards_count: 0,
                    reactions_count: 0,
                    viewers: Vec::new(),
                    next_offset: None,
                });
            }
            StoryViewersPage::NextPage => {
                if let Some(vs) = &mut viewer.viewers {
                    vs.loading_more = true;
                    vs.error = None;
                }
            }
        }
    }

    let req = functions::stories::GetStoryViewsList {
        just_contacts: false,
        reactions_first: true,
        forwards_first: false,
        peer: input_peer,
        q: None,
        id: story_id,
        offset,
        limit: STORY_VIEWS_PAGE_LIMIT,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetStoryViewsList {
            story_id,
            page,
            seq,
        },
    );
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_story_views_list(
    c: &mut TelegramClient,
    story_id: i32,
    page: StoryViewersPage,
    seq: u64,
    body: &[u8],
) {
    if seq != c.stories.viewers_seq {
        return;
    }
    let Ok(resp) = types::stories::StoryViewsList::from_bytes(body) else {
        if let Some(vs) = c
            .stories
            .state
            .viewer
            .as_mut()
            .and_then(|v| v.viewers.as_mut())
        {
            vs.loading = false;
            vs.loading_more = false;
            vs.error = Some("Unable to decode story viewers list".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };

    sync::ingest_users_chats(c, &resp.users, &[]);

    let mut parsed_rows = Vec::new();
    for view in resp.views {
        if let enums::StoryView::StoryView(v) = view {
            let display_name = c.users.get(&v.user_id).map_or_else(
                || format!("User {}", v.user_id),
                crate::updates::UserRecord::display_name,
            );
            parsed_rows.push(StoryViewerRow {
                user_id: v.user_id,
                display_name,
                viewed_at: v.date,
                reaction: v.reaction.as_ref().and_then(|reaction| match reaction {
                    enums::Reaction::CustomEmoji(custom) => c
                        .custom_emoji_alts
                        .get(&custom.document_id)
                        .filter(|glyph| !glyph.is_empty())
                        .cloned()
                        .or_else(|| reaction_to_emoji(reaction)),
                    _ => reaction_to_emoji(reaction),
                }),
                blocked: v.blocked,
            });
        }
    }

    if let Some(vs) = c
        .stories
        .state
        .viewer
        .as_mut()
        .and_then(|v| v.viewers.as_mut())
        && vs.story_id == story_id
    {
        vs.loading = false;
        vs.loading_more = false;
        vs.views_count = resp.views_count;
        vs.forwards_count = resp.forwards_count;
        vs.reactions_count = resp.reactions_count;
        vs.next_offset = resp.next_offset.filter(|o| !o.is_empty());
        if page == StoryViewersPage::FirstPage {
            vs.viewers.clear();
        }
        for row in parsed_rows {
            if let Some(old) = vs.viewers.iter_mut().find(|old| old.user_id == row.user_id) {
                *old = row;
            } else {
                vs.viewers.push(row);
            }
        }
        let peer = vs.peer;
        reactions::apply_counts(
            c,
            peer,
            story_id,
            resp.views_count,
            Some(resp.forwards_count),
            Some(resp.reactions_count),
        );
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_viewers_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.stories.viewers_seq {
        return;
    }
    if let Some(vs) = c
        .stories
        .state
        .viewer
        .as_mut()
        .and_then(|v| v.viewers.as_mut())
    {
        vs.loading = false;
        vs.loading_more = false;
        vs.error = Some(friendly_story_error(error));
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(super) fn reaction_error(c: &mut TelegramClient, error: &RpcErrorInfo) {
    c.stories.state.status_message = Some(friendly_story_error(error));
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_action_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.stories.action_seq {
        return;
    }
    c.stories.state.action_busy = false;
    if let Some(viewer) = &mut c.stories.state.viewer {
        viewer.reply_sending = false;
    }
    c.stories.state.status_message = Some(friendly_story_error(error));
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(super) fn decode_story_item(
    peer: ChatId,
    item: &enums::StoryItem,
    self_uid: Option<i64>,
) -> Option<StoryEntry> {
    let enums::StoryItem::StoryItem(st) = item else {
        return None;
    };
    let (media_kind, media_summary, thumbnail) = extract_story_media(&st.media);
    let audience = if st.close_friends {
        StoryAudience::CloseFriends
    } else if st.selected_contacts {
        StoryAudience::SelectedContacts(Vec::new())
    } else if st.contacts {
        StoryAudience::Contacts
    } else {
        StoryAudience::Everyone
    };
    let (views_count, forwards_count, reactions_count) = st.views.as_ref().map_or((0, 0, 0), |v| {
        (
            v.views_count,
            v.forwards_count.unwrap_or(0),
            v.reactions_count.unwrap_or(0),
        )
    });
    let outgoing = st.out || matches!(peer, ChatId::User(uid) if Some(uid) == self_uid);
    let (overlays, repost_source) = super::story_extras::decode_story_overlays_and_repost(st);
    Some(StoryEntry {
        id: st.id,
        peer,
        date: st.date,
        expire_date: st.expire_date,
        caption: st.caption.clone().unwrap_or_default(),
        media_kind,
        media_summary,
        thumbnail,
        pinned: st.pinned,
        noforwards: st.noforwards,
        edited: st.edited,
        outgoing,
        audience,
        views_count,
        forwards_count,
        reactions_count,
        sent_reaction: st.sent_reaction.as_ref().and_then(reaction_to_emoji),
        overlays,
        repost_source,
    })
}

fn extract_story_media(
    media: &enums::MessageMedia,
) -> (StoryMediaKind, String, Option<SharedBytes>) {
    match media {
        enums::MessageMedia::VideoStream(stream) => {
            match super::group_calls::extract_input_group_call(&stream.call) {
                Some(call) => (StoryMediaKind::Live(call), "Live story".to_owned(), None),
                None => (
                    StoryMediaKind::Other,
                    "Live story unavailable".to_owned(),
                    None,
                ),
            }
        }
        enums::MessageMedia::Photo(mp) => {
            let thumb = mp.photo.as_ref().and_then(|p| match p {
                enums::Photo::Photo(photo) => photo.sizes.iter().find_map(|sz| match sz {
                    enums::PhotoSize::PhotoStrippedSize(s) => expand_stripped_jpeg(&s.bytes),
                    _ => None,
                }),
                enums::Photo::Empty(_) => None,
            });
            (StoryMediaKind::Photo, "Photo story".to_owned(), thumb)
        }
        enums::MessageMedia::Document(md) => {
            let is_video = md.document.as_ref().is_some_and(|d| match d {
                enums::Document::Document(doc) => doc.mime_type.starts_with("video/"),
                enums::Document::Empty(_) => false,
            });
            if is_video {
                (StoryMediaKind::Video, "Video story".to_owned(), None)
            } else {
                (StoryMediaKind::Other, "Media story".to_owned(), None)
            }
        }
        _ => (StoryMediaKind::Other, "Story".to_owned(), None),
    }
}

fn reaction_to_emoji(reaction: &enums::Reaction) -> Option<String> {
    match reaction {
        enums::Reaction::Emoji(e) => Some(e.emoticon.clone()),
        enums::Reaction::CustomEmoji(_) => Some(crate::CUSTOM_EMOJI_FALLBACK.to_owned()),
        enums::Reaction::Empty(_) | enums::Reaction::Paid(_) => None,
    }
}

pub(super) fn encode_story_audience(
    c: &TelegramClient,
    audience: &StoryAudience,
) -> Vec<enums::InputPrivacyRule> {
    match audience {
        StoryAudience::Everyone => vec![enums::InputPrivacyRule::InputPrivacyValueAllowAll(
            types::InputPrivacyValueAllowAll,
        )],
        StoryAudience::Contacts => vec![enums::InputPrivacyRule::InputPrivacyValueAllowContacts(
            types::InputPrivacyValueAllowContacts,
        )],
        StoryAudience::CloseFriends => {
            vec![enums::InputPrivacyRule::InputPrivacyValueAllowCloseFriends(
                types::InputPrivacyValueAllowCloseFriends,
            )]
        }
        StoryAudience::SelectedContacts(ids) => {
            let users: Vec<enums::InputUser> = ids
                .iter()
                .filter_map(|uid| {
                    let rec = c.users.get(uid)?;
                    Some(enums::InputUser::InputUser(types::InputUser {
                        user_id: *uid,
                        access_hash: rec.access_hash,
                    }))
                })
                .collect();
            if users.is_empty() {
                vec![enums::InputPrivacyRule::InputPrivacyValueAllowContacts(
                    types::InputPrivacyValueAllowContacts,
                )]
            } else {
                vec![enums::InputPrivacyRule::InputPrivacyValueAllowUsers(
                    types::InputPrivacyValueAllowUsers { users },
                )]
            }
        }
    }
}

fn input_peer_for_story(c: &TelegramClient, peer: ChatId) -> Option<enums::InputPeer> {
    if let ChatId::User(uid) = peer
        && c.session.user_id == Some(uid)
    {
        return Some(enums::InputPeer::Self_(types::InputPeerSelf));
    }
    c.input_peer_for(peer)
}

pub(super) fn resolve_peer_username(c: &TelegramClient, peer: ChatId) -> Option<String> {
    match peer {
        ChatId::User(uid) => c.users.get(&uid).and_then(|u| u.username.clone()),
        ChatId::Channel(cid) | ChatId::Group(cid) => {
            c.chats.get(&cid).and_then(|r| r.username.clone())
        }
        ChatId::Secret(_) => None,
    }
}

fn update_story_in_all_lists(
    c: &mut TelegramClient,
    peer: ChatId,
    story_id: i32,
    mut f: impl FnMut(&mut StoryEntry),
) {
    if let Some(s) = c
        .stories
        .preview
        .as_mut()
        .filter(|s| s.peer == peer && s.id == story_id)
    {
        f(s);
    }
    let state = &mut c.stories.state;
    for p in state
        .peers
        .iter_mut()
        .chain(state.viewer.as_mut().and_then(|v| v.saved.as_mut()))
    {
        if p.peer == peer
            && let Some(s) = p.stories.iter_mut().find(|s| s.id == story_id)
        {
            f(s);
        }
    }
    if let Some(s) = c
        .stories
        .state
        .archive_stories
        .iter_mut()
        .find(|s| s.peer == peer && s.id == story_id)
    {
        f(s);
    }
    if let Some(s) = c
        .stories
        .state
        .highlight_stories
        .iter_mut()
        .find(|s| s.peer == peer && s.id == story_id)
    {
        f(s);
    }
}

fn friendly_story_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "STORIES_TOO_MUCH" => "Daily story limit reached for this account".to_owned(),
        "STORY_PERIOD_INVALID" => {
            "This expiration duration requires a higher account tier; try 24h".to_owned()
        }
        "PREMIUM_ACCOUNT_REQUIRED" => {
            "This story option requires Telegram Premium and is not enabled in CranGram".to_owned()
        }
        "STORY_NOT_MODIFIED" => "Story already matches these settings".to_owned(),
        _ => format_rpc_error(error),
    }
}

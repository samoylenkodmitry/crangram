//! Story overlays (`L937`), eligible story/channel reposting (`L938`), and live story broadcasting (`L939`).

use crangram_tl::api::{enums, functions, types};

use super::{PendingRpc, TelegramClient, random_i64, stories::encode_story_audience, sync};
use crate::{
    ChatId, DirtySlices, GroupCallCommentItem, LiveStoryEndAction, LiveStorySession,
    StartLiveStoryRequest, StoryCaptionPosition, StoryLinkOverlay, StoryMusicOverlay,
    StoryOverlays, StoryReactionOverlay, StoryRepostSource, updates::peer_to_chat_id,
};

fn area_coords(x_permille: u16, y_permille: u16, w: f64, h: f64) -> types::MediaAreaCoordinates {
    types::MediaAreaCoordinates {
        x: f64::from(x_permille) / 10.0,
        y: f64::from(y_permille) / 10.0,
        w,
        h,
        rotation: 0.0,
        radius: Some(12.0),
    }
}

pub(crate) fn encode_story_media_areas(
    c: &TelegramClient,
    overlays: &StoryOverlays,
    repost_source: Option<&StoryRepostSource>,
) -> Option<Vec<enums::MediaArea>> {
    let mut areas = Vec::new();
    if let Some(link) = &overlays.link {
        let url = link.url.trim();
        if url.starts_with("https://") || url.starts_with("http://") {
            areas.push(enums::MediaArea::Url(types::MediaAreaUrl {
                coordinates: area_coords(link.x_permille, link.y_permille, 62.0, 11.0),
                url: url.to_owned(),
            }));
        }
    }
    if let Some(reaction) = &overlays.reaction {
        let emoji = reaction.emoji.trim();
        if !emoji.is_empty() {
            areas.push(enums::MediaArea::SuggestedReaction(
                types::MediaAreaSuggestedReaction {
                    dark: reaction.dark,
                    flipped: reaction.flipped,
                    coordinates: area_coords(reaction.x_permille, reaction.y_permille, 22.0, 14.0),
                    reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                        emoticon: emoji.to_owned(),
                    }),
                },
            ));
        }
    }
    if let Some(StoryRepostSource::ChannelPost {
        channel: ChatId::Channel(channel_id),
        msg_id,
        protected: false,
        ..
    }) = repost_source
        && let Some(ch) = c.chats.get(channel_id)
    {
        areas.push(enums::MediaArea::InputMediaAreaChannelPost(
            types::InputMediaAreaChannelPost {
                coordinates: area_coords(500, 480, 74.0, 28.0),
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: *channel_id,
                    access_hash: ch.access_hash,
                }),
                msg_id: *msg_id,
            },
        ));
    }
    (!areas.is_empty()).then_some(areas)
}

pub(crate) fn encode_story_music(overlays: &StoryOverlays) -> Option<enums::InputDocument> {
    let music = overlays.music.as_ref()?;
    let id = music.document_id?;
    Some(enums::InputDocument::InputDocument(types::InputDocument {
        id,
        access_hash: music.access_hash,
        file_reference: music.file_reference.clone(),
    }))
}

pub(crate) fn encode_story_repost_fwd(
    c: &TelegramClient,
    repost_source: Option<&StoryRepostSource>,
) -> (Option<enums::InputPeer>, Option<i32>, bool) {
    match repost_source {
        Some(StoryRepostSource::Story {
            peer,
            story_id,
            noforwards: false,
            ..
        }) => {
            let input_peer = c.input_peer_for(*peer);
            let modified = input_peer.is_some();
            (input_peer, Some(*story_id), modified)
        }
        _ => (None, None, false),
    }
}

pub(crate) fn decode_story_overlays_and_repost(
    st: &types::StoryItem,
) -> (StoryOverlays, Option<StoryRepostSource>) {
    let mut overlays = StoryOverlays::default();
    let mut repost = st.fwd_from.as_ref().and_then(|fwd| {
        let peer = fwd.from.as_ref().map_or(ChatId::User(0), peer_to_chat_id);
        let author_name = fwd
            .from_name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Peer {}", peer.stable_key()));
        fwd.story_id.map(|story_id| StoryRepostSource::Story {
            peer,
            story_id,
            author_name,
            noforwards: st.noforwards,
        })
    });
    if let Some(areas) = &st.media_areas {
        for area in areas {
            match area {
                enums::MediaArea::Url(u) => {
                    overlays.link = Some(StoryLinkOverlay {
                        url: u.url.clone(),
                        x_permille: (u.coordinates.x * 10.0).round().clamp(50.0, 950.0) as u16,
                        y_permille: (u.coordinates.y * 10.0).round().clamp(50.0, 950.0) as u16,
                    });
                }
                enums::MediaArea::SuggestedReaction(sr) => {
                    if let enums::Reaction::Emoji(em) = &sr.reaction {
                        overlays.reaction = Some(StoryReactionOverlay {
                            emoji: em.emoticon.clone(),
                            dark: sr.dark,
                            flipped: sr.flipped,
                            x_permille: (sr.coordinates.x * 10.0).round().clamp(50.0, 950.0) as u16,
                            y_permille: (sr.coordinates.y * 10.0).round().clamp(50.0, 950.0) as u16,
                        });
                    }
                }
                enums::MediaArea::ChannelPost(cp) => {
                    repost = Some(StoryRepostSource::ChannelPost {
                        channel: ChatId::Channel(cp.channel_id),
                        msg_id: cp.msg_id,
                        channel_title: format!("Channel {}", cp.channel_id),
                        excerpt: String::new(),
                        protected: st.noforwards,
                    });
                }
                _ => {}
            }
        }
    }
    if let Some(enums::Document::Document(doc)) = &st.music {
        let (title, performer) = doc
            .attributes
            .iter()
            .find_map(|attr| match attr {
                enums::DocumentAttribute::Audio(a) => Some((
                    a.title.clone().unwrap_or_else(|| "Story Track".to_owned()),
                    a.performer.clone().unwrap_or_default(),
                )),
                _ => None,
            })
            .unwrap_or_else(|| ("Story Track".to_owned(), String::new()));
        overlays.music = Some(StoryMusicOverlay {
            title,
            performer,
            document_id: Some(doc.id),
            access_hash: doc.access_hash,
            file_reference: doc.file_reference.clone(),
        });
    }
    overlays.caption_pos = StoryCaptionPosition::default();
    (overlays, repost)
}

pub(crate) fn handle_open_repost_story(c: &mut TelegramClient, peer: ChatId, story_id: i32) {
    let found = c
        .stories
        .state
        .peers
        .iter()
        .find(|p| p.peer == peer)
        .and_then(|p| {
            p.stories
                .iter()
                .find(|s| s.id == story_id)
                .map(|s| (p.title.clone(), s.noforwards))
        });
    let Some((author_name, noforwards)) = found else {
        c.stories.state.status_message = Some("Story is no longer available to repost".into());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    };
    if noforwards {
        c.stories.state.publish_error =
            Some("Protected stories cannot be reposted (content protection enabled).".into());
        c.stories.state.status_message =
            Some("Repost blocked: this story is protected against forwarding.".into());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    c.stories.state.viewer = None;
    c.stories.state.composer_open = true;
    c.stories.state.composer_target = None;
    c.stories.state.channel_quota = None;
    c.stories.state.publish_error = None;
    c.stories.state.pending_repost = Some(StoryRepostSource::Story {
        peer,
        story_id,
        author_name,
        noforwards: false,
    });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_open_repost_channel_post(c: &mut TelegramClient, chat: ChatId, msg_id: i32) {
    let ChatId::Channel(channel_id) = chat else {
        c.status_banner = Some("Only channel messages can be reposted to stories.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    let channel_protected = c.chats.get(&channel_id).is_some_and(|ch| ch.protected);
    let msg = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == i64::from(msg_id)));
    let msg_protected = msg.is_some_and(|m| m.protected);
    if channel_protected || msg_protected {
        c.stories.state.publish_error =
            Some("Protected channel posts cannot be reposted to stories.".into());
        c.status_banner = Some("Protected channel posts cannot be reposted to stories.".into());
        c.mark_dirty_slices(DirtySlices::STORIES.union(DirtySlices::BANNER));
        return;
    }
    let channel_title = c
        .chats
        .get(&channel_id)
        .map_or_else(|| format!("Channel {channel_id}"), |ch| ch.title.clone());
    let excerpt = msg.map_or_default(|m| {
        crate::rich_text::preview_text(&m.text, &m.entities)
            .chars()
            .take(100)
            .collect::<String>()
    });
    c.stories.state.composer_open = true;
    c.stories.state.composer_target = None;
    c.stories.state.channel_quota = None;
    c.stories.state.publish_error = None;
    c.stories.state.pending_repost = Some(StoryRepostSource::ChannelPost {
        channel: chat,
        msg_id,
        channel_title,
        excerpt,
        protected: false,
    });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_open_live_story(c: &mut TelegramClient) {
    c.stories.state.live_story_open = true;
    c.stories.state.publish_error = None;
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_close_live_story(c: &mut TelegramClient) {
    if c.stories.state.live_story_open {
        c.stories.state.live_story_open = false;
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}

pub(crate) fn handle_start_live_story(c: &mut TelegramClient, req_data: StartLiveStoryRequest) {
    if !c.link.is_ready() {
        c.stories.state.publish_error =
            Some("Reconnect before starting a live story broadcast.".into());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    c.stories.publish_seq = c.stories.publish_seq.wrapping_add(1);
    let seq = c.stories.publish_seq;
    c.stories.state.publishing = true;
    c.stories.state.publish_error = None;
    c.stories.state.live_story_open = true;
    let parsed = crate::parse_markdown(&req_data.caption);
    let entities = crate::rich_text::encode_entities(&parsed.text, &parsed.entities);
    let privacy_rules = encode_story_audience(c, &req_data.audience);
    let self_peer = c.session.user_id.map_or(ChatId::User(0), ChatId::User);
    c.stories.state.live_story = Some(LiveStorySession {
        peer: self_peer,
        story_id: None,
        call_ref: None,
        caption: parsed.text.clone(),
        audience: req_data.audience,
        messages_enabled: req_data.messages_enabled,
        rtmp_stream: req_data.rtmp_stream,
        active: false,
        replay_saved: false,
        comments: Vec::new(),
    });
    let rpc = functions::stories::StartLive {
        pinned: req_data.pinned,
        noforwards: req_data.noforwards,
        rtmp_stream: req_data.rtmp_stream,
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        caption: (!parsed.text.is_empty()).then_some(parsed.text),
        entities: (!entities.is_empty()).then_some(entities),
        privacy_rules,
        random_id: random_i64(),
        messages_enabled: Some(req_data.messages_enabled),
        // Never authorize paid Stars messages on live stories.
        send_paid_messages_stars: None,
    };
    c.send_rpc_tracked(&rpc, PendingRpc::StartLiveStory { seq });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn on_live_story_started(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.stories.publish_seq {
        return;
    }
    c.stories.state.publishing = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut live) = c.stories.state.live_story {
        live.active = true;
        if let Some(room) = &c.group_call.room {
            live.call_ref = Some(room.call_ref);
        }
    }
    c.stories.state.status_message = Some("Live story broadcast is on air".into());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_send_live_story_comment(c: &mut TelegramClient, text: String) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let Some(live) = c.stories.state.live_story.as_mut() else {
        return;
    };
    if !live.active {
        c.stories.state.publish_error =
            Some("Start the live story before sending chat messages.".into());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    if !live.messages_enabled {
        c.stories.state.publish_error =
            Some("Chat overlay is disabled for this live story.".into());
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    let next_id = live.comments.last().map_or(1, |m| m.id.saturating_add(1));
    let self_peer = c.session.user_id.map_or(ChatId::User(0), ChatId::User);
    live.comments.push(GroupCallCommentItem {
        id: next_id,
        sender_peer: self_peer,
        sender_name: "You".to_owned(),
        date: 0,
        text: trimmed.to_owned(),
        from_admin: true,
        paid_stars: None,
    });
    let call_ref = live.call_ref;
    if let Some(cr) = call_ref
        && c.link.is_ready()
    {
        let rpc = functions::phone::SendGroupCallMessage {
            call: enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
                id: cr.id,
                access_hash: cr.access_hash,
            }),
            random_id: random_i64(),
            message: types::TextWithEntities {
                text: trimmed.to_owned(),
                entities: Vec::new(),
            },
            allow_paid_stars: None,
            send_as: None,
        };
        c.send_rpc_tracked(&rpc, PendingRpc::SendGroupCallMessage { call_id: cr.id });
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(crate) fn handle_end_live_story(c: &mut TelegramClient, action: LiveStoryEndAction) {
    let Some(ref mut live) = c.stories.state.live_story else {
        return;
    };
    live.active = false;
    let peer = live.peer;
    let story_id = live.story_id;
    let call_ref = live.call_ref;
    match action {
        LiveStoryEndAction::SaveReplay => {
            live.replay_saved = true;
            c.stories.state.status_message =
                Some("Live story ended — replay saved to your profile".into());
        }
        LiveStoryEndAction::Discard => {
            live.replay_saved = false;
            c.stories.state.status_message = Some("Live story ended and replay discarded".into());
            if let Some(sid) = story_id
                && c.link.is_ready()
            {
                let req = functions::stories::DeleteStories {
                    peer: enums::InputPeer::Self_(types::InputPeerSelf),
                    id: vec![sid],
                };
                c.stories.action_seq = c.stories.action_seq.wrapping_add(1);
                let seq = c.stories.action_seq;
                c.send_rpc_tracked(
                    &req,
                    PendingRpc::DeleteStory {
                        peer,
                        story_id: sid,
                        seq,
                    },
                );
            }
        }
    }
    if let Some(cr) = call_ref
        && c.link.is_ready()
    {
        let req = functions::phone::DiscardGroupCall {
            call: enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
                id: cr.id,
                access_hash: cr.access_hash,
            }),
        };
        c.send_rpc_tracked(
            &req,
            PendingRpc::DiscardGroupCall {
                chat: None,
                call_id: cr.id,
            },
        );
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

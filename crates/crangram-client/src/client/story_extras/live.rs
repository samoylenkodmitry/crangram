//! Telegram returns a live story's stream in its own video media.
//! An unrelated video chat can be active at the same time.

pub(in crate::client) mod authors;

use crangram_tl::{
    TlDeserialize, TlFunction, TlReader,
    api::{enums, functions, types},
};

use crate::{
    ChatId, DirtySlices, LiveStoryEndAction, LiveStoryPhase as Phase, LiveStoryTarget as Target,
    client::{
        PendingRpc, TelegramClient,
        group_call_stream::free_comment,
        group_calls::{extract_input_group_call, input_group_call},
        stories, sync, tracked_rpc,
    },
    updates::peer_to_chat_id,
};

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Resolve(u64),
    Authors(Target),
    Select(Target, ChatId),
    Comment(Target, i64),
    End(Target, LiveStoryEndAction),
    Remove(Target),
}

fn send(c: &mut TelegramClient, rpc: &impl TlFunction, request: Request) {
    if !c.link.is_ready() {
        failed(c, request, "Reconnect to manage the live story.".into());
    } else if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        rpc,
        PendingRpc::LiveStory(request),
    ) {
        failed(c, request, reason);
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(in crate::client) fn observe(c: &mut TelegramClient, peer: ChatId, item: &enums::StoryItem) {
    let Some(live) = c.stories.state.live_story.as_mut() else {
        return;
    };
    if c.session.user_id.map(ChatId::User) != Some(peer)
        || live.peer != peer
        || live.phase == Phase::Removed
    {
        return;
    }
    match item {
        enums::StoryItem::StoryItem(story) => match story.media.as_ref() {
            enums::MessageMedia::VideoStream(stream)
                if live.phase == Phase::Starting
                    && story.id > 0
                    && i64::from(story.expire_date)
                        > cranpose_services::unix_time_secs() as i64 =>
            {
                let Some(call) = extract_input_group_call(&stream.call) else {
                    return;
                };
                live.target = Some(Target { id: story.id, call });
                live.rtmp_stream = stream.rtmp_stream;
                live.phase = Phase::Live;
                super::super::group_call_stream::policy::load(c);
                c.stories.state.publishing = false;
                c.stories.state.publish_error = None;
            }
            enums::MessageMedia::Document(media)
                if matches!(&media.document, Some(enums::Document::Document(_)))
                    && live.target.is_some_and(|target| target.id == story.id)
                    && live.phase != Phase::Removing =>
            {
                live.phase = Phase::Replay
            }
            _ => return,
        },
        enums::StoryItem::Deleted(deleted)
            if live.target.is_some_and(|target| target.id == deleted.id) =>
        {
            live.phase = Phase::Removed;
        }
        _ => return,
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(in crate::client) fn call_update(c: &mut TelegramClient, u: &types::UpdateGroupCall) {
    let Some(live) = c.stories.state.live_story.as_mut() else {
        return;
    };
    let Some(target) = live.target else { return };
    if !matches!(live.phase, Phase::Live | Phase::Ending)
        || u.peer
            .as_ref()
            .is_some_and(|peer| peer_to_chat_id(peer) != live.peer)
    {
        return;
    }
    match &u.call {
        enums::GroupCall::GroupCall(call) if call.id == target.call.id && !call.min => {
            live.messages_enabled = call.messages_enabled;
            if !live.authors.saving
                && let Some(peer) = call.default_send_as.as_ref()
            {
                let author = peer_to_chat_id(peer);
                if live.authors.selected != Some(author) {
                    live.authors.selected = Some(author);
                    if live.authors.selected_option().is_none() && live.messages_enabled {
                        authors::load(c, target);
                    }
                }
            }
        }
        enums::GroupCall::Discarded(call) if call.id == target.call.id => {
            live.phase = Phase::Processing
        }
        _ => return,
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(in crate::client) fn disconnected(c: &mut TelegramClient) -> bool {
    let Some(live) = c.stories.state.live_story.as_mut() else {
        return false;
    };
    if live.phase == Phase::Starting {
        c.stories.state.live_story = None;
        return true;
    }
    let mut changed = false;
    if live.authors.loading || live.authors.saving {
        live.authors.loading = false;
        live.authors.saving = false;
        live.authors.error =
            Some("Disconnected before Telegram confirmed the comment author.".into());
        changed = true;
    }
    if live.sending || live.moderating || matches!(live.phase, Phase::Ending | Phase::Removing) {
        live.moderating = false;
        live.sending = false;
        live.phase = match live.phase {
            Phase::Ending => Phase::Live,
            Phase::Removing => Phase::Processing,
            phase => phase,
        };
        c.stories.state.publish_error =
            Some("Disconnected before Telegram confirmed the live story change.".into());
        changed = true;
    }
    changed
}

fn starting(c: &TelegramClient, seq: u64) -> bool {
    c.stories.publish_seq == seq
        && c.stories
            .state
            .live_story
            .as_ref()
            .is_some_and(|live| live.phase == Phase::Starting)
}

pub(in crate::client) fn started(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.stories.publish_seq {
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    if starting(c, seq) {
        // A short start response can omit the story. Read the owner's stories once.
        send(
            c,
            &functions::stories::GetPeerStories {
                peer: enums::InputPeer::Self_(types::InputPeerSelf),
            },
            Request::Resolve(seq),
        );
    }
}

pub(in crate::client) fn start_failed(c: &mut TelegramClient, seq: u64, reason: String) {
    if starting(c, seq) {
        c.stories.state.publishing = false;
        c.stories.state.live_story = None;
        c.stories.state.publish_error = Some(reason);
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}

fn current(c: &mut TelegramClient, target: Target) -> Option<&mut crate::LiveStorySession> {
    let owner = ChatId::User(c.session.user_id?);
    c.stories
        .state
        .live_story
        .as_mut()
        .filter(|live| live.peer == owner && live.target == Some(target))
}

pub(in crate::client) fn comment(
    c: &mut TelegramClient,
    target: Target,
    author: ChatId,
    text: String,
) {
    let Some(sender) = authors::sender(c, target, author) else {
        return;
    };
    let Some(live) = current(c, target) else {
        return;
    };
    let text = text.trim();
    if live.phase != Phase::Live || !live.messages_enabled || live.sending || text.is_empty() {
        return;
    }
    if let Some((_, limit)) = live.comment_policy.overflow(text) {
        c.stories.state.publish_error =
            Some(format!("Shorten this comment to {limit} characters."));
        c.mark_dirty_slices(DirtySlices::STORIES);
        return;
    }
    live.sending = true;
    c.stories.state.publish_error = None;
    let mut rpc = free_comment(target.call, text);
    rpc.send_as = Some(sender);
    send(c, &rpc, Request::Comment(target, rpc.random_id));
}

pub(in crate::client) fn end(c: &mut TelegramClient, target: Target, action: LiveStoryEndAction) {
    let Some(live) = current(c, target) else {
        return;
    };
    if live.phase != Phase::Live {
        return;
    }
    live.phase = Phase::Ending;
    c.stories.state.publish_error = None;
    let rpc = functions::phone::DiscardGroupCall {
        call: input_group_call(target.call),
    };
    send(c, &rpc, Request::End(target, action));
}

pub(in crate::client) fn received(
    c: &mut TelegramClient,
    request: Request,
    body: &[u8],
    now_ms: u64,
) {
    match request {
        Request::Authors(target) => return authors::loaded(c, target, body),
        Request::Select(target, author) => return authors::saved(c, target, author, body),
        Request::Resolve(seq) => {
            if !starting(c, seq) {
                return;
            }
            if let Ok(page) = types::stories::PeerStories::from_bytes(body) {
                let peer = peer_to_chat_id(&page.stories.peer);
                for item in &page.stories.stories {
                    observe(c, peer, item);
                }
            }
            start_failed(c,seq,"Telegram did not return your live stream. Check your stories before starting again.".into());
        }
        Request::Remove(target) => {
            if !TlReader::new(body)
                .read_vector::<i32>()
                .is_ok_and(|ids| ids.contains(&target.id))
            {
                return failed(c, request, "Telegram did not confirm story removal.".into());
            }
            let Some(live) = current(c, target) else {
                return;
            };
            live.phase = Phase::Removed;
            let peer = live.peer;
            stories::live::remove(c, peer, target.id);
        }
        Request::Comment(target, _) | Request::End(target, _) => {
            let Ok(updates) = enums::Updates::from_bytes(body) else {
                return failed(
                    c,
                    request,
                    "Telegram did not confirm the live story change.".into(),
                );
            };
            sync::process_updates(c, updates, now_ms);
            let Some(live) = current(c, target) else {
                return;
            };
            if let Request::Comment(_, receipt) = request {
                live.sending = false;
                live.sent = Some(receipt);
            } else if live.phase != Phase::Removed {
                if matches!(request, Request::End(_, LiveStoryEndAction::Discard)) {
                    live.phase = Phase::Removing;
                    let rpc = functions::stories::DeleteStories {
                        peer: enums::InputPeer::Self_(types::InputPeerSelf),
                        id: vec![target.id],
                    };
                    send(c, &rpc, Request::Remove(target));
                } else if live.phase == Phase::Ending {
                    live.phase = Phase::Processing;
                }
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(in crate::client) fn failed(c: &mut TelegramClient, request: Request, reason: String) {
    match request {
        Request::Authors(target) | Request::Select(target, _) => {
            return authors::failed(c, target, reason);
        }
        Request::Resolve(seq) => return start_failed(c, seq, reason),
        Request::Comment(target, _) => {
            let Some(live) = current(c, target) else {
                return;
            };
            live.sending = false;
        }
        Request::End(target, _) => {
            let Some(live) = current(c, target) else {
                return;
            };
            if live.phase == Phase::Ending {
                live.phase = Phase::Live;
            }
        }
        Request::Remove(target) => {
            let Some(live) = current(c, target) else {
                return;
            };
            if live.phase != Phase::Removing {
                return;
            }
            live.phase = Phase::Processing;
        }
    }
    c.stories.state.publish_error = Some(reason);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

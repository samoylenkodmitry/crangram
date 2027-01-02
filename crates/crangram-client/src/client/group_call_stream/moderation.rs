//! Review and submit a live overlay action against the original participant.
//! Server update IDs determine which messages a participant-wide deletion removed.

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions},
};

use crate::{
    ChatId, DirtySlices, GroupCallCommentItem, LiveCommentRemoval as Review,
    LiveCommentScope as Scope, LiveCommentSource as Source, LiveStoryPhase,
    client::{PendingRpc, TelegramClient, group_calls::input_group_call, sync, tracked_rpc},
};

fn visible(c: &TelegramClient, source: Source) -> Option<&[GroupCallCommentItem]> {
    match source {
        Source::Room(call) => {
            let state = &c.group_call;
            let room = state.room.as_ref()?;
            (state.open && !state.loading && super::accepts_comments(c, call) && room.can_manage)
                .then_some(room.comments.as_slice())
        }
        Source::Story(target) => {
            let state = &c.stories.state;
            let story = state.live_story.as_ref()?;
            (state.live_story_open
                && story.target == Some(target)
                && c.session.user_id.map(ChatId::User) == Some(story.peer)
                && story.phase == LiveStoryPhase::Live
                && story.messages_enabled
                && !story.moderating)
                .then_some(story.comments.as_slice())
        }
    }
}

fn own(c: &TelegramClient, review: Review) -> bool {
    c.session.user_id.map(ChatId::User) == Some(review.author)
        || matches!(review.source, Source::Story(_))
            && c.stories.state.live_story.as_ref().is_some_and(|story| {
                story
                    .authors
                    .peers
                    .iter()
                    .any(|choice| choice.peer == review.author)
            })
}

pub(in crate::client) fn submit(c: &mut TelegramClient, review: Review) {
    let Some(messages) = visible(c, review.source) else {
        return;
    };
    if !messages
        .iter()
        .any(|message| message.id == review.message_id && message.sender_peer == review.author)
        || (own(c, review)
            && (review.scope == Scope::Participant || review.moderation.report_spam()))
    {
        return;
    }
    if !c.link.is_ready() {
        return failed(
            c,
            review.source,
            "Reconnect before removing comments.".into(),
        );
    }
    let call = input_group_call(match review.source {
        Source::Room(call) => call,
        Source::Story(story) => story.call,
    });
    let report_spam = review.moderation.report_spam();
    match review.scope {
        Scope::Single => {
            let rpc = functions::phone::DeleteGroupCallMessages {
                call,
                report_spam,
                messages: vec![review.message_id],
            };
            send(c, review, &rpc);
        }
        Scope::Participant => {
            let Some(participant) = c.input_peer_for(review.author).filter(|_| {
                !matches!(review.author, ChatId::User(_)) || c.access_hash_for(review.author) != 0
            }) else {
                return failed(c,review.source,"Telegram has not supplied the participant details. You can still delete one comment.".into());
            };
            let rpc = functions::phone::DeleteGroupCallParticipantMessages {
                call,
                report_spam,
                participant,
            };
            send(c, review, &rpc);
        }
    }
}

fn send(c: &mut TelegramClient, review: Review, rpc: &impl TlFunction) {
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        rpc,
        PendingRpc::ModerateLiveComment(review),
    ) {
        return failed(c, review.source, reason);
    }
    match review.source {
        Source::Room(_) => {
            c.group_call.busy = true;
            c.group_call.error = None;
            c.group_call.status_message = None;
            c.mark_dirty_slices(DirtySlices::CALL);
        }
        Source::Story(_) => {
            if let Some(live) = c.stories.state.live_story.as_mut() {
                live.moderating = true;
            }
            c.stories.state.publish_error = None;
            c.mark_dirty_slices(DirtySlices::STORIES);
        }
    }
}

pub(in crate::client) fn received(
    c: &mut TelegramClient,
    review: Review,
    body: &[u8],
    now_ms: u64,
) {
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        return failed(
            c,
            review.source,
            "Telegram did not confirm the removal.".into(),
        );
    };
    sync::process_updates(c, updates, now_ms);
    let list = match review.source {
        Source::Room(call) => {
            let Some(room) = c
                .group_call
                .room
                .as_mut()
                .filter(|room| room.call_ref == call)
            else {
                return;
            };
            c.group_call.busy = false;
            &mut room.comments
        }
        Source::Story(target) => {
            let Some(story) = c
                .stories
                .state
                .live_story
                .as_mut()
                .filter(|s| s.target == Some(target))
            else {
                return;
            };
            story.moderating = false;
            &mut story.comments
        }
    };
    if review.scope == Scope::Single {
        list.retain(|item| item.id != review.message_id || item.sender_peer != review.author);
    }
    c.mark_dirty_slices(match review.source {
        Source::Room(_) => DirtySlices::CALL,
        Source::Story(_) => DirtySlices::STORIES,
    });
}

pub(in crate::client) fn failed(c: &mut TelegramClient, source: Source, reason: String) {
    match source {
        Source::Room(call)
            if c.group_call
                .room
                .as_ref()
                .is_some_and(|room| room.call_ref == call) =>
        {
            c.group_call.busy = false;
            super::set_error(c, &reason);
        }
        Source::Story(target) => {
            let Some(story) = c
                .stories
                .state
                .live_story
                .as_mut()
                .filter(|s| s.target == Some(target))
            else {
                return;
            };
            story.moderating = false;
            c.stories.state.publish_error = Some(reason);
            c.mark_dirty_slices(DirtySlices::STORIES);
        }
        Source::Room(_) => {}
    }
}

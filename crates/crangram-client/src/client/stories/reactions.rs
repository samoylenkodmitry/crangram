//! Story reactions from this account and notifications for the author's own stories.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::{NotifyRequest, default_notifier, unix_time_secs};

use super::{
    PendingRpc, StoryViewersPage, TelegramClient, input_peer_for_story, update_story_in_all_lists,
};
use crate::{
    ChatId, DirtySlices, NotificationLink, ReactionAlertAudience, ReactionKind,
    notification_link::Target, updates::peer_to_chat_id,
};

pub(super) fn supersede(c: &mut TelegramClient, peer: ChatId, id: i32) {
    c.pending_rpcs.retain(|_, request| {
        !matches!(request,
        PendingRpc::SendStoryReaction(pending) if pending.peer == peer && pending.story_id == id)
    });
}

pub(in crate::client) fn sent(c: &mut TelegramClient, update: &types::UpdateSentStoryReaction) {
    let peer = peer_to_chat_id(&update.peer);
    supersede(c, peer, update.story_id);
    let reaction = ReactionKind::from_tl(&update.reaction);
    let label = reaction.map(|kind| kind.display_label(&c.custom_emoji_alts));
    set_sent(c, peer, update.story_id, label);
}

pub(super) fn set_sent(c: &mut TelegramClient, peer: ChatId, id: i32, label: Option<String>) {
    let mut changed = false;
    update_story_in_all_lists(c, peer, id, |story| {
        if story.sent_reaction == label {
            return;
        }
        // A different emoji from the same account replaces the original vote.
        match (story.sent_reaction.is_some(), label.is_some()) {
            (false, true) => story.reactions_count = story.reactions_count.saturating_add(1),
            (true, false) => story.reactions_count = story.reactions_count.saturating_sub(1).max(0),
            _ => {}
        }
        story.sent_reaction.clone_from(&label);
        changed = true;
    });
    if changed {
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}

pub(in crate::client) fn incoming(c: &mut TelegramClient, update: &types::UpdateNewStoryReaction) {
    process(c, update, true);
}

pub(in crate::client) fn settings_ready(c: &mut TelegramClient) {
    for (_, update) in std::mem::take(&mut c.stories.pending_reactions) {
        process(c, &update, false);
    }
}

fn process(c: &mut TelegramClient, update: &types::UpdateNewStoryReaction, refresh: bool) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    let id = update.story_id;
    let peer = peer_to_chat_id(&update.peer);
    if id <= 0 || c.restricted_peers.contains_key(&peer) {
        return;
    }
    // The notification belongs to the author's story. A reactor's private
    // conversation must never become the tap destination.
    let publisher = match peer {
        ChatId::User(_) => ChatId::User(owner),
        ChatId::Channel(_) => peer,
        _ => return,
    };
    c.stories.pending_reactions.remove(&(publisher, id));
    let state = &c.stories.state;
    let tray = state.peers.iter().find(|row| row.peer == publisher);
    let own = tray
        .into_iter()
        .flat_map(|row| &row.stories)
        .chain(&state.highlight_stories)
        .chain(&state.archive_stories)
        .find(|story| story.peer == publisher && story.id == id);
    if own.is_some_and(|story| {
        !story.outgoing
            || (!story.pinned && i64::from(story.expire_date) <= unix_time_secs() as i64)
    }) || (matches!(publisher, ChatId::Channel(_)) && own.is_none())
    {
        return;
    }
    let visible = state
        .viewer
        .as_ref()
        .filter(|v| v.peer == publisher)
        .filter(|v| {
            v.source(&state.peers)
                .and_then(|row| row.stories.get(v.story_index))
                .is_some_and(|s| s.id == id)
        });
    let open = visible.is_some() && c.app_lock.visible();
    let viewers = visible.is_some_and(|v| v.viewers.as_ref().is_some_and(|vs| vs.story_id == id));
    if refresh {
        if viewers && open {
            super::handle_load_viewers(c, publisher, id, StoryViewersPage::FirstPage);
        } else if own.is_some() {
            refresh_counts(c, publisher, id);
        }
    }
    if matches!(update.reaction, enums::Reaction::Empty(_)) {
        dismiss(c, publisher, |story| story == id);
        return;
    }
    let settings = &c.notify_settings.reactions;
    if open
        || c.notify_settings.reactions_busy
        || c.stories.reaction_alerts.contains_key(&(publisher, id))
    {
        return;
    }
    if !c.notify_settings.reactions_loaded {
        if c.notify_settings.reactions_loading {
            c.stories
                .pending_reactions
                .insert((publisher, id), update.clone());
        }
        return;
    }
    if settings.stories == ReactionAlertAudience::Off {
        return;
    }
    // Telegram applies stories_notify_from. When the update identifies a
    // different user, recheck a contacts-only preference against the local account.
    if settings.stories == ReactionAlertAudience::Contacts
        && peer != publisher
        && !super::super::reaction_alerts::permitted(c, peer, settings.stories)
    {
        return;
    }
    let notifier = default_notifier();
    if !notifier.allowed() {
        return;
    }
    let destination = NotificationLink {
        owner,
        environment: c.session.env,
        target: Target::Story {
            peer: publisher,
            id,
        },
    }
    .to_string();
    let tag = format!("reaction:{destination}");
    let text = if c.app_lock.hides_alerts() || !settings.show_previews {
        "New reaction".to_owned()
    } else if let Some(kind) = ReactionKind::from_tl(&update.reaction) {
        format!(
            "Someone reacted {} to your story",
            kind.display_label(&c.custom_emoji_alts)
        )
    } else {
        "New story reaction".to_owned()
    };
    notifier.notify(
        NotifyRequest::new(&tag, "CranGram", text)
            .with_sound(super::super::notify_settings::system_sound(
                c,
                &settings.sound,
            ))
            .with_deeplink(destination),
    );
    c.stories.reaction_alerts.insert((publisher, id), tag);
}

pub(super) fn dismiss(c: &mut TelegramClient, peer: ChatId, matching: impl Fn(i32) -> bool) {
    c.stories
        .pending_reactions
        .retain(|&(publisher, id), _| publisher != peer || !matching(id));
    c.stories.reaction_alerts.retain(|&(publisher, id), tag| {
        if publisher == peer && matching(id) {
            default_notifier().cancel(tag);
            return false;
        }
        true
    });
}

pub(in crate::client) enum CountResponse {
    Apply,
    Refresh,
}

fn refresh_counts(c: &mut TelegramClient, peer: ChatId, id: i32) {
    if !c.link.is_ready() || c.restricted_peers.contains_key(&peer) {
        return;
    }
    let Some(input) = input_peer_for_story(c, peer) else {
        return;
    };
    for pending in c.pending_rpcs.values_mut() {
        if let PendingRpc::StoryReactionCounts {
            peer: other,
            id: other_id,
            changed,
        } = pending
            && *other == peer
            && *other_id == id
        {
            *changed = CountResponse::Refresh;
            return;
        }
    }
    let request = functions::stories::GetStoriesViews {
        peer: input,
        id: vec![id],
    };
    c.send_rpc_tracked(
        &request,
        PendingRpc::StoryReactionCounts {
            peer,
            id,
            changed: CountResponse::Apply,
        },
    );
}

pub(in crate::client) fn counts(
    c: &mut TelegramClient,
    peer: ChatId,
    id: i32,
    changed: CountResponse,
    body: &[u8],
) {
    if c.restricted_peers.contains_key(&peer) {
        return;
    }
    if matches!(changed, CountResponse::Refresh) {
        refresh_counts(c, peer, id);
        return;
    }
    let Ok(result) = types::stories::StoryViews::from_bytes(body) else {
        return;
    };
    let [views] = result.views.as_slice() else {
        return;
    };
    apply_counts(
        c,
        peer,
        id,
        views.views_count,
        views.forwards_count,
        views.reactions_count,
    );
}

pub(super) fn apply_counts(
    c: &mut TelegramClient,
    peer: ChatId,
    id: i32,
    views: i32,
    forwards: Option<i32>,
    reactions: Option<i32>,
) {
    update_story_in_all_lists(c, peer, id, |story| {
        story.views_count = views;
        if let Some(total) = forwards {
            story.forwards_count = total;
        }
        if let Some(total) = reactions {
            story.reactions_count = total;
        }
    });
    c.mark_dirty_slices(DirtySlices::STORIES);
}

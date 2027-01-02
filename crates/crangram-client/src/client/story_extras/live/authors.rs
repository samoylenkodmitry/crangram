//! Live story defaults belong to the video stream, never to the regular chat.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    ChatId, DirtySlices, Phase, Request, Target, TelegramClient, current, input_group_call,
    peer_to_chat_id, send, sync,
};
use crate::{SendAsState, client::send_as};

pub(in crate::client) fn initial(c: &TelegramClient, owner: ChatId) -> SendAsState {
    SendAsState {
        chat: owner,
        peers: vec![send_as::available(c, owner)],
        selected: Some(owner),
        loading: false,
        saving: false,
        error: None,
    }
}

pub(in crate::client) fn load(c: &mut TelegramClient, target: Target) {
    let Some(live) = current(c, target) else {
        return;
    };
    if live.phase != Phase::Live
        || !live.messages_enabled
        || live.authors.loading
        || live.authors.saving
    {
        return;
    }
    live.authors.loading = true;
    live.authors.error = None;
    let owner = live.peer;
    let Some(peer) = c.input_peer_for(owner) else {
        return failed(c, target, "The story owner is unavailable.".into());
    };
    send(
        c,
        &functions::channels::GetSendAs {
            for_live_stories: true,
            for_paid_reactions: false,
            peer,
        },
        Request::Authors(target),
    );
}

pub(super) fn loaded(c: &mut TelegramClient, target: Target, body: &[u8]) {
    let Some(live) = current(c, target) else {
        return;
    };
    if !live.authors.loading {
        return;
    }
    let owner = live.peer;
    let Ok(list) = types::channels::SendAsPeers::from_bytes(body) else {
        return failed(
            c,
            target,
            "Telegram did not return the comment authors.".into(),
        );
    };
    sync::ingest_users_chats(c, &list.users, &list.chats);
    let mut choices = initial(c, owner).peers;
    for entry in list.peers {
        let author = peer_to_chat_id(&entry.peer);
        if !matches!(author, ChatId::Channel(_))
            || (entry.premium_required && !c.is_premium())
            || c.input_peer_for(author).is_none()
            || choices.iter().any(|choice| choice.peer == author)
        {
            continue;
        }
        let mut choice = send_as::available(c, author);
        choice.premium_required = entry.premium_required;
        choices.push(choice);
    }
    let Some(live) = current(c, target) else {
        return;
    };
    live.authors.peers = choices;
    live.authors.loading = false;
    // A revoked channel must never silently fall back to the personal account.
    if live.authors.selected_option().is_none() {
        live.authors.error = Some("Choose a new author before sending a comment.".into());
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

fn eligible(c: &TelegramClient, target: Target, author: ChatId) -> Option<enums::InputPeer> {
    let live = c.stories.state.live_story.as_ref()?;
    if live.target != Some(target)
        || live.phase != Phase::Live
        || !live.messages_enabled
        || live.sending
        || live.authors.loading
        || live.authors.saving
    {
        return None;
    }
    let choice = live.authors.peers.iter().find(|p| p.peer == author)?;
    if choice.premium_required && !c.is_premium() {
        return None;
    }
    c.input_peer_for(author)
}

pub(in crate::client) fn select(c: &mut TelegramClient, target: Target, author: ChatId) {
    let Some(send_as) = eligible(c, target, author) else {
        return;
    };
    let Some(live) = current(c, target) else {
        return;
    };
    if live.authors.selected == Some(author) {
        return;
    }
    live.authors.saving = true;
    live.authors.error = None;
    send(
        c,
        &functions::phone::SaveDefaultSendAs {
            call: input_group_call(target.call),
            send_as,
        },
        Request::Select(target, author),
    );
}

pub(super) fn saved(c: &mut TelegramClient, target: Target, author: ChatId, body: &[u8]) {
    let Some(live) = current(c, target) else {
        return;
    };
    if !live.authors.saving {
        return;
    }
    if !matches!(bool::from_bytes(body), Ok(true)) {
        return failed(
            c,
            target,
            "Telegram did not change the story author.".into(),
        );
    }
    live.authors.saving = false;
    live.authors.selected = Some(author);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(super) fn failed(c: &mut TelegramClient, target: Target, reason: String) {
    let Some(live) = current(c, target) else {
        return;
    };
    live.authors.saving = false;
    live.authors.loading = false;
    live.authors.error = Some(reason);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(super) fn sender(
    c: &mut TelegramClient,
    target: Target,
    author: ChatId,
) -> Option<enums::InputPeer> {
    let live = current(c, target)?;
    if live.authors.selected != Some(author)
        || live.sending
        || live.authors.saving
        || live.authors.loading
    {
        return None;
    }
    let peer = eligible(c, target, author);
    if peer.is_none() {
        failed(
            c,
            target,
            "Refresh the story authors and select an available account.".into(),
        );
    }
    peer
}

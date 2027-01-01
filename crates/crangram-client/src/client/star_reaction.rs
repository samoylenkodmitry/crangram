//! Channel-only Star reactions. No retry or fallback to an ordinary reaction.
use std::{num::NonZeroU32, sync::Arc};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{
        enums::{self, PaidReactionPrivacy as Privacy},
        functions::{channels, help, messages},
        types,
    },
};
use cranpose_services::{fill_random, unix_time_ms};

use super::{PendingRpc, TelegramClient, messaging, sync, tracked_rpc};
use crate::{
    AuthStage, ChatId, DirtySlices, ReactionSource, StarAction, StarChannel, StarOptions,
    StarReactionState, StarReview, StarSender, StarStep,
};

#[derive(Default)]
pub(super) struct State {
    view: StarReactionState,
    preferred: Option<StarSender>,
    limit: Option<NonZeroU32>,
    channels: Option<Vec<StarChannel>>,
    checking: Option<ChatId>,
    submitted: Option<u64>,
}

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Check(ChatId),
    DefaultPrivacy,
    Config(u64),
    Identities(u64),
    Send(u64, StarSender),
    Visibility(u64, StarSender),
    Refresh,
}

fn request(c: &mut TelegramClient, method: &impl TlFunction, req: Request) {
    if !c.link.is_ready()
        || tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            method,
            PendingRpc::StarReaction(req),
        )
        .is_err()
    {
        fail(c, req, "OFFLINE");
    }
}

pub(super) fn load_privacy(c: &mut TelegramClient) {
    request(
        c,
        &messages::GetPaidReactionPrivacy,
        Request::DefaultPrivacy,
    );
}

pub(super) fn privacy(c: &mut TelegramClient, value: &Privacy) {
    use enums::InputPeer;
    c.star_reaction.preferred = match value {
        Privacy::Anonymous(_) => Some(StarSender::Anonymous),
        Privacy::Peer(p) => match &p.peer {
            InputPeer::Self_(_) => Some(StarSender::Account),
            InputPeer::User(u) if Some(u.user_id) == c.session.user_id => Some(StarSender::Account),
            InputPeer::Channel(ch) => Some(StarSender::Channel(ch.channel_id)),
            _ => None,
        },
        Privacy::Default(_) => None,
    };
}

fn broadcast(c: &TelegramClient, chat: ChatId) -> bool {
    c.active_chat == Some(chat)
        && matches!(c.auth_stage, AuthStage::Authorized)
        && matches!(chat,ChatId::Channel(id) if c.chats.get(&id).is_some_and(|channel|channel.is_broadcast&&!channel.is_megagroup))
}

pub(super) fn record(c: &mut TelegramClient, chat: ChatId, full: &types::ChannelFull) {
    if !broadcast(c, chat) || chat != ChatId::Channel(full.id) {
        return;
    }
    if full.paid_reactions_available {
        c.star_reaction.view.available = Some(chat);
    } else {
        leave(c);
    }
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

fn check(c: &mut TelegramClient, chat: ChatId) {
    let ChatId::Channel(id) = chat else { return };
    if !broadcast(c, chat)
        || c.star_reaction.checking == Some(chat)
        || c.star_reaction.view.available == Some(chat)
    {
        return;
    }
    if let Some(channel) = c.input_channel_for(id) {
        c.star_reaction.checking = Some(chat);
        request(
            c,
            &channels::GetFullChannel { channel },
            Request::Check(chat),
        );
    }
}

fn post(c: &TelegramClient, chat: ChatId, id: i32) -> Option<&crate::ChatMessage> {
    if id <= 0 || !broadcast(c, chat) || c.star_reaction.view.available != Some(chat) {
        return None;
    }
    c.messages
        .get(&chat.stable_key())?
        .iter()
        .find(|m| m.id == i64::from(id) && !m.is_service)
}

fn mine(message: &crate::ChatMessage) -> (bool, Option<NonZeroU32>) {
    message
        .reactions
        .iter()
        .find_map(|reaction| match reaction.source {
            ReactionSource::PaidStars { mine } => Some((reaction.chosen, mine)),
            _ => None,
        })
        .unwrap_or_default()
}

pub(super) fn snapshot(c: &TelegramClient) -> StarReactionState {
    let mut view = c.star_reaction.view.clone();
    if view
        .review
        .as_ref()
        .is_some_and(|r| post(c, r.chat, r.message).is_none())
    {
        view.review = None;
    }
    view
}

pub(super) fn leave(c: &mut TelegramClient) {
    let s = &mut c.star_reaction;
    s.view = StarReactionState::default();
    s.checking = None;
    s.limit = None;
    s.channels = None;
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    if c.star_reaction.submitted.is_some() {
        c.status_banner = Some("Connection lost. Check the post before sending more Stars.".into());
    }
    c.star_reaction = State::default();
    c.mark_dirty_slices(DirtySlices::REACTIONS);
}

fn current(c: &TelegramClient, id: u64) -> Option<&StarReview> {
    c.star_reaction
        .view
        .review
        .as_deref()
        .filter(|r| r.id == id)
}

fn set_step(c: &mut TelegramClient, id: u64, step: StarStep) {
    if let Some(review) = &mut c.star_reaction.view.review
        && review.id == id
    {
        Arc::make_mut(review).step = step;
        c.mark_dirty_slices(DirtySlices::REACTIONS);
    }
}

fn open(c: &mut TelegramClient, chat: ChatId, message: i64) {
    let Ok(message) = i32::try_from(message) else {
        return;
    };
    let Some(target) = post(c, chat, message) else {
        return;
    };
    if c.star_reaction.submitted.is_some() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let mut nonce = [0u8; 8];
    if fill_random(&mut nonce).is_err() {
        return;
    }
    let id = u64::from_le_bytes(nonce);
    let title = messaging::dialog_title_for(c, chat);
    let preview = target
        .text
        .trim()
        .lines()
        .next()
        .filter(|_| !target.protected && target.entities.is_empty())
        .map_or_else(
            || target.time_label.clone(),
            |line| line.chars().take(96).collect(),
        );
    let state = &mut c.star_reaction;
    state.limit = None;
    state.channels = None;
    state.view.review = Some(Arc::new(StarReview {
        id,
        chat,
        message,
        title,
        preview,
        step: StarStep::Loading,
    }));
    c.mark_dirty_slices(DirtySlices::REACTIONS);
    request(c, &help::GetAppConfig { hash: 0 }, Request::Config(id));
    request(
        c,
        &channels::GetSendAs {
            peer,
            for_paid_reactions: true,
            for_live_stories: false,
        },
        Request::Identities(id),
    );
}

fn ready(c: &mut TelegramClient, id: u64) {
    let Some(r) = current(c, id).filter(|r| matches!(r.step, StarStep::Loading)) else {
        return;
    };
    let Some(message) = post(c, r.chat, r.message) else {
        return;
    };
    let (contributed, mine) = mine(message);
    let Some(maximum) = c.star_reaction.limit else {
        return;
    };
    let Some(channels) = c.star_reaction.channels.take() else {
        return;
    };
    let mut options = StarOptions {
        maximum,
        preferred: None,
        channels,
        contributed,
        mine,
    };
    options.preferred = c
        .star_reaction
        .preferred
        .filter(|sender| options.allows(*sender));
    set_step(c, id, StarStep::Choose(options));
}

fn sender_peer(c: &TelegramClient, sender: StarSender) -> Option<Privacy> {
    let peer = match sender {
        StarSender::Anonymous => {
            return Some(Privacy::Anonymous(types::PaidReactionPrivacyAnonymous));
        }
        StarSender::Account => enums::InputPeer::Self_(types::InputPeerSelf),
        StarSender::Channel(id) => c.input_peer_for(ChatId::Channel(id))?,
    };
    Some(Privacy::Peer(types::PaidReactionPrivacyPeer { peer }))
}

// Telegram uses seconds in the high word and fresh random bits in the low word.
fn transaction_id() -> Option<i64> {
    let mut bytes = [0u8; 8];
    fill_random(&mut bytes[..4]).ok()?;
    bytes[4..].copy_from_slice(
        &u32::try_from(std::time::Duration::from_millis(unix_time_ms()).as_secs())
            .ok()?
            .to_le_bytes(),
    );
    Some(i64::from_le_bytes(bytes))
}

fn submit(c: &mut TelegramClient, id: u64, sender: StarSender, amount: Option<NonZeroU32>) {
    let Some(review) = current(c, id) else { return };
    let StarStep::Choose(options) = &review.step else {
        return;
    };
    let Some(msg) = post(c, review.chat, review.message) else {
        return;
    };
    if !options.allows(sender) || c.star_reaction.submitted.is_some() {
        return;
    }
    if mine(msg) != (options.contributed, options.mine) {
        set_step(
            c,
            id,
            StarStep::Result("Your contribution changed. Open the post again to review it.".into()),
        );
        return;
    }
    let Some(peer) = c.input_peer_for(review.chat) else {
        return;
    };
    let Some(private) = sender_peer(c, sender) else {
        return;
    };
    let msg_id = review.message;
    if let Some(amount) = amount {
        if amount.get() > options.remaining() {
            return;
        }
        let Ok(count) = i32::try_from(amount.get()) else {
            return;
        };
        let Some(random_id) = transaction_id() else {
            set_step(
                c,
                id,
                StarStep::Result("Could not prepare the reaction. No Stars were sent.".into()),
            );
            return;
        };
        c.star_reaction.submitted = Some(id);
        set_step(c, id, StarStep::Submitting);
        request(
            c,
            &messages::SendPaidReaction {
                peer,
                msg_id,
                count,
                random_id,
                private: Some(private),
            },
            Request::Send(id, sender),
        );
    } else if options.contributed {
        c.star_reaction.submitted = Some(id);
        set_step(c, id, StarStep::Submitting);
        request(
            c,
            &messages::TogglePaidReactionPrivacy {
                peer,
                msg_id,
                private,
            },
            Request::Visibility(id, sender),
        );
    }
}

pub(super) fn act(c: &mut TelegramClient, action: StarAction) {
    match action {
        StarAction::Check(chat) => check(c, chat),
        StarAction::Open(chat, message) => open(c, chat, message),
        StarAction::Close(id) if current(c, id).is_some() => {
            c.star_reaction.view.review = None;
            c.mark_dirty_slices(DirtySlices::REACTIONS);
        }
        StarAction::Close(_) => {}
        StarAction::Send(value) => submit(c, value.review, value.sender, Some(value.amount)),
        StarAction::Visibility(id, sender) => submit(c, id, sender, None),
    }
}

fn identities(c: &mut TelegramClient, id: u64, body: &[u8]) {
    if !current(c, id).is_some_and(|r| matches!(r.step, StarStep::Loading)) {
        return;
    }
    let Ok(list) = types::channels::SendAsPeers::from_bytes(body) else {
        fail(c, Request::Identities(id), "INVALID_RESPONSE");
        return;
    };
    sync::ingest_users_chats(c, &list.users, &list.chats);
    let mut channels = Vec::new();
    for entry in list.peers {
        let enums::Peer::Channel(peer) = entry.peer else {
            continue;
        };
        let channel = ChatId::Channel(peer.channel_id);
        if (entry.premium_required && !c.is_premium())
            || c.input_peer_for(channel).is_none()
            || channels
                .iter()
                .any(|item: &StarChannel| item.id == peer.channel_id)
        {
            continue;
        }
        channels.push(StarChannel {
            id: peer.channel_id,
            title: messaging::dialog_title_for(c, channel),
        });
    }
    c.star_reaction.channels = Some(channels);
    ready(c, id);
}

fn config(c: &mut TelegramClient, id: u64, body: &[u8]) {
    if !current(c, id).is_some_and(|r| matches!(r.step, StarStep::Loading)) {
        return;
    }
    if let Ok(types::help::AppConfig {
        config: enums::JsonValue::JsonObject(obj),
        ..
    }) = types::help::AppConfig::from_bytes(body)
    {
        c.star_reaction.limit =
            crate::account_limits::quota(&obj.value, "stars_paid_reaction_amount_max")
                .filter(|limit| i32::try_from(*limit).is_ok())
                .and_then(NonZeroU32::new);
    }
    if c.star_reaction.limit.is_none() {
        fail(c, Request::Config(id), "MISSING_LIMIT");
    } else {
        ready(c, id);
    }
}

fn finish(c: &mut TelegramClient, id: u64, sender: StarSender, label: &str) {
    if c.star_reaction.submitted != Some(id) {
        return;
    }
    c.star_reaction.submitted = None;
    c.star_reaction.preferred = Some(sender);
    let Some(review) = current(c, id) else { return };
    let target = c
        .input_peer_for(review.chat)
        .map(|peer| messages::GetMessagesReactions {
            peer,
            id: vec![review.message],
        });
    set_step(c, id, StarStep::Result(label.to_owned()));
    if let Some(req) = target {
        request(c, &req, Request::Refresh);
    }
}

pub(super) fn receive(c: &mut TelegramClient, req: Request, body: &[u8], now_ms: u64) {
    match req {
        Request::Check(chat) => {
            if c.star_reaction.checking == Some(chat) {
                c.star_reaction.checking = None;
                if let Ok(types::messages::ChatFull {
                    full_chat: enums::ChatFull::ChannelFull(full),
                    ..
                }) = types::messages::ChatFull::from_bytes(body)
                {
                    record(c, chat, &full);
                }
            }
        }
        Request::Config(id) => config(c, id, body),
        Request::Identities(id) => identities(c, id, body),
        Request::Visibility(id, sender) => {
            if matches!(bool::from_bytes(body), Ok(true)) {
                finish(c, id, sender, "Visibility updated.");
            } else {
                fail(c, req, "INVALID_RESPONSE");
            }
        }
        Request::DefaultPrivacy | Request::Refresh | Request::Send(..) => {
            if let Ok(updates) = enums::Updates::from_bytes(body) {
                sync::process_updates(c, updates, now_ms);
                if let Request::Send(id, sender) = req {
                    finish(c, id, sender, "Stars sent.");
                }
            } else {
                fail(c, req, "INVALID_RESPONSE");
            }
        }
    }
}

pub(super) fn fail(c: &mut TelegramClient, req: Request, error: &str) {
    let (id, text) = match req {
        Request::DefaultPrivacy | Request::Refresh => return,
        Request::Check(chat) => {
            if c.star_reaction.checking == Some(chat) {
                c.star_reaction.checking = None;
            }
            return;
        }
        Request::Identities(id) => {
            if current(c, id).is_some_and(|r| matches!(r.step, StarStep::Loading)) {
                c.star_reaction.channels = Some(Vec::new());
                ready(c, id);
            }
            return;
        }
        Request::Config(id) => (
            id,
            "Could not load the Star limit. Close and reopen to retry.",
        ),
        Request::Visibility(id, _) => (id, "Could not confirm your visibility change."),
        Request::Send(id, _) => (
            id,
            match error {
                "BALANCE_TOO_LOW" => "You need more Stars for this reaction.",
                "REACTIONS_DISABLED" | "PAID_REACTIONS_NOT_ALLOWED" => {
                    "This channel no longer accepts Star reactions."
                }
                "STARS_TOO_MUCH" | "REACTION_COUNT_INVALID" => {
                    "The Star limit changed. Review the amount again."
                }
                _ => "Could not confirm the payment. Check the post before sending again.",
            },
        ),
    };
    if c.star_reaction.submitted == Some(id) {
        c.star_reaction.submitted = None;
    }
    set_step(c, id, StarStep::Result(text.into()));
}

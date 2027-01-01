//! Slot choices come from the account. Recheck a transfer before changing its recipient.

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions::premium, types},
};

use super::{PendingRpc, TelegramClient, random_i64, tracked_rpc};
use crate::{
    BoostAction, BoostSlot, BoostStep, ChannelBoost, ChatId, model::DirtySlices, schedule_now,
    updates::peer_to_chat_id,
};

pub(super) mod giveaway;

pub(crate) struct Request {
    revision: i64,
    operation: Operation,
}

enum Operation {
    Load,
    Verify(BoostSlot),
    Apply(i32),
}

fn show(c: &mut TelegramClient, channel: ChatId, step: BoostStep) {
    c.channel_boost = Some(ChannelBoost {
        manages_giveaways: giveaway::allowed(c, channel),
        channel,
        revision: random_i64(),
        step,
    });
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn active(c: &TelegramClient, revision: i64) -> Option<&ChannelBoost> {
    let panel = c.channel_boost.as_ref()?;
    (panel.revision == revision && c.chat_info.as_ref()?.chat == panel.channel).then_some(panel)
}

fn send(c: &mut TelegramClient, rpc: &impl TlFunction, operation: Operation) {
    let Some(panel) = &c.channel_boost else {
        return;
    };
    let channel = panel.channel;
    let pending = PendingRpc::ChannelBoost(Request {
        revision: panel.revision,
        operation,
    });
    if let Err(error) = tracked_rpc(&mut c.link, &mut c.pending_rpcs, rpc, pending) {
        show(c, channel, BoostStep::Failed(error));
    }
}

fn load(c: &mut TelegramClient, channel: ChatId) {
    if !matches!(channel, ChatId::Channel(_))
        || c.chat_info.as_ref().is_none_or(|info| info.chat != channel)
    {
        return;
    }
    show(c, channel, BoostStep::Loading);
    send(c, &premium::GetMyBoosts, Operation::Load);
}

pub(super) fn dispatch(c: &mut TelegramClient, action: BoostAction) {
    match action {
        BoostAction::Giveaway(revision, action) => giveaway::dispatch(c, revision, action),
        BoostAction::Open(channel) => {
            if c.channel_boost.is_none() {
                load(c, channel);
            }
        }
        BoostAction::Select(revision, slot) => {
            let Some(panel) = active(c, revision) else {
                return;
            };
            let BoostStep::Choose(choices) = &panel.step else {
                return;
            };
            if let Some(choice) = choices.iter().find(|choice| {
                choice.slot == slot && choice.can_assign(panel.channel, schedule_now())
            }) {
                show(c, panel.channel, BoostStep::Review(choice.clone()));
            }
        }
        BoostAction::Confirm(revision) => {
            let Some(panel) = active(c, revision) else {
                return;
            };
            let BoostStep::Review(choice) = &panel.step else {
                return;
            };
            let channel = panel.channel;
            if !choice.can_assign(channel, schedule_now()) {
                show(
                    c,
                    channel,
                    BoostStep::Failed("This boost is no longer available.".into()),
                );
                return;
            }
            let check = Operation::Verify(choice.clone());
            show(c, channel, BoostStep::Applying);
            send(c, &premium::GetMyBoosts, check);
        }
        BoostAction::Refresh(revision) => {
            if let Some(panel) = active(c, revision)
                && matches!(
                    panel.step,
                    BoostStep::Choose(_)
                        | BoostStep::Applied(_)
                        | BoostStep::Review(_)
                        | BoostStep::Failed(_)
                )
            {
                load(c, panel.channel);
            }
        }
        BoostAction::Close(revision) => {
            if active(c, revision).is_some() {
                c.channel_boost = None;
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            }
        }
    }
}

fn slots(data: types::premium::MyBoosts) -> Option<Vec<BoostSlot>> {
    let mut choices = Vec::with_capacity(data.my_boosts.len());
    let now = schedule_now();
    for raw in data.my_boosts {
        if choices.iter().any(|v: &BoostSlot| v.slot == raw.slot) {
            return None;
        }
        if i64::from(raw.expires) <= now {
            continue;
        }
        let assigned = raw.peer.as_ref().map(peer_to_chat_id);
        let name = assigned.and_then(|chat| {
            data.chats.iter().find_map(|entry| match entry {
                enums::Chat::Channel(channel)
                    if chat == ChatId::Channel(channel.id) && !channel.title.trim().is_empty() =>
                {
                    Some(channel.title.clone())
                }
                _ => None,
            })
        });
        choices.push(BoostSlot {
            slot: raw.slot,
            assigned,
            name,
            expires: raw.expires,
            cooldown_until: raw.cooldown_until_date,
        });
    }
    choices.sort_by_key(|s| (s.assigned.is_some(), s.expires, s.slot));
    Some(choices)
}

pub(super) fn received(c: &mut TelegramClient, req: Request, body: &[u8]) {
    let Some(channel) = active(c, req.revision).map(|panel| panel.channel) else {
        return;
    };
    let Some(choices) = types::premium::MyBoosts::from_bytes(body)
        .ok()
        .and_then(slots)
    else {
        show(
            c,
            channel,
            BoostStep::Failed("Telegram did not confirm the boost list.".into()),
        );
        return;
    };
    match req.operation {
        Operation::Load => show(c, channel, BoostStep::Choose(choices)),
        Operation::Verify(choice) => {
            if !choices.contains(&choice) || !choice.can_assign(channel, schedule_now()) {
                show(
                    c,
                    channel,
                    BoostStep::Failed("The boost changed. Check your boosts again.".into()),
                );
                return;
            }
            let Some(peer) = c.input_peer_for(channel) else {
                show(
                    c,
                    channel,
                    BoostStep::Failed("Reopen the chat to update its details.".into()),
                );
                return;
            };
            let rpc = premium::ApplyBoost {
                slots: Some(vec![choice.slot]),
                peer,
            };
            send(c, &rpc, Operation::Apply(choice.slot));
        }
        Operation::Apply(slot) => {
            let outcome = choices.into_iter().find(|s| s.slot == slot && s.assigned == Some(channel)).map_or_else(
                || BoostStep::Failed("Telegram did not confirm this assignment. Check your boosts before retrying.".into()),
                BoostStep::Applied,
            );
            show(c, channel, outcome);
        }
    }
}

pub(super) fn on_disconnect(c: &mut TelegramClient) {
    if let Some(panel) = &c.channel_boost
        && matches!(
            panel.step,
            BoostStep::Loading
                | BoostStep::Applying
                | BoostStep::Giveaway(crate::GiveawayStep::Starting | crate::GiveawayStep::Loading)
        )
    {
        show(
            c,
            panel.channel,
            BoostStep::Failed("Connection lost. Check the channel before retrying.".into()),
        );
    }
}

pub(super) fn failed(c: &mut TelegramClient, req: Request, error: String) {
    if let Some(panel) = active(c, req.revision) {
        show(c, panel.channel, BoostStep::Failed(error));
    }
}

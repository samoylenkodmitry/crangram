//! The settings dialog owns a single picker. A new selection invalidates its earlier reads.
use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{
    ChatId, DirtySlices, EditableChatKind,
    discussion_link::{
        DiscussionChange as Change, DiscussionPanel as Panel, DiscussionPeerSummary as Peer,
        DiscussionReview as Review, DiscussionSettingAction as Action, DiscussionSettings,
    },
};

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Groups,
    Inspect(i64),
    Upgrade(i64),
    Reveal(i64),
    Apply { peer: i64, change: Change },
}

impl Step {
    fn read_only(self) -> bool {
        matches!(self, Self::Groups | Self::Inspect(_))
    }
}

pub(super) fn cancel_reads(c: &mut TelegramClient) {
    c.pending_rpcs.retain(|_, rpc| match rpc {
        PendingRpc::DiscussionLink { step, .. } => !step.read_only(),
        PendingRpc::GetChatSettings { .. } => false,
        _ => true,
    });
}

fn can_link_group(group: &types::Channel) -> bool {
    group.megagroup
        && !group.broadcast
        && !group.left
        && !group.min
        && group.access_hash.is_some_and(|hash| hash != 0)
        && (group.creator
            || group
                .admin_rights
                .as_ref()
                .is_some_and(|rights| rights.pin_messages))
}

fn peer(c: &TelegramClient, id: i64) -> Peer {
    let rec = c.chats.get(&id);
    Peer {
        chat: ChatId::Channel(id),
        title: rec.map_or_else(|| format!("Chat {id}"), |r| r.title.clone()),
        username: rec.and_then(|r| r.username.clone()),
    }
}

pub(super) fn settings(
    c: &TelegramClient,
    chats: &[enums::Chat],
    full: &types::ChannelFull,
) -> Option<DiscussionSettings> {
    let current = c.chats.get(&full.id)?;
    let linked = full.linked_chat_id.filter(|&id| id > 0 && id != full.id);
    let permitted = if current.is_broadcast && !current.is_megagroup {
        current.can_change_info
    } else {
        linked.is_some() && chats.iter().any(|chat|
            matches!(chat, enums::Chat::Channel(ch) if ch.id == full.id && can_link_group(ch)))
    };
    permitted.then(|| DiscussionSettings {
        linked: linked.map(|id| peer(c, id)),
        panel: Panel::Closed,
    })
}

fn show(c: &mut TelegramClient, panel: Panel) {
    if let Some(link) = c.chat_settings.discussion.as_mut() {
        c.chat_settings.busy = panel == Panel::Saving;
        link.panel = panel;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn request(c: &mut TelegramClient, chat: ChatId, step: Step, rpc: &impl TlFunction) {
    let result = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        rpc,
        PendingRpc::DiscussionLink { chat, step },
    );
    match result {
        Ok(_) if step.read_only() => show(c, Panel::Loading),
        Ok(_) => show(c, Panel::Saving),
        Err(_) => fail(c, chat, step, "Reconnect and try again."),
    }
}

fn channel(c: &TelegramClient, id: i64) -> Option<enums::InputChannel> {
    c.chats.get(&id).filter(|r| r.is_channel)?;
    c.input_channel_for(id)
}

pub(in crate::client) fn dispatch(c: &mut TelegramClient, chat: ChatId, action: Action) {
    let state = &c.chat_settings;
    let ChatId::Channel(id) = chat else { return };
    if state.chat != Some(chat) || !state.loaded || state.busy {
        return;
    }
    let Some(link) = &state.discussion else {
        return;
    };
    if action == Action::Cancel {
        cancel_reads(c);
        show(c, Panel::Closed);
        return;
    }
    if !c.link.is_ready() {
        show(
            c,
            Panel::Failed("Reconnect to manage the discussion.".into()),
        );
        return;
    }
    if super::has_pending_mutations(&c.pending_rpcs, chat) {
        return;
    }
    if state.kind == EditableChatKind::Channel
        && !c
            .chats
            .get(&id)
            .is_some_and(|r| r.is_broadcast && !r.is_megagroup && r.can_change_info)
    {
        show(
            c,
            Panel::Failed("You need permission to change this channel.".into()),
        );
        return;
    }
    match action {
        Action::Open if matches!(link.panel, Panel::Closed | Panel::Failed(_)) => {
            if let Some(other) = &link.linked {
                show(
                    c,
                    Panel::Review(Review {
                        peer: other.clone(),
                        change: Change::Unlink,
                    }),
                );
            } else if state.kind == EditableChatKind::Channel {
                request(
                    c,
                    chat,
                    Step::Groups,
                    &functions::channels::GetGroupsForDiscussion,
                );
            }
        }
        Action::Choose(target) => {
            let Panel::Groups(options) = &link.panel else {
                return;
            };
            let Some(candidate) = options.iter().find(|p| p.chat == target) else {
                return;
            };
            match target {
                ChatId::Group(_) => show(
                    c,
                    Panel::Review(Review {
                        peer: candidate.clone(),
                        change: Change::Upgrade,
                    }),
                ),
                ChatId::Channel(group) => inspect(c, chat, group),
                _ => {}
            }
        }
        Action::Confirm(review) if matches!(&link.panel, Panel::Review(actual) if *actual == review) => {
            match (review.peer.chat, review.change) {
                (ChatId::Group(group), Change::Upgrade) => request(
                    c,
                    chat,
                    Step::Upgrade(group),
                    &functions::messages::MigrateChat { chat_id: group },
                ),
                (ChatId::Channel(group), Change::RevealHistoryAndLink) => {
                    if let Some(channel) = channel(c, group) {
                        request(
                            c,
                            chat,
                            Step::Reveal(group),
                            &functions::channels::TogglePreHistoryHidden {
                                channel,
                                enabled: false,
                            },
                        );
                    } else {
                        show(
                            c,
                            Panel::Failed("The group is no longer accessible.".into()),
                        );
                    }
                }
                (ChatId::Channel(other), change @ (Change::Link | Change::Unlink)) => {
                    apply(c, chat, other, change);
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn inspect(c: &mut TelegramClient, chat: ChatId, group: i64) {
    if let Some(channel) = channel(c, group) {
        request(
            c,
            chat,
            Step::Inspect(group),
            &functions::channels::GetFullChannel { channel },
        );
    } else {
        show(
            c,
            Panel::Failed("Telegram did not return an accessible group.".into()),
        );
    }
}

fn apply(c: &mut TelegramClient, chat: ChatId, other: i64, change: Change) {
    let ChatId::Channel(id) = chat else { return };
    let step = Step::Apply {
        peer: other,
        change,
    };
    let Some(current) = channel(c, id) else {
        fail(c, chat, step, "The chat is no longer accessible.");
        return;
    };
    let empty = enums::InputChannel::Empty(types::InputChannelEmpty);
    let (broadcast, group) = if change != Change::Unlink {
        let Some(group) = channel(c, other) else {
            fail(c, chat, step, "The group is no longer accessible.");
            return;
        };
        (current, group)
    } else if c.chat_settings.kind == EditableChatKind::Supergroup {
        (empty, current)
    } else {
        (current, empty)
    };
    request(
        c,
        chat,
        step,
        &functions::channels::SetDiscussionGroup { broadcast, group },
    );
}

fn groups(c: &mut TelegramClient, body: &[u8]) -> Option<Panel> {
    let chats = match enums::messages::Chats::from_bytes(body).ok()? {
        enums::messages::Chats::Chats(chats) => chats.chats,
        enums::messages::Chats::Slice(chats) => chats.chats,
    };
    sync::ingest_users_chats(c, &[], &chats);
    let options = chats
        .into_iter()
        .filter_map(|item| match item {
            enums::Chat::Channel(group) if can_link_group(&group) && !group.has_link => {
                Some(Peer {
                    chat: ChatId::Channel(group.id),
                    title: group.title,
                    username: group.username,
                })
            }
            enums::Chat::Chat(group)
                if group.creator
                    && !group.left
                    && !group.deactivated
                    && group.migrated_to.is_none() =>
            {
                Some(Peer {
                    chat: ChatId::Group(group.id),
                    title: group.title,
                    username: None,
                })
            }
            _ => None,
        })
        .collect();
    Some(Panel::Groups(options))
}

fn review(c: &mut TelegramClient, group: i64, body: &[u8]) -> Option<Panel> {
    let reply = types::messages::ChatFull::from_bytes(body).ok()?;
    let enums::ChatFull::ChannelFull(full) = reply.full_chat else {
        return None;
    };
    if full.id != group {
        return None;
    }
    let selected = reply.chats.iter().find_map(|item| match item {
        enums::Chat::Channel(ch) if ch.id == group => Some(ch),
        _ => None,
    })?;
    if !can_link_group(selected) || selected.has_link || full.linked_chat_id.is_some() {
        return Some(Panel::Failed(
            "This group is no longer available for discussion.".into(),
        ));
    }
    sync::ingest_users_chats(c, &reply.users, &reply.chats);
    Some(Panel::Review(Review {
        peer: peer(c, group),
        change: if full.hidden_prehistory {
            Change::RevealHistoryAndLink
        } else {
            Change::Link
        },
    }))
}

fn migrated_group(body: &[u8], basic: i64) -> Option<i64> {
    let chats = match enums::Updates::from_bytes(body).ok()? {
        enums::Updates::Updates(updates) => updates.chats,
        enums::Updates::Combined(updates) => updates.chats,
        _ => return None,
    };
    let migrated = chats.iter().find_map(|item| match item {
        enums::Chat::Chat(old) if old.id == basic => old.migrated_to.as_ref(),
        _ => None,
    });
    let mut matches = chats.iter().filter_map(|item| match item {
        enums::Chat::Channel(ch) if can_link_group(ch) && !ch.has_link => Some(ch.id),
        _ => None,
    });
    if let Some(enums::InputChannel::InputChannel(target)) = migrated {
        return matches.find(|&id| id == target.channel_id);
    }
    let id = matches.next()?;
    matches.next().is_none().then_some(id)
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    chat: ChatId,
    step: Step,
    body: &[u8],
    now: u64,
) {
    let open = c.chat_settings.chat == Some(chat) && c.chat_settings.discussion.is_some();
    if let Step::Apply { peer, change } = step {
        if matches!(bool::from_bytes(body), Ok(true)) {
            reflect(c, chat, peer, change);
        } else {
            fail(
                c,
                chat,
                step,
                "Telegram did not confirm the discussion change.",
            );
        }
        return;
    }
    if !open {
        return;
    }
    match step {
        Step::Groups | Step::Inspect(_) => {
            let panel = if let Step::Inspect(group) = step {
                review(c, group, body)
            } else {
                groups(c, body)
            };
            show(
                c,
                panel.unwrap_or_else(|| {
                    Panel::Failed("Telegram returned an unexpected group. Try again.".into())
                }),
            );
        }
        Step::Upgrade(basic) => {
            if let Some(group) = migrated_group(body, basic) {
                sync::handle_updates_bytes(c, body, now);
                inspect(c, chat, group);
            } else {
                fail(
                    c,
                    chat,
                    step,
                    "Check the group before trying the upgrade again.",
                );
            }
        }
        Step::Reveal(group) => {
            if enums::Updates::from_bytes(body).is_ok() {
                sync::handle_updates_bytes(c, body, now);
                apply(c, chat, group, Change::RevealHistoryAndLink);
            } else {
                fail(
                    c,
                    chat,
                    step,
                    "Check the history setting before linking this group.",
                );
            }
        }
        Step::Apply { .. } => {}
    }
}

fn reflect(c: &mut TelegramClient, chat: ChatId, other: i64, change: Change) {
    let ChatId::Channel(id) = chat else { return };
    let linked = change != Change::Unlink;
    let (broadcast, group) = if c.chats.get(&id).is_some_and(|r| r.is_megagroup) {
        (other, id)
    } else {
        (id, other)
    };
    for peer in [broadcast, group] {
        if let Some(rec) = c.chats.get_mut(&peer) {
            rec.has_discussion = linked;
        }
    }
    let affected = |target| target == chat || target == ChatId::Channel(other);
    // Older profile responses must not undo a confirmed edit.
    c.pending_rpcs.retain(
        |_, rpc| !matches!(rpc, PendingRpc::GetFullChannelInfo {chat: target} if affected(*target)),
    );
    if let Some(target) = c
        .chat_info
        .as_ref()
        .map(|info| info.chat)
        .filter(|&target| affected(target))
    {
        let opposite = if target == chat { other } else { id };
        let title = linked.then(|| peer(c, opposite).title);
        if let Some(info) = c.chat_info.as_mut() {
            info.loading = false;
            info.linked_chat_id = linked.then_some(ChatId::Channel(opposite));
            info.linked_chat_title = title;
        }
    }
    if let Some(current) = c.chat_settings.chat.filter(|&target| affected(target)) {
        let other_peer = linked.then(|| peer(c, if current == chat { other } else { id }));
        let state = &mut c.chat_settings;
        state.busy = false;
        state.error = None;
        state.status_message = Some(
            if linked {
                "Discussion group linked"
            } else {
                "Discussion unlinked"
            }
            .into(),
        );
        if !linked && state.kind == EditableChatKind::Supergroup {
            state.discussion = None;
        } else if let Some(link) = state.discussion.as_mut() {
            link.linked = other_peer;
            link.panel = Panel::Closed;
        }
    }
    if !linked
        && c.discussion.as_ref().is_some_and(|s| {
            s.view.target.channel_id == broadcast
                && s.view.target.post_id.is_none()
                && s.view.group_chat == Some(ChatId::Channel(group))
        })
    {
        super::super::discussion::close(c);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO.union(DirtySlices::MESSAGES));
}

fn fail(c: &mut TelegramClient, chat: ChatId, step: Step, reason: &str) {
    if c.chat_settings.chat == Some(chat) {
        let message = if matches!(
            step,
            Step::Apply {
                change: Change::RevealHistoryAndLink,
                ..
            }
        ) {
            format!("History is now visible to new members. {reason}")
        } else {
            reason.to_owned()
        };
        show(c, Panel::Failed(message));
    }
}

pub(in crate::client) fn on_error(
    c: &mut TelegramClient,
    chat: ChatId,
    step: Step,
    error: &RpcErrorInfo,
) {
    let reason = match error.message.as_str() {
        "CHAT_ADMIN_REQUIRED" | "CHAT_WRITE_FORBIDDEN" => {
            "Check your administrator rights in both chats."
        }
        "MEGAGROUP_PREHISTORY_HIDDEN" => {
            "The group history is hidden. Select the group again to review this setting."
        }
        "LINK_NOT_MODIFIED" => "The discussion has changed. Reopen settings to refresh it.",
        "BROADCAST_ID_INVALID" | "CHANNEL_INVALID" | "MEGAGROUP_ID_INVALID" => {
            "This channel or group is unavailable."
        }
        _ => "Telegram could not complete this request. Try again.",
    };
    fail(c, chat, step, reason);
}

//! Member search is independent of the chat info sheet and the message results.
use std::{collections::HashSet, num::NonZeroI32, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, chat_info, sync, tracked_rpc};
use crate::{ChatId, DirtySlices, MemberDirectory, SearchMember, SearchPhase};

const PAGE_SIZE: i32 = 50;

pub(super) fn close(c: &mut TelegramClient) {
    c.pending_rpcs
        .retain(|_, p| !matches!(p, PendingRpc::SearchMembers { .. }));
    if c.member_directory.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    First,
    Next,
}

pub(super) fn search(c: &mut TelegramClient, chat: ChatId, text: &str, request: Page) {
    if c.active_chat != Some(chat) || !matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
        return;
    }
    if c.member_directory
        .as_ref()
        .is_some_and(|p| p.chat == chat && p.restricted)
    {
        return;
    }
    // Basic groups return the complete list in a single request.
    let query = if matches!(chat, ChatId::Group(_)) {
        ""
    } else {
        text.trim().trim_start_matches('@')
    };
    if matches!(chat, ChatId::Channel(_)) && query.is_empty() {
        if request == Page::First {
            close(c);
        }
        return;
    }
    let current = c
        .member_directory
        .as_ref()
        .filter(|page| page.chat == chat && page.query == query);
    let offset = if request == Page::Next {
        let Some(next) = current
            .filter(|page| page.phase != SearchPhase::Loading)
            .and_then(|page| page.next)
        else {
            return;
        };
        Some(next)
    } else {
        if current
            .is_some_and(|page| matches!(page.phase, SearchPhase::Ready | SearchPhase::Loading))
        {
            return;
        }
        close(c);
        c.member_directory = Some(MemberDirectory {
            chat,
            query: query.into(),
            phase: SearchPhase::Loading,
            next: None,
            restricted: false,
            members: Arc::default(),
        });
        None
    };
    let pending = PendingRpc::SearchMembers { chat };
    let phase = if !c.link.is_ready() {
        SearchPhase::Offline
    } else {
        let sent = match chat {
            ChatId::Group(chat_id) => tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &functions::messages::GetFullChat { chat_id },
                pending,
            )
            .is_ok(),
            ChatId::Channel(channel_id) => {
                let access_hash = c.access_hash_for(chat);
                let request = functions::channels::GetParticipants {
                    channel: enums::InputChannel::InputChannel(types::InputChannel {
                        channel_id,
                        access_hash,
                    }),
                    filter: enums::ChannelParticipantsFilter::ChannelParticipantsSearch(
                        types::ChannelParticipantsSearch { q: query.into() },
                    ),
                    offset: offset.map_or(0, NonZeroI32::get),
                    limit: PAGE_SIZE,
                    hash: 0,
                };
                access_hash != 0
                    && tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, pending).is_ok()
            }
            _ => false,
        };
        if sent {
            SearchPhase::Loading
        } else {
            SearchPhase::Failed
        }
    };
    if let Some(page) = &mut c.member_directory {
        page.phase = phase;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn restricted(c: &mut TelegramClient, chat: ChatId) {
    if let Some(page) = c.member_directory.as_mut().filter(|p| p.chat == chat) {
        page.restricted = true;
        page.phase = SearchPhase::Ready;
        page.next = None;
        page.members = Arc::default();
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn failed(c: &mut TelegramClient, chat: ChatId) {
    if let Some(page) = c.member_directory.as_mut().filter(|page| page.chat == chat) {
        page.phase = SearchPhase::Failed;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn receive(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    if c.active_chat != Some(chat)
        || !c
            .member_directory
            .as_ref()
            .is_some_and(|page| page.chat == chat)
    {
        return;
    }
    let Some((ids, next)) = decode(c, chat, body) else {
        failed(c, chat);
        return;
    };
    let Some(page) = &mut c.member_directory else {
        return;
    };
    let members = Arc::make_mut(&mut page.members);
    let previous = members.len();
    let mut seen: HashSet<_> = members.iter().map(|m| m.user_id).collect();
    for id in ids {
        if let Some(user) = c.users.get(&id)
            && seen.insert(id)
        {
            members.push(SearchMember {
                user_id: id,
                name: user.display_name(),
                username: user.username.clone(),
            });
        }
    }
    // Stop when the server repeats a page, even if its count has changed.
    page.next = next.filter(|_| members.len() > previous);
    page.phase = SearchPhase::Ready;
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn decode(
    c: &mut TelegramClient,
    chat: ChatId,
    body: &[u8],
) -> Option<(Vec<i64>, Option<NonZeroI32>)> {
    match chat {
        ChatId::Group(id) => {
            let response = types::messages::ChatFull::from_bytes(body).ok()?;
            let enums::ChatFull::ChatFull(full) = response.full_chat else {
                return None;
            };
            let enums::ChatParticipants::ChatParticipants(list) = full.participants else {
                restricted(c, chat);
                return Some((Vec::new(), None));
            };
            if full.id != id || list.chat_id != id {
                return None;
            }
            sync::ingest_users_chats(c, &response.users, &response.chats);
            Some((
                list.participants
                    .iter()
                    .map(|p| chat_info::group_participant(p).0)
                    .collect(),
                None,
            ))
        }
        ChatId::Channel(_) => {
            let enums::channels::ChannelParticipants::ChannelParticipants(response) =
                enums::channels::ChannelParticipants::from_bytes(body).ok()?
            else {
                return None;
            };
            sync::ingest_users_chats(c, &response.users, &response.chats);
            let offset = c.member_directory.as_ref()?.next.map_or(0, NonZeroI32::get);
            let count = i32::try_from(response.participants.len()).ok()?;
            let next = NonZeroI32::new(offset.checked_add(count)?)
                .filter(|n| count > 0 && n.get() < response.count);
            let ids = response
                .participants
                .iter()
                .filter_map(|part| chat_info::channel_participant(part).map(|(id, _)| id))
                .collect();
            Some((ids, next))
        }
        _ => None,
    }
}

// Active chat participant loading and candidate resolution for `@` peer-backed mentions.

use std::collections::HashSet;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, sync};
use crate::{ChatId, DirtySlices, MentionCandidate};

const MAX_CACHED_PARTICIPANTS: usize = 256;
const PARTICIPANTS_LIMIT: i32 = 40;

pub(crate) fn handle_load_mention_candidates(c: &mut TelegramClient, chat: ChatId, query: String) {
    if !c.link.is_ready() || !matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
        return;
    }
    let normalized = query.trim().trim_start_matches('@').to_lowercase();
    let dedup_key = (chat.stable_key(), normalized.clone());
    if !c.mention_queries_loaded.insert(dedup_key) {
        return;
    }
    match chat {
        ChatId::Group(chat_id) => {
            let req = functions::messages::GetFullChat { chat_id };
            c.send_rpc_tracked(&req, PendingRpc::LoadMentionCandidates { chat });
        }
        ChatId::Channel(channel_id) => {
            let Some(access_hash) = c
                .chats
                .get(&channel_id)
                .map(|r| r.access_hash)
                .filter(|&h| h != 0)
            else {
                return;
            };
            let filter = if normalized.is_empty() {
                enums::ChannelParticipantsFilter::ChannelParticipantsRecent(
                    types::ChannelParticipantsRecent,
                )
            } else {
                enums::ChannelParticipantsFilter::ChannelParticipantsSearch(
                    types::ChannelParticipantsSearch { q: normalized },
                )
            };
            let req = functions::channels::GetParticipants {
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id,
                    access_hash,
                }),
                filter,
                offset: 0,
                limit: PARTICIPANTS_LIMIT,
                hash: 0,
            };
            c.send_rpc_tracked(&req, PendingRpc::LoadMentionCandidates { chat });
        }
        ChatId::User(_) | ChatId::Secret(_) => {}
    }
}

pub(crate) fn on_participants_loaded(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let mut ids = Vec::new();
    match chat {
        ChatId::Group(_) => {
            let Ok(resp) = types::messages::ChatFull::from_bytes(body) else {
                return;
            };
            sync::ingest_users_chats(c, &resp.users, &resp.chats);
            if let enums::ChatFull::ChatFull(full) = resp.full_chat
                && let enums::ChatParticipants::ChatParticipants(p) = full.participants
            {
                for part in p.participants {
                    let uid = match part {
                        enums::ChatParticipant::ChatParticipant(u) => u.user_id,
                        enums::ChatParticipant::Creator(u) => u.user_id,
                        enums::ChatParticipant::Admin(u) => u.user_id,
                    };
                    ids.push(uid);
                }
            }
        }
        ChatId::Channel(_) => {
            let Ok(enums::channels::ChannelParticipants::ChannelParticipants(resp)) =
                enums::channels::ChannelParticipants::from_bytes(body)
            else {
                return;
            };
            sync::ingest_users_chats(c, &resp.users, &resp.chats);
            for user in &resp.users {
                if let enums::User::User(u) = user
                    && !u.deleted
                {
                    ids.push(u.id);
                }
            }
        }
        ChatId::User(_) | ChatId::Secret(_) => return,
    }
    record_participants(c, chat, &ids);
}

pub(crate) fn record_participants(c: &mut TelegramClient, chat: ChatId, user_ids: &[i64]) {
    if user_ids.is_empty() {
        return;
    }
    let key = chat.stable_key();
    let entry = c.chat_participants.entry(key).or_default();
    let mut changed = false;
    for &uid in user_ids {
        if uid > 0 && !entry.contains(&uid) && entry.len() < MAX_CACHED_PARTICIPANTS {
            entry.push(uid);
            changed = true;
        }
    }
    if changed && c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn active_chat_candidates(c: &TelegramClient) -> Vec<MentionCandidate> {
    let Some(chat) = c.active_chat else {
        return Vec::new();
    };
    let key = chat.stable_key();
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    let push_user = |uid: i64, seen: &mut HashSet<i64>, out: &mut Vec<MentionCandidate>| {
        if uid <= 0 || !seen.insert(uid) {
            return;
        }
        let Some(rec) = c.users.get(&uid) else {
            return;
        };
        if !rec.is_self && rec.access_hash == 0 {
            return;
        }
        out.push(MentionCandidate {
            user_id: uid,
            username: rec.username.clone().filter(|u| !u.is_empty()),
            display_name: rec.display_name(),
            in_active_chat: true,
        });
    };

    if let Some(participants) = c.chat_participants.get(&key) {
        for &uid in participants {
            push_user(uid, &mut seen, &mut out);
        }
    }
    if let Some(messages) = c.messages.get(&key) {
        for msg in messages.iter().rev() {
            if let Some(ChatId::User(uid)) = msg.sender_id {
                push_user(uid, &mut seen, &mut out);
            }
        }
    }
    if let Some(discussion) = &c.discussion {
        for msg in discussion.view.messages.iter().rev() {
            if let Some(ChatId::User(uid)) = msg.sender_id {
                push_user(uid, &mut seen, &mut out);
            }
        }
    }
    if let ChatId::User(uid) = chat {
        push_user(uid, &mut seen, &mut out);
    }
    out
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.chat_participants.clear();
    c.mention_queries_loaded.clear();
}

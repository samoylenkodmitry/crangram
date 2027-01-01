//! Fullscreen offers have a player lifetime, independent of cached channel history.
use std::{collections::HashSet, sync::Arc, time::Duration};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::messages},
};

use super::{Card, Key, PendingRpc, TelegramClient, card, eligible, tracked_rpc};
use crate::{AuthStage, ChatId, DirtySlices, MessageAttachment, VideoOffer, VideoSchedule};

pub(super) struct Session {
    chat: ChatId,
    schedule: Option<Arc<VideoSchedule>>,
    pub(super) viewed: HashSet<Key>,
}

pub(in crate::client) fn active(c: &TelegramClient) -> Option<Arc<VideoSchedule>> {
    let session = c.sponsored.video.as_ref()?;
    (c.active_chat == Some(session.chat) && eligible(c, session.chat))
        .then(|| session.schedule.clone())
        .flatten()
}

pub(super) fn displayed<'a>(c: &'a TelegramClient, key: &Key) -> Option<&'a Arc<Card>> {
    let session = c.sponsored.video.as_ref()?;
    if c.active_chat != Some(key.chat) || key.chat != session.chat || !eligible(c, key.chat) {
        return None;
    }
    session
        .schedule
        .as_ref()?
        .offers
        .iter()
        .find(|item| item.card.key == *key)
        .map(|item| &item.card)
}

pub(in crate::client) fn playback(c: &mut TelegramClient, source: Option<(ChatId, i64)>) {
    if c.sponsored
        .video
        .as_ref()
        .is_some_and(|s| source.is_some_and(|(chat, _)| chat == s.chat))
    {
        return;
    }
    if c.sponsored.video.take().is_some() {
        c.pending_rpcs
            .retain(|_, p| !matches!(p, PendingRpc::SponsoredVideo(_)));
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
    let Some((chat @ ChatId::Channel(_), id)) = source else {
        return;
    };
    let Ok(msg_id) = i32::try_from(id) else {
        return;
    };
    if msg_id <= 0
        || c.active_chat != Some(chat)
        || !eligible(c, chat)
        || !matches!(c.auth_stage, AuthStage::Authorized)
        || !c.app_lock.admits_content()
        || !c.messages.get(&chat.stable_key()).is_some_and(|messages| {
            messages.iter().any(|m| {
                m.id == id
                    && matches!(
                        m.attachment,
                        Some(MessageAttachment::Video {
                            is_gif: false,
                            is_round: false,
                            ..
                        })
                    )
            })
        })
    {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let request = messages::GetSponsoredMessages {
        peer,
        msg_id: Some(msg_id),
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::SponsoredVideo(chat),
    )
    .is_ok()
    {
        c.sponsored.video = Some(Session {
            chat,
            schedule: None,
            viewed: HashSet::new(),
        });
    }
}

fn seconds(n: Option<i32>) -> Option<Duration> {
    u64::try_from(n?).ok().map(Duration::from_secs)
}

pub(in crate::client) fn receive(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    use enums::messages::SponsoredMessages;
    if c.active_chat != Some(chat) || !eligible(c, chat) {
        return;
    }
    let Some(session) = c.sponsored.video.as_mut().filter(|s| s.chat == chat) else {
        return;
    };
    let Ok(SponsoredMessages::SponsoredMessages(batch)) = SponsoredMessages::from_bytes(body)
    else {
        return;
    };
    let (Some(start), Some(between)) = (seconds(batch.start_delay), seconds(batch.between_delay))
    else {
        return;
    };
    let mut keys = HashSet::new();
    let offers: Vec<_> = batch
        .messages
        .into_iter()
        .filter_map(|item| {
            let minimum = seconds(item.min_display_duration)?;
            let maximum = seconds(item.max_display_duration)?;
            if minimum > maximum || maximum.is_zero() || item.media.is_some() {
                return None;
            }
            let card = card(chat, item)?;
            keys.insert(card.key.clone()).then_some(VideoOffer {
                card,
                minimum,
                maximum,
            })
        })
        .collect();
    if !offers.is_empty() {
        session.schedule = Some(Arc::new(VideoSchedule {
            chat,
            start,
            between,
            offers,
        }));
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

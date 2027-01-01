//! Conversation offers use opaque IDs and never enter the message database.
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroUsize,
    sync::Arc,
    time::Duration,
};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::messages, types},
};

use super::{PendingRpc, TelegramClient, global_search::promotions, reporting, tracked_rpc};
use crate::{
    AuthStage, ChatId, DirtySlices, ReportFlow, ReportOption, ReportStep, ReportTarget,
    SponsoredAction as Action, SponsoredCard as Card, SponsoredHistory, SponsoredKey as Key,
    updates,
};

// https://core.telegram.org/api/sponsored-messages#getting-sponsored-messages
const CACHE: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(super) struct Offers {
    history: HashMap<ChatId, Batch>,
    video: Option<video::Session>,
}
pub(super) mod video;
struct Batch {
    received: Duration,
    cards: Arc<[Arc<Card>]>,
    spacing: Option<Spacing>,
    viewed: HashSet<Key>,
}

#[derive(Clone, Copy)]
struct Spacing {
    first: NonZeroUsize,
    between: NonZeroUsize,
}

impl Spacing {
    fn from_server(chat: ChatId, first: Option<i32>, between: Option<i32>) -> Option<Self> {
        if !matches!(chat, ChatId::Channel(_)) {
            return None;
        }
        let positive = |n| usize::try_from(n).ok().and_then(NonZeroUsize::new);
        let between = positive(between?)?;
        Some(Self {
            first: first.and_then(positive).unwrap_or(between),
            between,
        })
    }
}

fn now() -> Duration {
    Duration::from_nanos(cranpose_services::monotonic_nanos())
}

fn eligible(c: &TelegramClient, chat: ChatId) -> bool {
    match chat {
        ChatId::User(id) => {
            c.users.get(&id).is_some_and(|u| u.is_bot) && c.session.user_id != Some(id)
        }
        ChatId::Channel(id) => c
            .chats
            .get(&id)
            .is_some_and(|p| p.is_broadcast && !p.is_megagroup),
        _ => false,
    }
}

fn current(c: &TelegramClient) -> Option<&Batch> {
    let chat = c.active_chat?;
    if !eligible(c, chat) || c.active_topic.is_some() {
        return None;
    }
    c.sponsored.history.get(&chat)
}

pub(super) fn active(c: &TelegramClient) -> Option<&Arc<Card>> {
    let batch = current(c)?;
    batch.cards.first().filter(|_| batch.spacing.is_none())
}

pub(super) fn history(c: &TelegramClient) -> Option<SponsoredHistory> {
    let batch = current(c).filter(|b| !b.cards.is_empty())?;
    let spacing = batch.spacing?;
    Some(SponsoredHistory {
        first_after_posts: spacing.first,
        posts_between: spacing.between,
        cards: Arc::clone(&batch.cards),
    })
}

fn displayed<'a>(c: &'a TelegramClient, key: &Key) -> Option<&'a Arc<Card>> {
    let batch = current(c)?;
    if batch.spacing.is_some() {
        batch.cards.iter().find(|card| card.key == *key)
    } else {
        batch.cards.first().filter(|card| card.key == *key)
    }
}

pub(super) fn leave(c: &mut TelegramClient) {
    video::playback(c, None);
    if matches!(
        c.report_flow.as_ref().map(|r| &r.target),
        Some(ReportTarget::Sponsored(_))
    ) {
        reporting::close(c);
    }
}

pub(super) fn on_open(c: &mut TelegramClient, chat: Option<ChatId>) {
    let Some(chat) = chat else {
        return;
    };
    if !matches!(c.auth_stage, AuthStage::Authorized) || !eligible(c, chat) {
        return;
    }
    let time = now();
    c.sponsored
        .history
        .retain(|_, batch| time.saturating_sub(batch.received) < CACHE);
    if c.sponsored.history.contains_key(&chat)
        || c.pending_rpcs
            .values()
            .any(|p| matches!(p,PendingRpc::SponsoredList(id) if *id==chat))
    {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let request = messages::GetSponsoredMessages { peer, msg_id: None };
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::SponsoredList(chat),
    );
}

fn avatar(photo: &enums::Photo) -> Option<crate::SharedBytes> {
    let enums::Photo::Photo(p) = photo else {
        return None;
    };
    updates::inline_photo_preview(&p.sizes)
}

fn card(chat: ChatId, s: types::SponsoredMessage) -> Option<Arc<Card>> {
    if s.random_id.is_empty() || s.message.trim().is_empty() {
        return None;
    }
    let preview = match s.media.as_ref() {
        Some(enums::MessageMedia::Photo(p)) => p.photo.as_ref().and_then(avatar),
        Some(enums::MessageMedia::Document(d)) => d.document.as_ref().and_then(|doc| {
            let enums::Document::Document(file) = doc else {
                return None;
            };
            updates::inline_photo_preview(file.thumbs.as_deref()?)
        }),
        _ => None,
    };
    Some(Arc::new(Card {
        key: Key {
            chat,
            random_id: s.random_id.into(),
        },
        recommended: s.recommended,
        can_report: s.can_report,
        title: s.title,
        entities: updates::parse_entities(&s.message, s.entities.as_deref().unwrap_or_default()),
        text: s.message,
        url: s.url,
        button: s.button_text,
        sponsor: s.sponsor_info.filter(|v| !v.trim().is_empty()),
        additional: s.additional_info.filter(|v| !v.trim().is_empty()),
        avatar: s.photo.as_ref().and_then(avatar),
        preview,
    }))
}

pub(super) fn receive(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    use enums::messages::SponsoredMessages;
    if !eligible(c, chat) {
        return;
    }
    let (cards, spacing) = match SponsoredMessages::from_bytes(body) {
        Ok(SponsoredMessages::SponsoredMessages(batch)) => {
            let spacing = Spacing::from_server(chat, batch.first_after_posts, batch.posts_between);
            let mut keys = HashSet::new();
            let cards = batch
                .messages
                .into_iter()
                .filter_map(|item| card(chat, item))
                .filter(|card| keys.insert(card.key.clone()))
                .collect();
            (cards, spacing)
        }
        Ok(SponsoredMessages::Empty(_)) => (Arc::from([]), None),
        Err(_) => return,
    };
    c.sponsored.history.insert(
        chat,
        Batch {
            received: now(),
            cards,
            spacing,
            viewed: HashSet::new(),
        },
    );
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn dispatch(c: &mut TelegramClient, key: Key, action: Action) {
    let peer = promotions::current(c, &key);
    let fullscreen = video::displayed(c, &key);
    let offer = fullscreen.or_else(|| displayed(c, &key));
    let in_player = fullscreen.is_some();
    if (!peer && offer.is_none())
        || !c.app_lock.admits_content()
        || !matches!(c.auth_stage, AuthStage::Authorized)
    {
        return;
    }
    match action {
        Action::Viewed => {
            let seen = if in_player {
                c.sponsored
                    .video
                    .as_ref()
                    .is_some_and(|s| s.viewed.contains(&key))
            } else if peer {
                c.placements.viewed.contains(&key)
            } else {
                c.sponsored
                    .history
                    .get(&key.chat)
                    .is_some_and(|batch| batch.viewed.contains(&key))
            };
            if seen
                || super::request_id(
                    &mut c.link,
                    &messages::ViewSponsoredMessage {
                        random_id: key.random_id.to_vec(),
                    },
                )
                .is_err()
            {
                return;
            }
            if in_player {
                if let Some(session) = &mut c.sponsored.video {
                    session.viewed.insert(key);
                }
            } else if peer {
                c.placements.viewed.insert(key);
            } else if let Some(batch) = c.sponsored.history.get_mut(&key.chat) {
                batch.viewed.insert(key);
            }
        }
        Action::Open(target) => {
            let media = target == crate::SponsoredTarget::Media;
            if media && offer.is_none_or(|card| card.preview.is_none()) {
                return;
            }
            let _ = super::request_id(
                &mut c.link,
                &messages::ClickSponsoredMessage {
                    random_id: key.random_id.to_vec(),
                    media,
                    fullscreen: in_player,
                },
            );
        }
        Action::Report => {
            if c.report_flow.is_some() {
                return;
            }
            let title = if peer {
                super::messaging::chat_title_for(c, key.chat)
            } else if let Some(card) = offer.filter(|card| card.can_report) {
                card.title.clone()
            } else {
                return;
            };
            c.report_history.clear();
            c.report_flow = Some(ReportFlow {
                target: ReportTarget::Sponsored(key.clone()),
                title,
                step: ReportStep::Loading,
                can_go_back: false,
                submitting: true,
                error: None,
            });
            send(c, key, Vec::new());
        }
    }
}

pub(super) fn choose(c: &mut TelegramClient, key: Key, option: Vec<u8>) {
    if !(promotions::current(c, &key) || displayed(c, &key).is_some_and(|s| s.can_report))
        || !c.app_lock.admits_content()
    {
        return;
    }
    let Some(flow) = c.report_flow.as_mut() else {
        return;
    };
    let ReportStep::ChooseOption { options, .. } = &flow.step else {
        return;
    };
    if flow.submitting || option.is_empty() || !options.iter().any(|o| o.token == option) {
        return;
    }
    flow.submitting = true;
    flow.error = None;
    send(c, key, option);
}

fn send(c: &mut TelegramClient, key: Key, option: Vec<u8>) {
    let req = messages::ReportSponsoredMessage {
        random_id: key.random_id.to_vec(),
        option,
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SponsoredReport(key.clone()),
    )
    .is_err()
    {
        failure(c, &key, "OFFLINE");
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn reporting_current(c: &TelegramClient, key: &Key) -> bool {
    (c.active_chat == Some(key.chat) || promotions::current(c, key))
        && c.report_flow.as_ref().is_some_and(|r| {
            r.submitting && matches!(&r.target,ReportTarget::Sponsored(k) if k==key)
        })
}
fn retire(c: &mut TelegramClient, key: &Key) {
    if video::displayed(c, key).is_some() {
        video::playback(c, None);
        return;
    }
    if promotions::current(c, key) {
        promotions::remove(c, Some(key));
        return;
    }
    if let Some(batch) = c.sponsored.history.get_mut(&key.chat) {
        batch.cards = batch
            .cards
            .iter()
            .filter(|card| card.key != *key)
            .cloned()
            .collect();
        batch.viewed.remove(key);
    }
}
pub(super) fn report_result(c: &mut TelegramClient, key: &Key, body: &[u8]) {
    use enums::channels::SponsoredMessageReportResult as Result;
    if !reporting_current(c, key) {
        return;
    }
    let Ok(result) = Result::from_bytes(body) else {
        return failure(c, key, "INVALID");
    };
    let step = match result {
        Result::ChooseOption(r) => {
            let options: Vec<_> = r
                .options
                .into_iter()
                .filter(|o| !o.option.is_empty() && !o.text.trim().is_empty())
                .map(|o| ReportOption {
                    text: o.text,
                    token: o.option,
                })
                .collect();
            if options.is_empty() {
                return failure(c, key, "INVALID");
            }
            ReportStep::ChooseOption {
                title: r.title,
                options,
            }
        }
        Result::Reported(_) => {
            retire(c, key);
            ReportStep::Submitted {
                summary: "Sponsored message reported".into(),
            }
        }
        Result::AdsHidden(_) => {
            c.sponsored.history.clear();
            video::playback(c, None);
            promotions::remove(c, None);
            c.placements = promotions::Placements::default();
            c.pending_rpcs.retain(|_, p| {
                !matches!(
                    p,
                    PendingRpc::SponsoredList(_) | PendingRpc::SearchPlacements
                )
            });
            ReportStep::Submitted {
                summary: "Sponsored messages hidden in all chats".into(),
            }
        }
    };
    if let Some(flow) = &mut c.report_flow {
        let previous = std::mem::replace(&mut flow.step, step);
        if matches!(flow.step, ReportStep::Submitted { .. }) {
            c.report_history.clear();
        } else if matches!(previous, ReportStep::ChooseOption { .. }) {
            c.report_history.push(previous);
        }
        flow.can_go_back = !c.report_history.is_empty();
        flow.submitting = false;
        flow.error = None;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}
pub(super) fn failure(c: &mut TelegramClient, key: &Key, reason: &str) {
    if !reporting_current(c, key) {
        return;
    }
    if reason == "AD_EXPIRED" {
        retire(c, key);
        c.report_history.clear();
    }
    if let Some(flow) = &mut c.report_flow {
        flow.submitting = false;
        flow.error = Some(
            match reason {
                "AD_EXPIRED" => {
                    flow.step = ReportStep::Loading;
                    flow.can_go_back = false;
                    "This sponsored message expired."
                }
                "PREMIUM_ACCOUNT_REQUIRED" => {
                    "Telegram Premium is required to hide sponsored messages."
                }
                "OFFLINE" => "Reconnect to Telegram to report this message.",
                _ => "Telegram could not accept this report. Please try again.",
            }
            .into(),
        );
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

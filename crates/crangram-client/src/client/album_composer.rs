// Cooperative album upload & `messages.sendMultiMedia` orchestration (`M01`).

pub(super) mod quote;

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    DraftTarget, PendingRpc, TelegramClient,
    discussion_peer::DiscussionPeer,
    random_i64, sync,
    transfers::{UploadChoice, UploadReplyOptions},
};
use crate::{
    AlbumPayment, ScheduleReceipt,
    album_composer::{
        AlbumCaptionPosition, AlbumComposerItem, AlbumComposerState, AlbumMediaKind,
        AlbumMoveDirection, AlbumSendSilence, AlbumSpoilerMode, AlbumUploadSpec, MAX_ALBUM_ITEMS,
    },
    media::{NewUpload, UploadPayload},
    model::{ChatId, DirtySlices, SharedBytes},
    rich_text::{encode_entities_with_users, parse_markdown},
    storage::outbox::album::{Checkpoint, Destination, Stage, Thread},
};

#[derive(Clone, Copy)]
enum AlbumRoute {
    Chat(DraftTarget),
    Discussion(DiscussionPeer),
}

impl AlbumRoute {
    fn chat(self) -> ChatId {
        match self {
            Self::Chat(target) => target.chat,
            Self::Discussion(thread) => thread.group_chat(),
        }
    }

    fn topic_restriction(self, c: &TelegramClient) -> Option<&'static str> {
        match self {
            Self::Chat(target) => target.topic_restriction(c),
            Self::Discussion(_) => None,
        }
    }

    fn destination(self, c: &TelegramClient) -> Option<Destination> {
        let route = match self {
            Self::Chat(target) => Thread::Chat(target.topic_id),
            Self::Discussion(thread) => Thread::Discussion(thread.root),
        };
        Destination::new(&c.session, self.chat(), route)
    }

    fn peer(self, c: &TelegramClient) -> Option<enums::InputPeer> {
        match self {
            Self::Chat(target) => c.input_peer_for(target.chat),
            Self::Discussion(thread) => Some(thread.peer()),
        }
    }

    fn reply_ids(self, parent: Option<i64>) -> (Option<i64>, Option<i32>) {
        match self {
            Self::Chat(target) => target.upload_reply_ids(parent),
            Self::Discussion(thread) => thread.upload_reply_ids(parent),
        }
    }
}

struct InFlightAlbum {
    batch_id: u64,
    route: AlbumRoute,
    reply_to: Option<enums::InputReplyTo>,
    payment: Option<AlbumPayment>,
    sent_ids: Vec<i64>,
    ordered_item_ids: Vec<u64>,
    captions: HashMap<u64, String>,
    media_by_item: HashMap<u64, enums::InputMedia>,
    caption_position: AlbumCaptionPosition,
    silence: AlbumSendSilence,
    schedule: Option<crate::ScheduleDate>,
    effect_id: Option<i64>,
}

#[derive(Default)]
pub(crate) struct AlbumComposerStore {
    pub(crate) state: AlbumComposerState,
    route: Option<AlbumRoute>,
    raw_bytes: HashMap<u64, Vec<u8>>,
    next_item_id: u64,
    next_batch_id: u64,
    in_flight: Option<InFlightAlbum>,
    checkpoint: Option<Checkpoint>,
}

pub(super) fn open_composer(
    c: &mut TelegramClient,
    target: DraftTarget,
    reply: Option<crate::DraftReply>,
) {
    if target != DraftTarget::active(c, target.chat) {
        c.status_banner = Some("The selected topic changed. Open the album again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    open(c, AlbumRoute::Chat(target), reply);
}

pub(super) fn open_discussion(
    c: &mut TelegramClient,
    thread: DiscussionPeer,
    reply: Option<crate::AttachmentReply>,
) {
    open(
        c,
        AlbumRoute::Discussion(thread),
        reply.map(crate::DraftReply::Local),
    );
}

fn open(c: &mut TelegramClient, route: AlbumRoute, reply: Option<crate::DraftReply>) {
    if c.album_store.state.sending {
        return;
    }
    let chat = route.chat();
    if chat.is_secret() {
        c.album_store.state.error =
            Some("Media albums are not supported in secret chats.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if c.album_store.state.chat.is_some() && !c.album_store.state.items.is_empty() {
        // A second open cannot redirect pending photos to another thread.
        return;
    }
    if restore(c, route) {
        return;
    }
    c.album_store.checkpoint = None;
    c.album_store.route = Some(route);
    c.album_store.state = AlbumComposerState {
        chat: Some(chat),
        reply,
        ..AlbumComposerState::default()
    };
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn resume(c: &mut TelegramClient, chat: ChatId) {
    if !chat.is_secret() && c.album_store.state.chat.is_none() {
        restore(c, AlbumRoute::Chat(DraftTarget::active(c, chat)));
    }
}

fn restore(c: &mut TelegramClient, route: AlbumRoute) -> bool {
    let Some(dest) = route.destination(c) else {
        return false;
    };
    let mut saved = match dest.load() {
        Ok(Some(saved)) => saved,
        Ok(None) => return false,
        Err(err) => {
            log::warn!("failed to restore album: {err}");
            c.status_banner = Some("Could not restore the full album. No files were sent.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return false;
        }
    };
    saved.state.chat = Some(route.chat());
    saved.state.paused = true;
    saved.state.error =
        Some(warning(&saved.checkpoint.stage, saved.state.schedule.is_some()).into());
    let store = &mut c.album_store;
    for item in &saved.state.items {
        store.next_item_id = store.next_item_id.max(item.id);
    }
    store.state = saved.state;
    store.raw_bytes = saved.files;
    store.checkpoint = Some(saved.checkpoint);
    store.route = Some(route);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    true
}

fn warning(stage: &Stage, scheduled: bool) -> &'static str {
    match stage {
        Stage::Paid => "Connection lost. Check this chat before paying again.",
        Stage::Submitted(_) if scheduled => {
            "Delivery unconfirmed. Check scheduled messages before retrying."
        }
        Stage::Submitted(_) => "Delivery unconfirmed. Check this chat before retrying.",
        Stage::Uploading => "Upload interrupted. Review the album before sending.",
    }
}

pub(super) fn clear_reply(c: &mut TelegramClient, chat: ChatId, reply: &crate::DraftReply) {
    let state = &mut c.album_store.state;
    if !state.sending && state.chat == Some(chat) && state.reply.as_ref() == Some(reply) {
        state.payment = None;
        state.reply = None;
        state.error = None;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn discard(c: &mut TelegramClient) {
    if let Some(dest) = c.album_store.route.and_then(|r| r.destination(c))
        && c.album_store.checkpoint.is_some()
        && let Err(err) = dest.discard()
    {
        log::warn!("failed to remove local album: {err}");
        c.status_banner =
            Some("Could not remove the saved album. Check the chat before retrying.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

pub(super) enum Close {
    Keep,
    Discard,
}

pub(super) fn close_composer(c: &mut TelegramClient, action: Close) {
    if c.album_store.state.sending {
        return;
    }
    if matches!(action, Close::Keep) && !c.album_store.state.items.is_empty() {
        let Some(previous) = &c.album_store.checkpoint else {
            return;
        };
        if !save(c, previous.sender) {
            return;
        }
    } else {
        discard(c);
    }
    if c.album_store.state.chat.is_some()
        || !c.album_store.state.items.is_empty()
        || c.album_store.state.error.is_some()
    {
        c.album_store.raw_bytes.clear();
        c.album_store.in_flight = None;
        c.album_store.route = None;
        c.album_store.checkpoint = None;
        c.album_store.state = AlbumComposerState::default();
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) enum Presentation {
    Media(AlbumSpoilerMode),
    File,
}

pub(super) fn add_item(
    c: &mut TelegramClient,
    chat: ChatId,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
    caption: String,
    presentation: Presentation,
) {
    if chat.is_secret() {
        c.album_store.state.error =
            Some("Media albums are not supported in secret chats.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if c.album_store.state.sending {
        c.album_store.state.error =
            Some("Wait for the current album send to finish before adding items.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if bytes.is_empty() {
        c.album_store.state.error = Some("Cannot add an empty media file to an album.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let (kind, spoiler) = match presentation {
        Presentation::File => (AlbumMediaKind::Document, AlbumSpoilerMode::Visible),
        Presentation::Media(spoiler) => {
            let Some(kind) = AlbumMediaKind::from_mime_and_name(&mime_type, &file_name) else {
                c.album_store.state.error =
                    Some("Choose a photo or video, or add the original file instead.".into());
                c.mark_dirty_slices(DirtySlices::MESSAGES);
                return;
            };
            (kind, spoiler)
        }
    };
    // A late picker result cannot reopen a dismissed album or replace its destination.
    if c.album_store.state.chat != Some(chat) {
        return;
    }
    let document = kind == AlbumMediaKind::Document;
    if c.album_store
        .state
        .items
        .first()
        .is_some_and(|first| (first.kind == AlbumMediaKind::Document) != document)
    {
        c.album_store.state.error =
            Some("Send original files separately from photos and videos.".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if c.album_store.state.items.len() >= MAX_ALBUM_ITEMS {
        c.album_store.state.error =
            Some(format!("Albums support at most {MAX_ALBUM_ITEMS} items."));
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    c.album_store.next_item_id = c.album_store.next_item_id.wrapping_add(1).max(1);
    let id = c.album_store.next_item_id;
    let size_bytes = bytes.len();
    let preview_bytes = (kind == AlbumMediaKind::Photo).then(|| SharedBytes::from(bytes.clone()));
    if document {
        c.album_store.state.caption_position = AlbumCaptionPosition::Below;
    }
    c.album_store.raw_bytes.insert(id, bytes);
    c.album_store.state.payment = None;
    c.album_store.state.items.push(AlbumComposerItem {
        id,
        kind,
        file_name,
        mime_type,
        size_bytes,
        preview_bytes,
        caption,
        spoiler,
    });
    c.album_store.state.error = None;
    c.album_store.state.status_message = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn move_item(c: &mut TelegramClient, item_id: u64, direction: AlbumMoveDirection) {
    if c.album_store.state.sending {
        return;
    }
    let Some(idx) = c
        .album_store
        .state
        .items
        .iter()
        .position(|item| item.id == item_id)
    else {
        return;
    };
    let target = match direction {
        AlbumMoveDirection::Up => idx.checked_sub(1),
        AlbumMoveDirection::Down => {
            let next = idx + 1;
            (next < c.album_store.state.items.len()).then_some(next)
        }
    };
    if let Some(new_idx) = target {
        c.album_store.state.payment = None;
        c.album_store.state.items.swap(idx, new_idx);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn remove_item(c: &mut TelegramClient, item_id: u64) {
    if c.album_store.state.sending {
        return;
    }
    let before = c.album_store.state.items.len();
    c.album_store.state.payment = None;
    c.album_store.state.items.retain(|item| item.id != item_id);
    c.album_store.raw_bytes.remove(&item_id);
    if c.album_store.state.items.len() != before {
        c.album_store.state.error = None;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn update_item_caption(c: &mut TelegramClient, item_id: u64, caption: String) {
    if c.album_store.state.sending {
        return;
    }
    if let Some(item) = c
        .album_store
        .state
        .items
        .iter_mut()
        .find(|it| it.id == item_id)
    {
        c.album_store.state.payment = None;
        item.caption = caption;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn set_item_spoiler(c: &mut TelegramClient, item_id: u64, spoiler: AlbumSpoilerMode) {
    if c.album_store.state.sending {
        return;
    }
    if let Some(item) = c
        .album_store
        .state
        .items
        .iter_mut()
        .find(|it| it.id == item_id)
    {
        c.album_store.state.payment = None;
        if item.kind != AlbumMediaKind::Document {
            item.spoiler = spoiler;
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn set_caption_position(c: &mut TelegramClient, position: AlbumCaptionPosition) {
    if !c.album_store.state.sending
        && c.album_store.state.caption_position != position
        && !c
            .album_store
            .state
            .items
            .first()
            .is_some_and(|item| item.kind == AlbumMediaKind::Document)
    {
        c.album_store.state.payment = None;
        c.album_store.state.caption_position = position;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn set_silence(c: &mut TelegramClient, silence: AlbumSendSilence) {
    if !c.album_store.state.sending && c.album_store.state.silence != silence {
        c.album_store.state.payment = None;
        c.album_store.state.silence = silence;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn set_schedule(
    c: &mut TelegramClient,
    chat: ChatId,
    date: Option<crate::ScheduleDate>,
) {
    if c.album_store.state.sending || c.album_store.state.chat != Some(chat) {
        return;
    }
    // Keep a stale choice visible so a failed validation never falls back to sending now.
    c.album_store.state.payment = None;
    c.album_store.state.schedule = date;
    c.album_store.state.error = date
        .and_then(|at| super::scheduled::validate_delivery(c, chat, at).err())
        .map(str::to_owned);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn set_effect(c: &mut TelegramClient, chat: ChatId, effect_id: Option<i64>) {
    if c.album_store.state.sending
        || c.album_store.state.chat != Some(chat)
        || !chat.is_other_user(c.session.user_id)
    {
        return;
    }
    let error = super::effects_dice_emoji::validate_media_effect(c, chat, effect_id).err();
    if error.is_none() {
        c.album_store.state.payment = None;
        c.album_store.state.effect_id = effect_id;
    }
    c.album_store.state.error = error.map(str::to_owned);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn take_review(c: &mut TelegramClient, id: i64) -> Option<AlbumPayment> {
    let current = &mut c.album_store.state.payment;
    if current.as_ref()?.id != id {
        return None;
    }
    let review = current.take();
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    review
}

pub(super) fn cancel(c: &mut TelegramClient, id: i64) {
    take_review(c, id);
}

pub(super) fn confirm(c: &mut TelegramClient, id: i64) {
    if let Some(payment) = take_review(c, id) {
        prepare(c, Some(payment));
    }
}

pub(super) fn send_album(c: &mut TelegramClient) {
    prepare(c, None);
}

fn valid_price(c: &TelegramClient, chat: ChatId, payment: &AlbumPayment) -> bool {
    payment.count == c.album_store.state.items.len()
        && super::private_text::price(c, chat, payment.quote).is_some()
        && payment.total().is_some()
}

fn review(c: &mut TelegramClient, chat: ChatId) {
    let Some(quote) = c.private_text.quote.filter(|q| q.recipient == chat) else {
        super::contact_policy::reject(c, chat);
        return;
    };
    let payment = AlbumPayment {
        id: random_i64(),
        recipient: super::messaging::chat_title_for(c, chat),
        count: c.album_store.state.items.len(),
        quote,
    };
    let error = if let Some(reason) = c
        .album_store
        .state
        .schedule
        .and_then(|date| super::scheduled::validate_delivery(c, chat, date).err())
    {
        Some(reason)
    } else if !valid_price(c, chat, &payment) {
        Some("Check the current price and number of items before sending.")
    } else {
        c.album_store.state.payment = Some(payment);
        None
    };
    c.album_store.state.error = error.map(str::to_owned);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn save(c: &mut TelegramClient, sender: Option<ChatId>) -> bool {
    let Some(dest) = c.album_store.route.and_then(|r| r.destination(c)) else {
        return false;
    };
    let store = &mut c.album_store;
    match Checkpoint::save(
        &dest,
        &store.state,
        &store.raw_bytes,
        sender,
        store.checkpoint.as_ref(),
    ) {
        Ok(checkpoint) => {
            store.checkpoint = Some(checkpoint);
            true
        }
        Err(err) => {
            log::warn!("failed to save local album: {err}");
            store.state.error =
                Some("Could not save the album. Check free space and try again.".into());
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            false
        }
    }
}

fn prepare(c: &mut TelegramClient, payment: Option<AlbumPayment>) {
    if c.album_store.state.sending {
        return;
    }
    let Some(route) = c.album_store.route else {
        return;
    };
    if let Some(reason) = route.topic_restriction(c) {
        c.album_store.state.error = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let chat = route.chat();
    if c.album_store.state.schedule.is_none()
        && let Some(reason) = super::slow_mode::restriction(c, chat)
    {
        c.album_store.state.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if let Some(approved) = &payment {
        if !valid_price(c, chat, approved) {
            c.album_store.state.error = Some("Review the current price before sending.".into());
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
    } else if matches!(
        super::contact_policy::policy(c, chat),
        crate::ContactPolicy::Stars(_)
    ) {
        review(c, chat);
        return;
    } else if super::contact_policy::reject(c, chat) {
        return;
    }
    if chat.is_secret() {
        c.album_store.state.error =
            Some("Media albums are not supported in secret chats.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if c.album_store.state.items.is_empty() {
        c.album_store.state.error = Some("Add at least one attachment before sending.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if !c.link.is_ready() {
        c.album_store.state.error = Some("Connect to Telegram before sending an album.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let schedule = c.album_store.state.schedule;
    if let Some(date) = schedule
        && let Err(reason) = super::scheduled::validate_delivery(c, chat, date)
    {
        c.album_store.state.error = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let effect_id = c.album_store.state.effect_id;
    if let Err(reason) = super::effects_dice_emoji::validate_media_effect(c, chat, effect_id) {
        c.album_store.state.error = Some(reason.to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if let Err(reason) = quote::check_local(c, chat) {
        c.album_store.state.error = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let choice = UploadChoice::from_draft(
        c.album_store.state.reply.clone(),
        crate::AttachmentKind::Media,
        crate::SendDeliveryMode::Normal,
    );
    let reply = match route {
        AlbumRoute::Chat(target) => choice.prepare(c, target),
        AlbumRoute::Discussion(_) => match choice {
            UploadChoice::Local(options) => Ok(UploadReplyOptions::new(c, options, |id| {
                route.reply_ids(id)
            })),
            UploadChoice::Quoted { .. } => Err("Open the discussion group to quote another chat."),
        },
    };
    let reply = match reply {
        Ok(reply) => reply,
        Err(reason) => {
            c.album_store.state.error = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
    };
    let sender = super::send_as::input_peer_for(c, chat)
        .as_ref()
        .and_then(|peer| crate::updates::input_peer_to_chat_id(peer, c.session.user_id));
    if c.album_store
        .checkpoint
        .as_ref()
        .is_some_and(|old| old.sender != sender)
    {
        c.album_store.state.error = Some("Select the original sender to retry this album.".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if !save(c, sender) {
        return;
    }
    c.album_store.next_batch_id = c.album_store.next_batch_id.wrapping_add(1).max(1);
    let batch_id = c.album_store.next_batch_id;
    let items: Vec<AlbumComposerItem> = c.album_store.state.items.clone();
    let mut ordered_item_ids = Vec::with_capacity(items.len());
    let mut captions = HashMap::with_capacity(items.len());
    let mut queued = Vec::with_capacity(items.len());
    for item in &items {
        let Some(bytes) = c.album_store.raw_bytes.get(&item.id).cloned() else {
            c.album_store.state.error = Some(format!(
                "Missing local bytes for album item \"{}\".",
                item.file_name
            ));
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        };
        ordered_item_ids.push(item.id);
        captions.insert(item.id, item.caption.clone());
        queued.push((item.clone(), bytes));
    }

    c.album_store.in_flight = Some(InFlightAlbum {
        batch_id,
        route,
        reply_to: reply.header,
        payment,
        sent_ids: Vec::new(),
        ordered_item_ids,
        captions,
        media_by_item: HashMap::with_capacity(items.len()),
        caption_position: c.album_store.state.caption_position,
        silence: c.album_store.state.silence,
        schedule,
        effect_id,
    });
    c.album_store.state.sending = true;
    c.album_store.state.uploaded_count = 0;
    c.album_store.state.total_count = items.len();
    c.album_store.state.error = None;
    c.album_store.state.status_message = None;

    for (item, bytes) in queued {
        let spec = AlbumUploadSpec {
            batch_id,
            item_id: item.id,
            chat,
            kind: item.kind,
            file_name: item.file_name.clone(),
            mime_type: item.mime_type.clone(),
            spoiler: item.spoiler,
        };
        if let Err(err) = c.media.enqueue_upload(NewUpload {
            file_name: item.file_name,
            bytes,
            payload: UploadPayload::AlbumItem(Box::new(spec)),
        }) {
            fail_batch(c, batch_id, err.to_string());
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_file_uploaded(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    spec: AlbumUploadSpec,
) {
    let Some(batch) = c
        .album_store
        .in_flight
        .as_ref()
        .filter(|f| f.batch_id == spec.batch_id && f.route.chat() == spec.chat)
    else {
        return;
    };
    let Some(peer) = batch.route.peer(c) else {
        fail_batch(
            c,
            spec.batch_id,
            "Unable to resolve destination chat for album upload.".to_owned(),
        );
        return;
    };
    let spoiler = spec.spoiler == AlbumSpoilerMode::Spoiler;
    let media = match spec.kind {
        AlbumMediaKind::Document => super::transfers::plain_document_media(
            input_file,
            crate::AttachmentKind::File,
            spec.file_name,
            spec.mime_type,
        ),
        AlbumMediaKind::Photo => {
            enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
                spoiler,
                live_photo: false,
                file: input_file,
                stickers: None,
                ttl_seconds: None,
                video: None,
            }))
        }
        AlbumMediaKind::Video => {
            enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
                nosound_video: false,
                force_file: false,
                spoiler,
                file: input_file,
                thumb: None,
                mime_type: spec.mime_type,
                attributes: vec![
                    enums::DocumentAttribute::Filename(types::DocumentAttributeFilename {
                        file_name: spec.file_name,
                    }),
                    enums::DocumentAttribute::Video(Box::new(types::DocumentAttributeVideo {
                        round_message: false,
                        supports_streaming: true,
                        nosound: false,
                        duration: 0.0,
                        w: 0,
                        h: 0,
                        preload_prefix_size: None,
                        video_start_ts: None,
                        video_codec: None,
                    })),
                ],
                stickers: None,
                video_cover: None,
                video_timestamp: None,
                ttl_seconds: None,
            }))
        }
    };
    let req = functions::messages::UploadMedia {
        business_connection_id: None,
        peer,
        media,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::UploadAlbumMedia {
            batch_id: spec.batch_id,
            item_id: spec.item_id,
            spoiler: spec.spoiler,
        },
    );
}

pub(super) fn on_upload_media_result(
    c: &mut TelegramClient,
    batch_id: u64,
    item_id: u64,
    spoiler_mode: AlbumSpoilerMode,
    body: &[u8],
) {
    let active_match = c
        .album_store
        .in_flight
        .as_ref()
        .is_some_and(|f| f.batch_id == batch_id);
    if !active_match {
        return;
    }
    let spoiler = spoiler_mode == AlbumSpoilerMode::Spoiler;
    let Some(item) = c
        .album_store
        .state
        .items
        .iter()
        .find(|item| item.id == item_id)
    else {
        return;
    };
    let document = item.kind != AlbumMediaKind::Photo;
    let resolved_media = match enums::MessageMedia::from_bytes(body) {
        Ok(enums::MessageMedia::Photo(p)) if !document => match p.photo {
            Some(enums::Photo::Photo(photo)) => enums::InputMedia::Photo(types::InputMediaPhoto {
                spoiler,
                live_photo: false,
                id: enums::InputPhoto::InputPhoto(types::InputPhoto {
                    id: photo.id,
                    access_hash: photo.access_hash,
                    file_reference: photo.file_reference,
                }),
                ttl_seconds: None,
                video: None,
            }),
            _ => {
                fail_batch(
                    c,
                    batch_id,
                    "Telegram returned an empty photo reference for an album item.".to_owned(),
                );
                return;
            }
        },
        Ok(enums::MessageMedia::Document(d)) if document => match d.document {
            Some(enums::Document::Document(doc)) => {
                enums::InputMedia::Document(Box::new(types::InputMediaDocument {
                    spoiler,
                    id: enums::InputDocument::InputDocument(types::InputDocument {
                        id: doc.id,
                        access_hash: doc.access_hash,
                        file_reference: doc.file_reference,
                    }),
                    video_cover: None,
                    video_timestamp: None,
                    ttl_seconds: None,
                    query: None,
                }))
            }
            _ => {
                fail_batch(
                    c,
                    batch_id,
                    "Telegram returned an empty document reference for an album item.".to_owned(),
                );
                return;
            }
        },
        Ok(_) => {
            fail_batch(
                c,
                batch_id,
                "Unexpected media type returned by messages.uploadMedia.".to_owned(),
            );
            return;
        }
        Err(err) => {
            fail_batch(
                c,
                batch_id,
                format!("Failed to decode messages.uploadMedia response: {err}"),
            );
            return;
        }
    };

    let ready_to_send = if let Some(in_flight) = c.album_store.in_flight.as_mut() {
        in_flight.media_by_item.insert(item_id, resolved_media);
        c.album_store.state.uploaded_count = in_flight.media_by_item.len();
        in_flight.media_by_item.len() == in_flight.ordered_item_ids.len()
    } else {
        false
    };
    c.mark_dirty_slices(DirtySlices::MESSAGES);

    if ready_to_send {
        quote::submit(c, batch_id);
    }
}

fn dispatch_send_multi_media(c: &mut TelegramClient, batch_id: u64) {
    let Some(in_flight) = c.album_store.in_flight.as_ref() else {
        return;
    };
    if in_flight.batch_id != batch_id {
        return;
    }
    if let Some(reason) = in_flight.route.topic_restriction(c) {
        fail_batch(c, batch_id, reason.into());
        return;
    }
    let chat = in_flight.route.chat();
    let Some(peer) = in_flight.route.peer(c) else {
        fail_batch(
            c,
            batch_id,
            "Unable to resolve destination chat for album.".to_owned(),
        );
        return;
    };
    if in_flight.schedule.is_none()
        && let Some(reason) = super::slow_mode::restriction(c, chat)
    {
        fail_batch(c, batch_id, reason);
        return;
    }
    if let Some(date) = in_flight.schedule
        && let Err(reason) = super::scheduled::validate_delivery(c, chat, date)
    {
        fail_batch(c, batch_id, reason.into());
        return;
    }
    if let Err(reason) =
        super::effects_dice_emoji::validate_media_effect(c, chat, in_flight.effect_id)
    {
        fail_batch(c, batch_id, reason.to_owned());
        return;
    }
    if let Err(reason) = super::quoted_reply::validate_header(c, chat, in_flight.reply_to.as_ref())
    {
        fail_batch(c, batch_id, reason.into());
        return;
    }
    let allow_paid_stars = if let Some(payment) = &in_flight.payment {
        if !valid_price(c, chat, payment) {
            fail_batch(
                c,
                batch_id,
                "The price or chat changed. Review the media again.".into(),
            );
            return;
        }
        payment.total()
    } else if super::contact_policy::policy(c, chat).can_send() {
        None
    } else {
        fail_batch(
            c,
            batch_id,
            "Check the new message requirements before sending.".into(),
        );
        return;
    };
    let documents = c
        .album_store
        .state
        .items
        .first()
        .is_some_and(|item| item.kind == AlbumMediaKind::Document);
    let send_as = super::send_as::input_peer_for(c, chat);
    let previous = c
        .album_store
        .checkpoint
        .as_ref()
        .and_then(|saved| match &saved.stage {
            Stage::Submitted(ids) if in_flight.payment.is_none() => Some(ids),
            _ => None,
        });
    let message_id = |index| {
        previous
            .and_then(|ids| ids.get(index))
            .copied()
            .unwrap_or_else(random_i64)
    };
    if (allow_paid_stars.is_some() || documents) && in_flight.ordered_item_ids.len() == 1 {
        send_single(c, batch_id, allow_paid_stars, message_id(0));
        return;
    }
    let mut multi_media = Vec::with_capacity(in_flight.ordered_item_ids.len());
    for &item_id in &in_flight.ordered_item_ids {
        let Some(media) = in_flight.media_by_item.get(&item_id).cloned() else {
            fail_batch(
                c,
                batch_id,
                "Missing uploaded media for album item.".to_owned(),
            );
            return;
        };
        let raw_caption = in_flight.captions.get(&item_id).map_or("", String::as_str);
        let parsed = parse_markdown(raw_caption);
        let tl_entities =
            encode_entities_with_users(&parsed.text, &parsed.entities, |uid| c.input_user_for(uid));
        multi_media.push(types::InputSingleMedia {
            media,
            random_id: message_id(multi_media.len()),
            message: parsed.text,
            entities: (!tl_entities.is_empty()).then_some(tl_entities),
        });
    }
    let req = functions::messages::SendMultiMedia {
        silent: in_flight.silence == AlbumSendSilence::Silent,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: in_flight.caption_position == AlbumCaptionPosition::Above,
        allow_paid_floodskip: false,
        peer,
        reply_to: in_flight.reply_to.clone(),
        multi_media,
        schedule_date: in_flight.schedule.map(crate::ScheduleDate::wire_date),
        send_as,
        quick_reply_shortcut: None,
        effect: in_flight.effect_id,
        allow_paid_stars,
    };
    submit(
        c,
        batch_id,
        &req,
        req.send_as.as_ref(),
        req.multi_media.iter().map(|item| item.random_id),
    );
}

fn send_single(c: &mut TelegramClient, batch_id: u64, stars: Option<i64>, random_id: i64) {
    let Some(batch) = &c.album_store.in_flight else {
        return;
    };
    let Some(id) = batch.ordered_item_ids.first() else {
        return;
    };
    let Some(media) = batch.media_by_item.get(id) else {
        fail_batch(c, batch_id, "Missing uploaded media.".into());
        return;
    };
    let caption = batch.captions.get(id).map_or("", String::as_str);
    let Some(mut req) = super::transfers::upload_request(
        c,
        batch.route.chat(),
        media.clone(),
        caption,
        random_id,
        batch.reply_to.clone(),
    ) else {
        fail_batch(
            c,
            batch_id,
            "Open the chat again to send this media.".into(),
        );
        return;
    };
    req.invert_media = batch.caption_position == AlbumCaptionPosition::Above;
    req.silent = batch.silence == AlbumSendSilence::Silent;
    req.effect = batch.effect_id;
    req.schedule_date = batch.schedule.map(crate::ScheduleDate::wire_date);
    req.allow_paid_stars = stars;
    submit(c, batch_id, &req, req.send_as.as_ref(), [random_id]);
}

fn submit(
    c: &mut TelegramClient,
    batch_id: u64,
    req: &impl crangram_tl::TlFunction,
    sender: Option<&enums::InputPeer>,
    ids: impl IntoIterator<Item = i64>,
) {
    let Some(dest) = c.album_store.route.and_then(|r| r.destination(c)) else {
        return;
    };
    let Some(batch) = &mut c.album_store.in_flight else {
        return;
    };
    if !batch.sent_ids.is_empty() {
        return;
    }
    batch.sent_ids.extend(ids);
    let Some(saved) = &mut c.album_store.checkpoint else {
        return;
    };
    if saved.sender
        != sender.and_then(|peer| crate::updates::input_peer_to_chat_id(peer, c.session.user_id))
    {
        fail_batch(
            c,
            batch_id,
            "Select the original sender to retry this album.".into(),
        );
        return;
    }
    saved.stage = if batch.payment.is_some() {
        Stage::Paid
    } else {
        Stage::Submitted(batch.sent_ids.clone())
    };
    if let Err(err) = saved.commit(&dest) {
        log::warn!("failed to save album delivery state: {err}");
        fail_batch(
            c,
            batch_id,
            "Could not save the album. Check free space and try again.".into(),
        );
        return;
    }
    if let Err(reason) = super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        req,
        PendingRpc::SendAlbum { batch_id },
    ) {
        fail_batch(c, batch_id, reason);
    }
}

// A partial acknowledgement must not discard the other photos or report the album as queued.
fn album_receipt(batch: &InFlightAlbum, updates: &enums::Updates) -> Option<ScheduleReceipt> {
    let count = batch.ordered_item_ids.len();
    let mapped = if batch.payment.is_some() || crate::updates::receipts::has_mappings(updates) {
        let ids = crate::updates::receipts::receipt_ids(&batch.sent_ids, updates)?;
        if ids.len() != count {
            return None;
        }
        Some(ids)
    } else {
        None
    };
    let mut ids = Vec::with_capacity(count);
    let mut group = None;
    for (message, receipt) in crate::scheduled::deliveries(batch.route.chat(), updates) {
        let enums::Message::Message(msg) = message else {
            continue;
        };
        if mapped
            .as_ref()
            .is_some_and(|expected| !expected.contains(&msg.id))
        {
            continue;
        }
        let matches_route = match batch.route {
            AlbumRoute::Chat(target) => target.topic_id.is_none_or(|id| crate::forum::topic_of(message) == id),
            AlbumRoute::Discussion(thread) => thread.upload_reply_ids(None).0.is_none_or(|root| {
                matches!(msg.reply_to.as_ref(), Some(enums::MessageReplyHeader::MessageReplyHeader(header))
                    if header.reply_to_top_id.or(header.reply_to_msg_id).map(i64::from) == Some(root))
            }),
        };
        if receipt == ScheduleReceipt::Queued
            && (batch.schedule.map(crate::ScheduleDate::wire_date) != Some(msg.date)
                || msg.schedule_repeat_period.is_some())
        {
            continue;
        }
        if receipt == ScheduleReceipt::Sent
            && batch
                .schedule
                .is_some_and(|date| !date.permits_immediate_delivery(msg.date))
        {
            continue;
        }
        if !matches_route || (count > 1 && msg.grouped_id.is_none()) {
            continue;
        }
        if *group.get_or_insert((msg.grouped_id, receipt)) != (msg.grouped_id, receipt) {
            return None;
        }
        if !ids.contains(&msg.id) {
            ids.push(msg.id);
        }
    }
    group
        .filter(|_| ids.len() == count)
        .map(|(_, receipt)| receipt)
}

pub(super) fn on_send_album_result(
    c: &mut TelegramClient,
    batch_id: u64,
    body: &[u8],
    now_ms: u64,
) {
    let Some(batch) = c
        .album_store
        .in_flight
        .as_ref()
        .filter(|f| f.batch_id == batch_id)
    else {
        return;
    };
    let count = batch.ordered_item_ids.len();
    let status = if batch.schedule.is_none() {
        let paid = batch.payment.is_some();
        let result = enums::Updates::from_bytes(body).ok();
        let confirmed = result
            .as_ref()
            .is_some_and(|updates| super::contact_policy::confirmed(&batch.sent_ids, updates));
        let chat = batch.route.chat();
        if let Some(updates) = result {
            sync::process_updates(c, updates, now_ms);
        }
        if !confirmed {
            fail_batch(
                c,
                batch_id,
                "Telegram did not confirm every item. Check the chat before retrying.".into(),
            );
            return;
        }
        if paid {
            if c.active_chat == Some(chat) {
                sync::fetch_history(c, chat, 0);
            }
            format!("Media sent ({count}).")
        } else {
            format!("Album sent ({count} items).")
        }
    } else {
        let updates = enums::Updates::from_bytes(body).ok();
        let receipt = updates
            .as_ref()
            .and_then(|reply| album_receipt(batch, reply));
        if let Some(updates) = updates {
            sync::process_updates(c, updates, now_ms);
        }
        let message = match receipt {
            Some(ScheduleReceipt::Queued) => format!("Album scheduled ({count} items)."),
            Some(ScheduleReceipt::Sent) => "Telegram sent the album immediately.".to_owned(),
            None => {
                fail_batch(c, batch_id, "Telegram did not confirm the full album. Check scheduled messages before retrying.".into());
                return;
            }
        };
        c.status_banner = Some(message.clone());
        c.mark_dirty_slices(DirtySlices::BANNER);
        message
    };
    c.album_store.in_flight = None;
    c.album_store.raw_bytes.clear();
    discard(c);
    c.album_store.checkpoint = None;
    c.album_store.route = None;
    c.album_store.state = AlbumComposerState {
        status_message: Some(status),
        ..AlbumComposerState::default()
    };
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_upload_failed(c: &mut TelegramClient, batch_id: u64) {
    fail_batch(
        c,
        batch_id,
        "Album item upload failed. Please try sending the album again.".to_owned(),
    );
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, batch_id: u64, error: &RpcErrorInfo) {
    let Some(batch) = c
        .album_store
        .in_flight
        .as_ref()
        .filter(|b| b.batch_id == batch_id)
    else {
        return;
    };
    let chat = batch.route.chat();
    super::slow_mode::rejected(c, chat, error);
    let (changed, reason) = super::contact_policy::send_error(error);
    fail_batch(c, batch_id, reason);
    if changed && c.active_chat == Some(chat) {
        super::contact_policy::refresh(c, chat);
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.album_store.state.payment.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
    let batch = c.album_store.in_flight.take();
    if batch.is_some() || c.album_store.state.sending {
        let state = &mut c.album_store.state;
        state.sending = false;
        state.uploaded_count = 0;
        state.total_count = 0;
        state.paused = c.album_store.checkpoint.is_some();
        state.error = Some(
            match c.album_store.checkpoint.as_ref().map(|saved| &saved.stage) {
                Some(Stage::Uploading) | None => {
                    "Connection lost while uploading album. Tap Send to retry."
                }
                Some(stage) => warning(stage, state.schedule.is_some()),
            }
            .into(),
        );
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.album_store = AlbumComposerStore::default();
}

fn fail_batch(c: &mut TelegramClient, batch_id: u64, msg: String) {
    if c.album_store
        .in_flight
        .as_ref()
        .is_some_and(|f| f.batch_id == batch_id)
    {
        c.album_store.in_flight = None;
        c.album_store.state.sending = false;
        c.album_store.state.uploaded_count = 0;
        c.album_store.state.total_count = 0;
        c.album_store.state.paused = c.album_store.checkpoint.is_some();
        c.album_store.state.error = Some(msg);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

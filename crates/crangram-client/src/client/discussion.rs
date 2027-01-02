//! Resolve a channel discussion without treating its history as the user's dialog list.

pub(super) mod search;

use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{
    DiscussionPeer, PendingRpc, TelegramClient,
    discussion_peer::{PAGE_SIZE, offsets},
    expressions, messaging, random_i64, sync, transfers,
};
use crate::{
    ChatId, ChatMessage, DirtySlices, Discussion, DiscussionAction, DiscussionStatus,
    DiscussionTarget, MessageAttachment, MessageReaction, PageSpan, PostComments, Posting,
    SharedBytes, TextSpan,
    updates::{build_poll_attachment, expand_stripped_jpeg, message_preview, pending_webpage_id},
};

pub(crate) enum Request {
    Group,
    Forward(PostComments),
    Page(PageSpan),
    Send(i64),
    JoinGroup,
}

pub(super) struct Session {
    pub(super) view: Arc<Discussion>,
    endpoint: Option<DiscussionPeer>,
    pending: Option<i64>,
    // An older page or search reply can arrive after a deletion in this group.
    removed: HashSet<i64>,
    alert: Option<crate::NotificationLink>,
}

pub(super) fn includes(c: &TelegramClient, chat: ChatId) -> bool {
    c.discussion.as_ref().is_some_and(|session| {
        chat == ChatId::Channel(session.view.target.channel_id)
            || session.endpoint.is_some_and(|ep| ep.group_chat() == chat)
    })
}

pub(super) fn close(c: &mut TelegramClient) {
    if let Some(session) = c.discussion.take() {
        super::age_check::cover(c);
        search::cancel(c);
        // An old result must never populate a newly opened thread.
        if let Some(id) = session.pending {
            c.pending_rpcs.remove(&id);
        }
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    search::fail(c, crate::model::SearchPhase::Offline);
    if c.discussion.as_ref().is_some_and(|s| s.pending.is_some()) {
        fail(c, "Connection lost. Refresh the discussion.".into());
    }
}

pub(super) fn fail(c: &mut TelegramClient, reason: String) {
    if let Some(session) = &mut c.discussion {
        session.pending = None;
        Arc::make_mut(&mut session.view).status = DiscussionStatus::Failed(reason);
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

fn request(c: &mut TelegramClient, rpc: &impl TlFunction, kind: Request) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let status = match kind {
        Request::Send(_) => DiscussionStatus::Sending,
        _ => DiscussionStatus::Loading,
    };
    match super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        rpc,
        PendingRpc::Discussion(kind),
    ) {
        Ok(id) => {
            session.pending = Some(id);
            Arc::make_mut(&mut session.view).status = status;
            c.mark_dirty_slices(DirtySlices::DISCUSSION);
        }
        Err(reason) => fail(c, reason),
    }
}

fn selection(action: &DiscussionAction) -> (Option<i64>, Option<&crate::MessageQuote>) {
    let reply = match action {
        DiscussionAction::SendRich {
            reply_to_id, quote, ..
        } => return (*reply_to_id, quote.as_ref()),
        DiscussionAction::SendVoice { reply_to_id }
        | DiscussionAction::SendExistingDocument { reply_to_id, .. } => {
            return (*reply_to_id, None);
        }
        DiscussionAction::OpenAlbum { reply }
        | DiscussionAction::SendVoiceWithOptions(crate::AttachmentOptions { reply, .. })
        | DiscussionAction::SendAttachment {
            options: crate::AttachmentOptions { reply, .. },
            ..
        } => reply,
        DiscussionAction::SendRoundVideo(video) => &video.reply,
        _ => return (None, None),
    };
    reply
        .as_ref()
        .map_or((None, None), |r| (Some(r.message_id), r.quote.as_ref()))
}

pub(super) fn dispatch(
    c: &mut TelegramClient,
    target: DiscussionTarget,
    action: DiscussionAction,
) -> super::DispatchFeedback {
    use super::DispatchFeedback;
    let text = matches!(
        action,
        DiscussionAction::Send(_) | DiscussionAction::SendRich { .. }
    );
    if text
        && c.discussion
            .as_ref()
            .is_none_or(|s| s.view.target != target || s.pending.is_some())
    {
        return DispatchFeedback::KeepDraft;
    }
    let voice = matches!(action, DiscussionAction::SendVoiceWithOptions(_));
    handle(c, target, action);
    if voice && c.voice_recorder.phase.is_active() {
        return DispatchFeedback::KeepDraft;
    }
    if text
        && !c
            .discussion
            .as_ref()
            .is_some_and(|s| s.pending.is_some() && s.view.status == DiscussionStatus::Sending)
    {
        return DispatchFeedback::KeepDraft;
    }
    DispatchFeedback::Handled
}

fn handle(c: &mut TelegramClient, target: DiscussionTarget, action: DiscussionAction) {
    if c.active_chat != Some(ChatId::Channel(target.channel_id)) {
        return;
    }
    if matches!(action, DiscussionAction::Open) {
        c.pending_notification = None;
        open(c, target);
        return;
    }
    let Some(session) = c.discussion.as_ref().filter(|s| s.view.target == target) else {
        return;
    };
    if matches!(action, DiscussionAction::Close) {
        close(c);
        return;
    }
    if matches!(action, DiscussionAction::ShowOriginalPost) {
        if let Some(post_id) = target.post_id.filter(|id| *id > 0) {
            close(c);
            super::chat_tools::handle_jump_to_message(
                c,
                ChatId::Channel(target.channel_id),
                i64::from(post_id),
            );
        }
        return;
    }
    match action {
        DiscussionAction::Search(query) => return search::start(c, query),
        DiscussionAction::MoreMatches(query) => return search::more(c, &query),
        DiscussionAction::ShowMatch(id) => return search::open(c, id),
        _ => {}
    }
    if session.pending.is_some() {
        return;
    }
    let Some(endpoint) = session.endpoint else {
        if matches!(action, DiscussionAction::Refresh) {
            locate(c, target);
        }
        return;
    };
    let immediate = match &action {
        DiscussionAction::Send(_) => true,
        DiscussionAction::SendRich { delivery_mode, .. } => delivery_mode.schedule_date().is_none(),
        _ => false,
    };
    if immediate && let Some(reason) = super::slow_mode::restriction(c, endpoint.group_chat()) {
        fail(c, reason);
        return;
    }
    let (parent, quote) = selection(&action);
    if let Some(parent) = parent
        && (session.removed.contains(&parent)
            || i32::try_from(parent)
                .ok()
                .is_none_or(|id| id <= 0 || !sync::available(c, endpoint.group_chat(), id)))
    {
        fail(
            c,
            "This comment is unavailable. Cancel the reply or choose another comment.".into(),
        );
        return;
    }
    if let Some(quote) = quote {
        let group = endpoint.group_chat();
        if parent
            .and_then(|id| session.view.message(group, id))
            .is_none()
            || super::quoted_reply::validate_local(c, group, parent, quote).is_err()
        {
            fail(c, super::quoted_reply::CHANGED.into());
            return;
        }
    }
    match action {
        DiscussionAction::Refresh => refresh(c, endpoint),
        DiscussionAction::Latest => load_page(c, endpoint, PageSpan::Latest),
        DiscussionAction::ShowReply(id) => {
            if let Ok(message) = i32::try_from(id)
                && message > 0
                && !session.view.messages.iter().any(|m| m.id == id)
            {
                if session.removed.contains(&id)
                    || !sync::available(c, endpoint.group_chat(), message)
                {
                    fail(c, unavailable(false));
                } else {
                    load_page(c, endpoint, PageSpan::Around(message));
                }
            }
        }
        DiscussionAction::Older if session.view.has_older => {
            if let Some(first) = cursor(session.view.messages.first()) {
                load_page(c, endpoint, PageSpan::Before(first));
            }
        }
        DiscussionAction::Newer if session.view.has_newer => refresh(c, endpoint),
        DiscussionAction::Send(text) => {
            let parsed = crate::parse_markdown(&text);
            if let Some(mut rpc) = endpoint.send_comment(
                super::discussion_peer::CommentSubmission {
                    text: &parsed.text,
                    entities: parsed.entities,
                    reply_to_id: None,
                    quote: None,
                    delivery_mode: crate::SendDeliveryMode::Normal,
                    random_id: random_i64(),
                },
                |uid| c.input_user_for(uid),
            ) {
                rpc.send_as = super::send_as::input_peer_for(c, ChatId::Channel(endpoint.group_id));
                request(c, &rpc, Request::Send(rpc.random_id));
            }
        }
        DiscussionAction::SendRich {
            text,
            entities,
            reply_to_id,
            quote,
            preview,
            delivery_mode,
        } => {
            let preview = preview.checked(&text, &entities);
            if let Some(mut rpc) = endpoint.send_comment(
                super::discussion_peer::CommentSubmission {
                    text: &text,
                    entities,
                    reply_to_id,
                    quote,
                    delivery_mode,
                    random_id: random_i64(),
                },
                |uid| c.input_user_for(uid),
            ) {
                rpc.send_as = super::send_as::input_peer_for(c, ChatId::Channel(endpoint.group_id));
                use super::text_request::TextRequest;
                let sent = Request::Send(rpc.random_id);
                match TextRequest::new(rpc, preview) {
                    TextRequest::Plain(rpc) => request(c, &rpc, sent),
                    TextRequest::Preview(rpc) => request(c, &rpc, sent),
                }
            }
        }
        DiscussionAction::OpenAlbum { reply } if endpoint.posting == Posting::Allowed => {
            super::album_composer::open_discussion(c, endpoint, reply);
        }
        DiscussionAction::SendAttachment {
            options,
            file_name,
            mime_type,
            bytes,
            caption,
        } if endpoint.posting == Posting::Allowed => {
            let reply =
                transfers::UploadReplyOptions::new(c, options, |id| endpoint.upload_reply_ids(id));
            transfers::handle_send_attachment_with_reply(
                c,
                endpoint.group_chat(),
                file_name,
                mime_type,
                bytes,
                caption,
                reply,
            );
        }
        DiscussionAction::SendRoundVideo(mut video) if endpoint.posting == Posting::Allowed => {
            let reply = transfers::UploadReplyOptions::new(c, video.take_options(), |id| {
                endpoint.upload_reply_ids(id)
            });
            super::voice_recorder::enqueue_round_video(c, endpoint.group_chat(), *video, reply);
        }
        DiscussionAction::SendVoice { reply_to_id } if endpoint.posting == Posting::Allowed => {
            let options = crate::AttachmentOptions {
                delivery: crate::SendDeliveryMode::Normal,
                kind: crate::AttachmentKind::Media,
                reply: reply_to_id.map(|message_id| crate::AttachmentReply {
                    message_id,
                    quote: None,
                }),
            };
            voice_comment(c, endpoint, options);
        }
        DiscussionAction::SendVoiceWithOptions(options) if endpoint.posting == Posting::Allowed => {
            voice_comment(c, endpoint, options);
        }
        DiscussionAction::SendExistingDocument {
            doc_id,
            access_hash,
            file_reference,
            reply_to_id,
        } if endpoint.posting == Posting::Allowed => {
            expressions::handle_send_existing_document_with_reply(
                c,
                endpoint.group_chat(),
                doc_id,
                access_hash,
                file_reference,
                endpoint.reply_header(reply_to_id),
            );
        }
        DiscussionAction::JoinGroup if endpoint.posting == Posting::AfterJoining => {
            let rpc = functions::channels::JoinChannel {
                for_news: false,
                channel: endpoint.input_channel(),
            };
            request(c, &rpc, Request::JoinGroup);
        }
        _ => {}
    }
}

fn voice_comment(
    c: &mut TelegramClient,
    endpoint: DiscussionPeer,
    options: crate::AttachmentOptions,
) {
    if options.delivery.schedule_date().is_some() {
        fail(c, "Choose immediate delivery for a voice comment.".into());
        return;
    }
    let reply = transfers::UploadReplyOptions::new(c, options, |id| endpoint.upload_reply_ids(id));
    super::voice_recorder::upload(c, endpoint.group_chat(), reply);
}

fn open(c: &mut TelegramClient, target: DiscussionTarget) {
    begin(c, target, None);
    locate(c, target);
}

fn begin(c: &mut TelegramClient, target: DiscussionTarget, alert: Option<crate::NotificationLink>) {
    close(c);
    let channel = ChatId::Channel(target.channel_id);
    let (post_preview, root_messages, comments) = target.post_id.map_or_else(
        || (None, Vec::new(), None),
        |id| {
            let Some(list) = c.messages.get(&channel.stable_key()) else {
                return (None, Vec::new(), None);
            };
            let Some(post) = list.iter().find(|msg| msg.id == i64::from(id)) else {
                return (None, Vec::new(), None);
            };
            let mut grouped = if let Some(gid) = post.grouped_id {
                list.iter()
                    .filter(|m| m.grouped_id == Some(gid))
                    .cloned()
                    .collect()
            } else {
                vec![post.clone()]
            };
            for msg in &mut grouped {
                msg.comments = None;
            }
            (Some(message_preview(post)), grouped, post.comments)
        },
    );
    let root_chat = (!root_messages.is_empty()).then_some(channel);
    let group = comments.map(|info| GroupCard::known(c, info.group_id));
    let (title, avatar_bytes) = group.map_or_else(Default::default, |g| (g.title, g.avatar));
    c.discussion = Some(Session {
        view: Arc::new(Discussion {
            target,
            group_chat: comments.map(|info| ChatId::Channel(info.group_id)),
            root_chat,
            root_id: None,
            title,
            avatar_bytes,
            post: post_preview,
            root_messages,
            messages: Vec::new(),
            total: comments.map_or(0, |info| info.count as usize),
            has_older: false,
            has_newer: false,
            posting: Posting::Unknown,
            status: DiscussionStatus::Loading,
            search: None,
            search_focus: None,
            sent: 0,
        }),
        endpoint: None,
        pending: None,
        removed: HashSet::new(),
        alert,
    });
}

/// Asks Telegram for the group and for the root of the thread. The open page stays as it is.
fn locate(c: &mut TelegramClient, target: DiscussionTarget) {
    let channel = ChatId::Channel(target.channel_id);
    match target.post_id {
        Some(msg_id) => {
            let info = counter(c, target).copied();
            let (Some(peer), Some(info)) = (c.input_peer_for(channel), info) else {
                fail(c, "Comments are unavailable for this post.".into());
                return;
            };
            request(
                c,
                &functions::messages::GetDiscussionMessage { peer, msg_id },
                Request::Forward(info),
            );
        }
        None => {
            let Some(channel) = c.input_channel_for(target.channel_id) else {
                fail(c, crate::updates::CHANNEL_UNAVAILABLE.to_owned());
                return;
            };
            request(
                c,
                &functions::channels::GetFullChannel { channel },
                Request::Group,
            );
        }
    }
}

/// What the header shows of the linked group.
struct GroupCard {
    title: String,
    avatar: Option<SharedBytes>,
}

impl GroupCard {
    /// The group as far as this client knows it.
    fn known(c: &TelegramClient, group_id: i64) -> Self {
        let key = ChatId::Channel(group_id).stable_key();
        let record = c.chats.get(&group_id);
        let avatar = c
            .avatar_cache
            .get(&key)
            .or_else(|| c.dialogs.get(&key)?.avatar_bytes.as_ref())
            .cloned()
            .or_else(|| expand_stripped_jpeg(record?.stripped_thumb.as_deref()?));
        Self {
            title: record.map_or_else(String::new, |group| group.title.clone()),
            avatar,
        }
    }
}

pub(super) fn open_alert(
    c: &mut TelegramClient,
    target: DiscussionTarget,
    endpoint: DiscussionPeer,
    chats: &[enums::Chat],
    forward: &enums::Message,
    link: crate::NotificationLink,
) {
    begin(c, target, Some(link));
    if resolve(c, endpoint, chats, Some(forward)).is_none() {
        fail(c, "This comment thread is unavailable.".into());
    }
}

fn cursor(message: Option<&ChatMessage>) -> Option<i32> {
    i32::try_from(message?.id).ok()
}

/// Goes on from the last loaded message, or looks for messages newer than the last page.
fn refresh(c: &mut TelegramClient, endpoint: DiscussionPeer) {
    let Some(session) = &c.discussion else { return };
    if let Some(crate::NotificationLink {
        target: crate::notification_link::Target::Message { id, .. },
        ..
    }) = session.alert
    {
        load_page(c, endpoint, PageSpan::Around(id));
        return;
    }
    let span = match cursor(session.view.messages.last()) {
        None => endpoint.opening(),
        Some(last) if session.view.has_newer => PageSpan::After(last),
        Some(_) => PageSpan::Latest,
    };
    load_page(c, endpoint, span);
}

fn load_page(c: &mut TelegramClient, endpoint: DiscussionPeer, span: PageSpan) {
    let kind = Request::Page(span);
    if let Some(rpc) = endpoint.replies(span) {
        request(c, &rpc, kind);
    } else {
        let peer = endpoint.peer();
        let (offset_id, add_offset) = offsets(span);
        request(
            c,
            &functions::messages::GetHistory {
                peer,
                offset_id,
                offset_date: 0,
                add_offset,
                limit: PAGE_SIZE,
                max_id: 0,
                min_id: 0,
                hash: 0,
            },
            kind,
        );
    }
}

fn unavailable(from_alert: bool) -> String {
    if from_alert {
        "This comment is unavailable.".into()
    } else {
        "The quoted message is unavailable.".into()
    }
}

pub(super) fn on_result(c: &mut TelegramClient, kind: Request, body: &[u8], now_ms: u64) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    session.pending = None;
    let target = session.view.target;
    let result = match kind {
        Request::Group => types::messages::ChatFull::from_bytes(body)
            .ok()
            .and_then(|full| {
                sync::ingest_users_chats(c, &full.users, &full.chats);
                resolve(
                    c,
                    DiscussionPeer::from_channel(target.channel_id, &full)?,
                    &full.chats,
                    None,
                )
            }),
        Request::Forward(info) => types::messages::DiscussionMessage::from_bytes(body)
            .ok()
            .and_then(|result| {
                sync::ingest_users_chats(c, &result.users, &result.chats);
                let endpoint = DiscussionPeer::from_forward(info, &result)?;
                let forwarded_root = result.messages.last().cloned();
                resolve(c, endpoint, &result.chats, forwarded_root.as_ref())
            }),
        Request::Page(span) => {
            let result = apply_page(c, body, span);
            if result.is_none() && matches!(span, PageSpan::Around(_)) {
                let from_alert = c.discussion.as_mut().and_then(|s| s.alert.take()).is_some();
                fail(c, unavailable(from_alert));
                return;
            }
            result
        }
        Request::Send(random_id) => {
            let Some(endpoint) = session.endpoint else {
                return;
            };
            let unconfirmed = "Telegram did not confirm the message. Refresh before retrying.";
            let Ok(updates) = enums::Updates::from_bytes(body) else {
                fail(c, unconfirmed.into());
                return;
            };
            if !messaging::has_receipt(&updates, random_id) {
                sync::process_updates(c, updates, now_ms);
                fail(c, unconfirmed.into());
                return;
            }
            Arc::make_mut(&mut session.view).sent += 1;
            sync::process_updates(c, updates, now_ms);
            load_page(c, endpoint, PageSpan::Latest);
            Some(())
        }
        Request::JoinGroup => {
            if let Ok(updates) = enums::Updates::from_bytes(body) {
                sync::process_updates(c, updates, now_ms);
            }
            locate(c, target);
            Some(())
        }
    };
    if result.is_none() {
        fail(
            c,
            "This discussion is unavailable. The group or post may no longer be accessible.".into(),
        );
    }
}

fn resolve(
    c: &mut TelegramClient,
    endpoint: DiscussionPeer,
    chats: &[enums::Chat],
    forwarded_root: Option<&enums::Message>,
) -> Option<()> {
    let group_title = DiscussionPeer::group(endpoint.group_id, chats)?
        .title
        .clone();
    let group_chat = endpoint.group_chat();
    sync::queue_peer_avatar(c, group_chat);
    let avatar = GroupCard::known(c, endpoint.group_id).avatar;
    let now = unix_time_secs() as i32;
    let fallback_root = if c
        .discussion
        .as_ref()
        .is_some_and(|s| s.view.root_messages.is_empty())
        && let Some(raw) = forwarded_root
        && let Some(mut extracted) = crate::client::sync::visible_message(c, raw, now)
    {
        super::chat_settings::record_own_protection(c, &extracted);
        sync::register_extracted_media(c, &mut extracted);
        extracted.message.comments = None;
        Some(extracted.message)
    } else {
        None
    };

    let session = c.discussion.as_mut()?;
    if session
        .endpoint
        .is_some_and(|old| old.group_id != endpoint.group_id || old.root != endpoint.root)
    {
        search::start(c, crate::ChatQuery::default());
    }
    let session = c.discussion.as_mut()?;
    if session.view.group_chat != Some(group_chat) {
        session.removed.clear();
    }
    if endpoint
        .root
        .is_some_and(|root| session.removed.contains(&i64::from(root)))
    {
        close(c);
        return None;
    }
    session.endpoint = Some(endpoint);
    let view = Arc::make_mut(&mut session.view);
    view.group_chat = Some(group_chat);
    view.root_id = endpoint.root;
    view.title = group_title;
    view.avatar_bytes = avatar;
    view.posting = endpoint.posting;
    if let Some(root_msg) = fallback_root {
        if view.post.is_none() {
            view.post = Some(message_preview(&root_msg));
        }
        view.root_chat = Some(group_chat);
        view.root_messages.push(root_msg);
    }
    refresh(c, endpoint);
    Some(())
}

fn apply_page(c: &mut TelegramClient, body: &[u8], span: PageSpan) -> Option<()> {
    let (messages, chats, users, count) = match enums::messages::Messages::from_bytes(body).ok()? {
        enums::messages::Messages::Messages(m) => {
            let count = m.messages.len();
            (m.messages, m.chats, m.users, count)
        }
        enums::messages::Messages::Slice(m) => {
            (m.messages, m.chats, m.users, m.count.max(0) as usize)
        }
        enums::messages::Messages::ChannelMessages(m) => {
            (m.messages, m.chats, m.users, m.count.max(0) as usize)
        }
        enums::messages::Messages::NotModified(_) => return None,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let endpoint = c.discussion.as_ref()?.endpoint?;
    let now = unix_time_secs() as i32;

    let mut count = count;
    let mut page = Vec::with_capacity(messages.len());
    for msg in &messages {
        if matches!(span, PageSpan::Around(_)) && !endpoint.contains(msg) {
            continue;
        }
        let Some(mut extracted) = crate::client::sync::visible_message(c, msg, now) else {
            continue;
        };
        let Ok(id) = i32::try_from(extracted.message.id) else {
            continue;
        };
        if extracted.chat != endpoint.group_chat() || Some(id) == endpoint.root || id <= 0 {
            continue;
        }
        let removed = &c.discussion.as_ref()?.removed;
        if removed.contains(&extracted.message.id) {
            count = count.saturating_sub(1);
            continue;
        }
        clear_removed_parent(&mut extracted.message, |parent| removed.contains(&parent));
        super::chat_settings::record_own_protection(c, &extracted);
        if let enums::Message::Message(m) = msg {
            if let Some(wp_id) = pending_webpage_id(m.media.as_ref()) {
                c.pending_webpages
                    .entry(wp_id)
                    .or_default()
                    .push((extracted.chat, extracted.message.id));
            }
            if let Some(enums::MessageMedia::WebPage(wp)) = m.media.as_ref()
                && let enums::WebPage::WebPage(page) = &wp.webpage
            {
                super::instant_view::cache_webpage(c, page);
            }
        }
        sync::register_extracted_media(c, &mut extracted);
        if let Some(prev) = c
            .discussion
            .as_ref()
            .and_then(|s| {
                s.view
                    .messages
                    .iter()
                    .find(|m| m.id == extracted.message.id)
            })
            .and_then(|m| m.attachment.clone())
        {
            messaging::preserve_local_bytes(&mut extracted.message.attachment, Some(prev));
        }
        page.push(extracted.message);
    }

    if let PageSpan::Around(id) = span
        && !page.iter().any(|row| row.id == i64::from(id))
    {
        return None;
    }
    let session = c.discussion.as_mut()?;
    let view = Arc::make_mut(&mut session.view);
    view.merge_page(page, span, count);
    let target = view.target;
    if let PageSpan::Around(id) = span
        && let Some(link) = session.alert.take()
    {
        view.search_focus = Some(i64::from(id));
        super::notifications::thread::opened(c, link);
    }
    if let Some(info) = counter(c, target) {
        info.count = count.min(u32::MAX as usize) as u32;
    }
    c.mark_dirty_slices(DirtySlices::DISCUSSION.union(DirtySlices::MESSAGES));
    Some(())
}

pub(super) fn on_message(
    c: &mut TelegramClient,
    raw: &enums::Message,
    item: &ChatMessage,
    origin: messaging::MessageOrigin,
) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let Some(endpoint) = session.endpoint.filter(|ep| ep.contains(raw)) else {
        return;
    };
    if item.id <= 0
        || session.removed.contains(&item.id)
        || endpoint.root.is_some_and(|root| i64::from(root) == item.id)
    {
        return;
    }
    let position = session
        .view
        .messages
        .binary_search_by_key(&item.id, |row| row.id);
    if position.is_err() && origin == messaging::MessageOrigin::History {
        return;
    }
    let mut row = item.clone();
    clear_removed_parent(&mut row, |parent| session.removed.contains(&parent));
    let view = Arc::make_mut(&mut session.view);
    match position {
        Ok(index) => {
            let prev = view.messages[index].attachment.clone();
            messaging::preserve_local_bytes(&mut row.attachment, prev);
            view.messages[index] = row;
        }
        Err(index) => {
            // A run that ends early gets this message with its page.
            if index < view.messages.len() || !view.has_newer {
                view.messages.insert(index, row);
            }
            view.total += 1;
            let target = view.target;
            if let Some(info) = counter(c, target) {
                info.count = info.count.saturating_add(1);
            }
        }
    }
    if let Some(session) = &mut c.discussion {
        Arc::make_mut(&mut session.view).resolve_reply_previews();
    }
    c.mark_dirty_slices(DirtySlices::DISCUSSION);
}

pub(super) fn on_media_sent(c: &mut TelegramClient, chat: ChatId) {
    let Some(endpoint) = c
        .discussion
        .as_ref()
        .and_then(|s| s.endpoint)
        .filter(|ep| ep.group_chat() == chat)
    else {
        return;
    };
    if let Some(session) = &mut c.discussion {
        Arc::make_mut(&mut session.view).sent += 1;
        if session.pending.is_none() {
            load_page(c, endpoint, PageSpan::Latest);
        }
    }
}

pub(super) fn remember_deleted(
    c: &mut TelegramClient,
    channel_id: i64,
    ids: impl Iterator<Item = i64>,
) {
    if let Some(session) = &mut c.discussion
        && session.view.group_chat == Some(ChatId::Channel(channel_id))
    {
        session.removed.extend(ids.filter(|&id| id > 0));
    }
}

fn clear_removed_parent(row: &mut ChatMessage, deleted: impl Fn(i64) -> bool) -> bool {
    // A quote from another chat can share its numeric id with a deleted comment.
    if row.reply_to_id.is_some_and(deleted)
        && row
            .reply_preview
            .as_ref()
            .is_none_or(|reply| reply.source.is_none())
    {
        row.reply_to_id = None;
        row.reply_preview = None;
        return true;
    }
    false
}

pub(super) fn on_delete(c: &mut TelegramClient, channel_id: i64, removed: impl Fn(i64) -> bool) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let target = session.view.target;
    if channel_id == target.channel_id && target.post_id.is_some_and(|id| removed(i64::from(id))) {
        close(c);
        return;
    }
    let Some(endpoint) = session.endpoint.filter(|e| e.group_id == channel_id) else {
        return;
    };
    if endpoint.root.is_some_and(|id| removed(i64::from(id))) {
        close(c);
        return;
    }
    remove_comments(c, removed);
}

pub(crate) fn on_local_delete(c: &mut TelegramClient, chat: ChatId, message_ids: &[i64]) {
    if let ChatId::Channel(channel_id) = chat {
        remember_deleted(c, channel_id, message_ids.iter().copied());
        on_delete(c, channel_id, |id| message_ids.contains(&id));
    }
}

fn remove_comments(c: &mut TelegramClient, deleted: impl Fn(i64) -> bool) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let view = Arc::make_mut(&mut session.view);
    let target = view.target;
    let mut changed = false;
    if let Some(pending) = session.pending
        && let Some(PendingRpc::Discussion(Request::Page(PageSpan::Around(id)))) =
            c.pending_rpcs.get(&pending)
        && deleted(i64::from(*id))
    {
        c.pending_rpcs.remove(&pending);
        session.pending = None;
        view.status = DiscussionStatus::Failed(unavailable(session.alert.take().is_some()));
        changed = true;
    }
    // Notification jumps set focus even when the search pane has never opened.
    if view.search_focus.is_some_and(&deleted) {
        view.search_focus = None;
        changed = true;
    }
    let mut outside_window = 0;
    if let Some(search) = &mut view.search {
        let before = search.hits.len();
        Arc::make_mut(&mut search.hits).retain(|hit| {
            if !deleted(hit.message_id) {
                return true;
            }
            if view
                .messages
                .binary_search_by_key(&hit.message_id, |row| row.id)
                .is_err()
            {
                outside_window += 1;
            }
            false
        });
        let matches_removed = before - search.hits.len();
        search.total_count = search.total_count.saturating_sub(matches_removed as u32);
        changed |= matches_removed > 0;
        c.pending_rpcs.retain(|_, rpc| {
            if let PendingRpc::DiscussionSearch(search::Request::Context(id)) = rpc
                && deleted(i64::from(*id))
            {
                search.phase = crate::model::SearchPhase::Ready;
                changed = true;
                return false;
            }
            true
        });
    }
    let before = view.messages.len();
    view.messages.retain_mut(|m| {
        if deleted(m.id) {
            return false;
        }
        changed |= clear_removed_parent(m, &deleted);
        true
    });
    let known = before - view.messages.len() + outside_window;
    if known > 0 {
        view.total = view.total.saturating_sub(known).max(view.messages.len());
        if let Some(info) = counter(c, target) {
            info.count = info.count.saturating_sub(known as u32);
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
    if changed || known > 0 {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(crate) fn on_avatar_loaded(c: &mut TelegramClient, chat: ChatId, bytes: &SharedBytes) -> bool {
    let Some(session) = &mut c.discussion else {
        return false;
    };
    if session.view.group_chat != Some(chat) {
        return false;
    }
    Arc::make_mut(&mut session.view).avatar_bytes = Some(bytes.clone());
    true
}

pub(crate) fn find_message(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<&ChatMessage> {
    c.discussion.as_ref()?.view.message(chat, message_id)
}

pub(super) fn contains_quote(c: &TelegramClient, selection: &crate::SelectedQuote) -> bool {
    c.discussion
        .as_ref()
        .is_some_and(|session| session.view.contains_quote(selection))
}

// Keep just the validated row for submission and retry. A group outside the
// dialog list must not gain a dialog, unread count or history cursor here.
pub(super) fn retain_quote(c: &mut TelegramClient, selection: &crate::SelectedQuote) {
    let Some(session) = &c.discussion else { return };
    let id = i64::from(selection.message_id);
    let Some(row) = session.view.message(selection.source, id) else {
        return;
    };
    let rows = c.messages.entry(selection.source.stable_key()).or_default();
    if !rows.iter().any(|existing| existing.id == id) {
        let index = rows.partition_point(|existing| (existing.date, existing.id) < (row.date, id));
        rows.insert(index, row.clone());
    }
}

pub(crate) fn for_message_mut(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    mut f: impl FnMut(&mut ChatMessage),
) -> bool {
    let Some(session) = &mut c.discussion else {
        return false;
    };
    let matches_group = session.view.group_chat == Some(chat);
    let root_chat = session
        .view
        .root_chat
        .unwrap_or(ChatId::Channel(session.view.target.channel_id));
    let matches_root = root_chat == chat;
    if !matches_group && !matches_root {
        return false;
    }
    let has_in_messages = matches_group && session.view.messages.iter().any(|m| m.id == message_id);
    let has_in_root = matches_root
        && session
            .view
            .root_messages
            .iter()
            .any(|m| m.id == message_id);
    if !has_in_messages && !has_in_root {
        return false;
    }
    let view = Arc::make_mut(&mut session.view);
    let mut touched = false;
    if has_in_messages && let Some(msg) = view.messages.iter_mut().find(|m| m.id == message_id) {
        f(msg);
        touched = true;
    }
    if has_in_root && let Some(msg) = view.root_messages.iter_mut().find(|m| m.id == message_id) {
        f(msg);
        touched = true;
    }
    touched
}

pub(crate) fn sync_chat_protection(
    c: &mut TelegramClient,
    chat: ChatId,
    protection: super::chat_settings::ContentProtection,
) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let chat_protected = protection == super::chat_settings::ContentProtection::Protected;
    let key = chat.stable_key();
    let matches_group = session.view.group_chat == Some(chat);
    let root_chat = session
        .view
        .root_chat
        .unwrap_or(ChatId::Channel(session.view.target.channel_id));
    let matches_root = root_chat == chat;
    if !matches_group && !matches_root {
        return;
    }
    let view = Arc::make_mut(&mut session.view);
    let mut changed = false;
    if matches_group {
        for msg in &mut view.messages {
            let effective = chat_protected
                || msg.is_service
                || c.individually_protected_messages.contains(&(key, msg.id));
            if msg.protected != effective {
                msg.protected = effective;
                changed = true;
            }
        }
    }
    if matches_root {
        for msg in &mut view.root_messages {
            let effective = chat_protected
                || msg.is_service
                || c.individually_protected_messages.contains(&(key, msg.id));
            if msg.protected != effective {
                msg.protected = effective;
                changed = true;
            }
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(crate) fn on_message_edited(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    text: &str,
    entities: &[TextSpan],
) {
    if for_message_mut(c, chat, message_id, |msg| {
        text.clone_into(&mut msg.text);
        entities.clone_into(&mut msg.entities);
        msg.edited = true;
    }) {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(crate) fn on_local_reaction(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    reaction: &crate::ReactionKind,
    label: &str,
) {
    if for_message_mut(c, chat, message_id, |msg| {
        super::reactions::toggle_reaction_list(&mut msg.reactions, reaction, label);
    }) {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(crate) fn on_remote_reactions(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    reactions: &[MessageReaction],
) {
    if for_message_mut(c, chat, message_id, |msg| {
        reactions.clone_into(&mut msg.reactions);
    }) {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(crate) fn fact_check_hash(c: &TelegramClient, chat: ChatId, message_id: i64) -> Option<i64> {
    let session = c.discussion.as_ref()?;
    let matches_group = session.view.group_chat == Some(chat);
    let root_chat = session
        .view
        .root_chat
        .unwrap_or(ChatId::Channel(session.view.target.channel_id));
    let matches_root = root_chat == chat || matches_group;
    if !matches_group && !matches_root {
        return None;
    }
    if matches_group && let Some(msg) = session.view.messages.iter().find(|m| m.id == message_id) {
        return msg.fact_check.as_ref().map(|fc| fc.hash);
    }
    if matches_root
        && let Some(msg) = session
            .view
            .root_messages
            .iter()
            .find(|m| m.id == message_id)
    {
        return msg.fact_check.as_ref().map(|fc| fc.hash);
    }
    None
}

pub(crate) fn mutate_fact_check(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    f: &mut impl FnMut(&mut crate::MessageFactCheck),
) -> bool {
    let mut found = false;
    if for_message_mut(c, chat, message_id, |msg| {
        if let Some(fc) = msg.fact_check.as_mut() {
            f(fc);
            found = true;
        }
    }) && found
    {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
        return true;
    }
    false
}

pub(crate) fn replace_fact_check(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    updated: Option<crate::MessageFactCheck>,
) {
    if for_message_mut(c, chat, message_id, |msg| {
        msg.fact_check.clone_from(&updated);
    }) {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

pub(crate) fn on_fact_check_disconnected(c: &mut TelegramClient) -> bool {
    let Some(session) = &mut c.discussion else {
        return false;
    };
    let has_loading = session
        .view
        .messages
        .iter()
        .chain(session.view.root_messages.iter())
        .any(|m| m.fact_check.as_ref().is_some_and(|fc| fc.loading));
    if !has_loading {
        return false;
    }
    let view = Arc::make_mut(&mut session.view);
    for msg in view
        .messages
        .iter_mut()
        .chain(view.root_messages.iter_mut())
    {
        if let Some(fc) = msg.fact_check.as_mut()
            && fc.loading
        {
            fc.loading = false;
            fc.error = Some("Disconnected from Telegram".into());
        }
    }
    true
}

pub(crate) fn on_poll_update(c: &mut TelegramClient, update: &types::UpdateMessagePoll) -> bool {
    let Some(session) = &mut c.discussion else {
        return false;
    };
    let matches_any = session
        .view
        .messages
        .iter()
        .chain(session.view.root_messages.iter())
        .any(|m| {
            matches!(
                m.attachment,
                Some(MessageAttachment::Poll { poll_id, .. }) if poll_id == update.poll_id
            )
        });
    if !matches_any {
        return false;
    }
    let view = Arc::make_mut(&mut session.view);
    let mut updated = false;
    for msg in view
        .messages
        .iter_mut()
        .chain(view.root_messages.iter_mut())
    {
        if !matches!(
            msg.attachment,
            Some(MessageAttachment::Poll { poll_id, .. }) if poll_id == update.poll_id
        ) {
            continue;
        }
        if let Some(ref poll) = update.poll {
            let existing_attached = match &msg.attachment {
                Some(MessageAttachment::Poll { attached_media, .. }) => {
                    attached_media.as_deref().cloned()
                }
                _ => None,
            };
            msg.attachment = Some(build_poll_attachment(
                poll,
                &update.results,
                existing_attached,
            ));
            updated = true;
        } else if let Some(MessageAttachment::Poll {
            ref mut options,
            ref mut total_voters,
            ref mut solution,
            ref mut solution_entities,
            ref mut solution_media,
            ..
        }) = msg.attachment
        {
            if let Some(total) = update.results.total_voters {
                *total_voters = total;
            }
            if let Some(ref sol) = update.results.solution
                && !sol.is_empty()
            {
                *solution = Some(sol.clone());
                *solution_entities = update
                    .results
                    .solution_entities
                    .as_deref()
                    .map_or_else(Vec::new, |ents| crate::updates::parse_entities(sol, ents));
            }
            if let Some(ref media) = update.results.solution_media {
                *solution_media =
                    crate::updates::extract_poll_embedded_media(media.as_ref()).map(Box::new);
            }
            if let Some(ref res_list) = update.results.results {
                for opt in options.iter_mut() {
                    if let Some(tally) = res_list.iter().find(|v| v.option == opt.option) {
                        opt.voters = tally.voters;
                        opt.chosen = tally.chosen;
                        opt.correct = tally.correct;
                    }
                }
            }
            updated = true;
        }
    }
    if updated {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
    updated
}

pub(super) fn snapshot_with_voice(c: &TelegramClient) -> Option<Arc<Discussion>> {
    let view = &c.discussion.as_ref()?.view;
    let Some((play_chat, play_msg, progress)) = c.voice_player.state() else {
        return Some(Arc::clone(view));
    };
    let matches_group = view.group_chat == Some(play_chat);
    let matches_channel = ChatId::Channel(view.target.channel_id) == play_chat;
    if !matches_group && !matches_channel {
        return Some(Arc::clone(view));
    }
    let in_msgs = matches_group && view.messages.iter().any(|m| m.id == play_msg);
    let in_root = view.root_messages.iter().any(|m| m.id == play_msg);
    if !in_msgs && !in_root {
        return Some(Arc::clone(view));
    }
    let mut cloned = (**view).clone();
    for msg in cloned
        .messages
        .iter_mut()
        .chain(cloned.root_messages.iter_mut())
    {
        if msg.id == play_msg
            && let Some(MessageAttachment::VoiceNote {
                ref mut playing,
                progress: ref mut prog,
                ..
            }) = msg.attachment
        {
            *playing = c.voice_player.is_playing();
            *prog = progress;
        }
    }
    Some(Arc::new(cloned))
}

fn counter(c: &mut TelegramClient, target: DiscussionTarget) -> Option<&mut PostComments> {
    let post_id = target.post_id?;
    c.messages
        .get_mut(&ChatId::Channel(target.channel_id).stable_key())?
        .iter_mut()
        .find(|msg| msg.id == i64::from(post_id))?
        .comments
        .as_mut()
}

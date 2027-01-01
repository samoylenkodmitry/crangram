//! Telegram's regional age check. The bot event only requests a fresh server decision.
use crangram_tl::{
    TlDeserialize,
    api::{
        enums::{self, JsonValue, help::AppConfig},
        functions, types,
    },
};

use super::{PendingRpc, TelegramClient, mini_apps, sync, tracked_rpc};
use crate::{AgeCheck as State, AuthStage, ChatId, DirtySlices};

pub(crate) enum Request {
    Config,
    Profile(ChatId),
    Content(ChatId, i64),
    Message(ChatId, i64, Vec<types::JsonObjectValue>),
    Resolve(String),
    Open(mini_apps::PendingMiniAppLaunch),
}

pub(super) fn observe(c: &mut TelegramClient, users: &[enums::User], chats: &[enums::Chat]) {
    for user in users {
        if let enums::User::User(row) = user {
            record(
                c,
                ChatId::User(row.id),
                row.min,
                row.restriction_reason.as_deref(),
            );
        }
    }
    for chat in chats {
        if let enums::Chat::Channel(row) = chat {
            record(
                c,
                ChatId::Channel(row.id),
                row.min,
                row.restriction_reason.as_deref(),
            );
        }
    }
}

fn record(
    c: &mut TelegramClient,
    chat: ChatId,
    partial: bool,
    reasons: Option<&[types::RestrictionReason]>,
) {
    let Some(reasons) = reasons.filter(|list| !list.is_empty()) else {
        // A min peer omits fields that are still valid on the full peer.
        if !partial {
            c.restricted_peers.remove(&chat);
        }
        return;
    };
    if c.restricted_peers
        .get(&chat)
        .is_some_and(|previous| previous == reasons)
    {
        return;
    }
    c.restricted_peers.insert(chat, reasons.to_vec());
    if c.chat_info.as_ref().is_some_and(|info| info.chat == chat) {
        super::chat_info::handle_close_chat_info(c);
    }
    if super::discussion::includes(c, chat) {
        super::discussion::close(c);
    }
    let key = chat.stable_key();
    if c.peek_chat == Some(chat) {
        sync::clear_peek(c);
    }
    if c.active_chat == Some(chat) {
        c.in_chat_search = None;
        super::checkout::dismiss(c);
        super::ephemeral_media::handle_close(c);
    }
    c.covered_messages.retain(|(peer, _), _| *peer != chat);
    c.ephemeral_downloads.retain(|(owner, _), _| *owner != key);
    super::pinned::clear_chat(c, key);
    super::stories::live::restrict(c, chat);
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.preview.clear();
        dialog.preview_thumb_bytes = None;
    }
    c.search_results.retain(|dialog| dialog.id != chat);
    if c.dialog_search.hits.iter().any(|hit| hit.dialog.id == chat) {
        std::sync::Arc::make_mut(&mut c.dialog_search.hits).retain(|hit| hit.dialog.id != chat);
    }
    let ids: Vec<_> = c
        .message_media_ids
        .keys()
        .filter_map(|&(owner, id)| (owner == key).then_some(id))
        .collect();
    for id in ids {
        sync::invalidate_replaced_media(c, chat, id, None);
        c.message_media_ids.remove(&(key, id));
    }
    super::downloads::restore::forget(c, |owner, _| owner == chat);
    c.transcribe_translate
        .evict_matching(|owner, _| owner == chat);
    if let Some(rows) = c.messages.get_mut(&key) {
        rows.retain(|row| !row.is_service);
        for row in rows
            .iter_mut()
            .filter(|row| super::history_cleanup::is_cloud_row(row))
        {
            row.text.clear();
            row.entities.clear();
            row.attachment = Some(crate::MessageAttachment::Restricted);
            row.protected = true;
            row.reply_preview = None;
            row.reply_to_id = None;
            row.forwarded_from = None;
            row.forwarded_from_chat = None;
            row.comments = None;
            row.fact_check = None;
            row.post_author = None;
            row.grouped_id = None;
            row.reactions.clear();
        }
    }
    c.mark_dirty();
}

fn set(c: &mut TelegramClient, state: State) {
    c.mini_apps.age_check = state;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn request(c: &mut TelegramClient, query: &impl crangram_tl::TlFunction, request: Request) {
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        query,
        PendingRpc::AgeCheck(request),
    )
    .is_err()
    {
        set(c, State::Unavailable);
    } else {
        set(c, State::Checking);
    }
}

pub(super) fn start(c: &mut TelegramClient) {
    if c.mini_apps.launching
        || c.mini_apps.active_session.is_some()
        || c.mini_apps.permission_prompt.is_some()
        || !c.app_lock.visible()
        || !matches!(c.auth_stage, AuthStage::Authorized)
        || matches!(c.mini_apps.age_check, State::Checking)
    {
        return;
    }
    request(
        c,
        &functions::help::GetAppConfig { hash: 0 },
        Request::Config,
    );
}

pub(super) fn profile(c: &mut TelegramClient, chat: ChatId) -> bool {
    if !c.restricted_peers.contains_key(&chat) {
        return false;
    }
    if c.app_lock.visible()
        && c.mini_apps.age_check == State::Closed
        && !c.mini_apps.launching
        && c.mini_apps.active_session.is_none()
    {
        set(c, State::Profile(chat));
    }
    true
}

pub(super) fn accept(c: &mut TelegramClient) {
    if let State::Profile(chat) = c.mini_apps.age_check {
        if c.app_lock.visible() && matches!(c.auth_stage, AuthStage::Authorized) {
            request(
                c,
                &functions::help::GetAppConfig { hash: 0 },
                Request::Profile(chat),
            );
        }
        return;
    }
    let State::Offer { username, .. } = &c.mini_apps.age_check else {
        return;
    };
    if !c.app_lock.visible() {
        return;
    }
    let query = functions::contacts::ResolveUsername {
        username: username.clone(),
        referer: None,
    };
    let name = username.clone();
    request(c, &query, Request::Resolve(name));
}

pub(super) fn cancel(c: &mut TelegramClient) {
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::AgeCheck(_)));
    if active(c) {
        c.mini_apps.active_session = None;
    }
    set(c, State::Closed);
}

pub(super) fn active(c: &TelegramClient) -> bool {
    matches!(c.mini_apps.age_check,State::Active(id) if c.mini_apps.active_session.as_ref().is_some_and(|session|session.bot_id==id))
}

pub(super) fn event(c: &mut TelegramClient, bot: i64) {
    if active(c) && c.mini_apps.age_check == State::Active(bot) {
        cancel(c);
        start(c);
    }
}

fn fields(body: &[u8]) -> Option<Vec<types::JsonObjectValue>> {
    let AppConfig::AppConfig(config) = AppConfig::from_bytes(body).ok()? else {
        return None;
    };
    let JsonValue::JsonObject(object) = config.config else {
        return None;
    };
    Some(object.value)
}

fn policy(fields: &[types::JsonObjectValue]) -> Option<State> {
    let field = |key: &str| {
        fields
            .iter()
            .find(|row| row.key == key)
            .map(|row| &row.value)
    };
    match field("need_age_video_verification") {
        None => return Some(State::NotRequired),
        Some(JsonValue::JsonBool(flag)) if !flag.value => return Some(State::NotRequired),
        Some(JsonValue::JsonBool(_)) => {}
        _ => return None,
    }
    let JsonValue::JsonString(bot) = field("verify_age_bot_username")? else {
        return None;
    };
    let name = bot.value.trim().trim_start_matches('@');
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let minimum = crate::account_limits::quota(fields, "verify_age_min")?;
    if minimum == 0 {
        return None;
    }
    let region = match field("verify_age_country") {
        Some(JsonValue::JsonString(s)) => s.value.trim().to_owned(),
        _ => String::new(),
    };
    Some(State::Offer {
        username: name.to_owned(),
        minimum,
        region,
    })
}

fn resolve(c: &mut TelegramClient, name: String, body: &[u8]) -> Option<()> {
    let result = types::contacts::ResolvedPeer::from_bytes(body).ok()?;
    let enums::Peer::User(peer) = &result.peer else {
        return None;
    };
    let id = peer.user_id;
    let valid=result.users.iter().any(|user|matches!(user,enums::User::User(u)
        if u.id==id && u.bot && u.bot_has_main_app && !u.deleted && !u.min && u.access_hash.is_some() &&
        (u.username.as_ref().is_some_and(|s|s.eq_ignore_ascii_case(&name)) ||
        u.usernames.as_ref().is_some_and(|entries|entries.iter().any(|s|s.active && s.username.eq_ignore_ascii_case(&name))))));
    if !valid {
        return None;
    }
    sync::ingest_users_chats(c, &result.users, &result.chats);
    let chat = ChatId::User(id);
    let query = functions::messages::RequestMainWebView {
        compact: false,
        fullscreen: true,
        peer: c.input_peer_for(chat)?,
        bot: c.input_user_for(id)?,
        start_param: None,
        theme_params: None,
        platform: mini_apps::MINI_APP_PLATFORM.to_owned(),
    };
    let launch = mini_apps::PendingMiniAppLaunch {
        chat,
        bot_id: id,
        bot_name: format!("@{name}"),
        title: "Age verification".into(),
    };
    request(c, &query, Request::Open(launch));
    Some(())
}

pub(super) fn finish(c: &mut TelegramClient, req: Request, body: Option<&[u8]>) {
    if c.mini_apps.age_check != State::Checking {
        return;
    }
    let Some(body) = body.filter(|_| {
        c.app_lock.visible() && c.mini_apps.active_session.is_none() && !c.mini_apps.launching
    }) else {
        return set(c, State::Unavailable);
    };
    match req {
        Request::Config => set(
            c,
            fields(body)
                .and_then(|values| policy(&values))
                .unwrap_or(State::Unavailable),
        ),
        Request::Profile(chat) => {
            let Some(values) = fields(body) else {
                return set(c, State::Unavailable);
            };
            if permitted(c, chat, &[], &values) {
                set(c, State::Closed);
                super::chat_info::show_profile(c, chat);
            }
        }
        Request::Content(chat, id) => {
            let Some(values) = fields(body) else {
                return set(c, State::Unavailable);
            };
            if !covered(c, chat, id) {
                return cancel(c);
            }
            if super::message_lookup::send(
                c,
                chat,
                id,
                PendingRpc::AgeCheck(Request::Message(chat, id, values)),
            )
            .is_err()
            {
                set(c, State::Unavailable);
            }
        }
        Request::Message(chat, id, config) => reveal(c, chat, id, &config, body),
        Request::Resolve(name) => {
            if resolve(c, name, body).is_none() {
                set(c, State::Unavailable);
            }
        }
        Request::Open(launch) => {
            let bot = launch.bot_id;
            mini_apps::on_mini_app_launched(c, launch, body);
            if c.mini_apps
                .active_session
                .as_ref()
                .is_some_and(|session| session.bot_id == bot)
            {
                set(c, State::Active(bot));
            } else {
                set(c, State::Unavailable);
            }
        }
    }
}

fn covered(c: &TelegramClient, chat: ChatId, id: i64) -> bool {
    let visible =
        c.active_chat == Some(chat) || super::discussion::find_message(c, chat, id).is_some();
    visible
        && super::downloads::cloud_message(c, chat, id)
            .is_some_and(|msg| matches!(msg.attachment, Some(crate::MessageAttachment::Restricted)))
}

pub(super) fn content(c: &mut TelegramClient, chat: ChatId, id: i64) {
    if chat.is_secret()
        || id <= 0
        || !c.app_lock.visible()
        || !matches!(c.auth_stage, AuthStage::Authorized)
        || c.mini_apps.age_check != State::Closed
        || c.mini_apps.launching
        || c.mini_apps.permission_prompt.is_some()
        || c.mini_apps.active_session.is_some()
        || !covered(c, chat, id)
    {
        return;
    }
    request(
        c,
        &functions::help::GetAppConfig { hash: 0 },
        Request::Content(chat, id),
    );
}

fn contains(fields: &[types::JsonObjectValue], name: &str, expected: &str) -> bool {
    let Some(JsonValue::JsonArray(items)) = fields
        .iter()
        .find(|field| field.key == name)
        .map(|row| &row.value)
    else {
        return false;
    };
    items
        .value
        .iter()
        .any(|item| matches!(item,JsonValue::JsonString(s) if s.value==expected))
}

fn permitted(
    c: &mut TelegramClient,
    chat: ChatId,
    reasons: &[types::RestrictionReason],
    config: &[types::JsonObjectValue],
) -> bool {
    let mut sensitive = false;
    for reason in c
        .restricted_peers
        .get(&chat)
        .into_iter()
        .flatten()
        .chain(reasons)
    {
        let applies = reason.platform.split('-').any(|platform| {
            platform == "all"
                || platform == std::env::consts::OS
                || contains(config, "restriction_add_platforms", platform)
        });
        if !applies || contains(config, "ignore_restriction_reasons", &reason.reason) {
            continue;
        }
        if reason.reason != "sensitive" {
            c.status_banner = Some(reason.text.clone());
            c.mark_dirty_slices(DirtySlices::BANNER);
            set(c, State::Closed);
            return false;
        }
        sensitive = true;
    }
    if sensitive {
        match policy(config) {
            Some(State::NotRequired) => {}
            other => {
                set(c, other.unwrap_or(State::Unavailable));
                return false;
            }
        }
    }
    true
}

fn reveal(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i64,
    config: &[types::JsonObjectValue],
    body: &[u8],
) {
    use enums::messages::Messages;
    if !covered(c, chat, id) {
        return cancel(c);
    }
    let (messages, users, chats) = match Messages::from_bytes(body) {
        Ok(Messages::Messages(data)) => (data.messages, data.users, data.chats),
        Ok(Messages::Slice(data)) => (data.messages, data.users, data.chats),
        Ok(Messages::ChannelMessages(data)) => (data.messages, data.users, data.chats),
        _ => return set(c, State::Unavailable),
    };
    let Some(enums::Message::Message(mut item)) = messages.into_iter().find(|raw| {
        crate::updates::message_date(raw)
            .is_some_and(|(owner, number, _)| owner == chat && i64::from(number) == id)
    }) else {
        return set(c, State::Unavailable);
    };
    observe(c, &users, &chats);
    if c.mini_apps.age_check != State::Checking || !covered(c, chat, id) {
        return cancel(c);
    }
    if !sync::available(c, chat, item.id)
        || !permitted(
            c,
            chat,
            item.restriction_reason.as_deref().unwrap_or_default(),
            config,
        )
    {
        if c.mini_apps.age_check == State::Checking {
            set(c, State::Closed);
        }
        return;
    }
    // Apply the decision to this single server response. A new edit or history
    // page always returns through the spoiler and cannot inherit the decision.
    item.restriction_reason = None;
    let message = enums::Message::Message(item);
    let now = cranpose_services::unix_time_secs() as i32;
    let Some(mut parsed) = crate::updates::extract_chat_message(&message, &c.users, &c.chats, now)
    else {
        return set(c, State::Unavailable);
    };
    let Some(cover) = super::downloads::cloud_message(c, chat, id).cloned() else {
        return set(c, State::Closed);
    };
    // Never publish the revealed text as a chat-list preview or notification.
    parsed.message.protected = true;
    parsed.own_protected = true;
    c.covered_messages.insert((chat, id), cover);
    sync::register_extracted_media(c, &mut parsed);
    replace(c, chat, id, parsed.message);
    set(c, State::Closed);
}

fn replace(c: &mut TelegramClient, chat: ChatId, id: i64, message: crate::ChatMessage) {
    if super::discussion::for_message_mut(c, chat, id, |row| row.clone_from(&message)) {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
    if let Some(row) = c
        .messages
        .get_mut(&chat.stable_key())
        .and_then(|rows| rows.iter_mut().find(|msg| msg.id == id))
    {
        *row = message;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn cover(c: &mut TelegramClient) {
    if c.chat_info
        .as_ref()
        .is_some_and(|info| c.restricted_peers.contains_key(&info.chat))
    {
        super::chat_info::handle_close_chat_info(c);
    }
    if matches!(c.mini_apps.age_check, State::Profile(_))
        || c.pending_rpcs.values().any(|pending| {
            matches!(
                pending,
                PendingRpc::AgeCheck(
                    Request::Content(..) | Request::Message(..) | Request::Profile(_)
                )
            )
        })
    {
        cancel(c);
    }
    for ((chat, id), placeholder) in std::mem::take(&mut c.covered_messages) {
        c.media.cancel_message_downloads(chat, id);
        c.pending_photos.remove(&(chat.stable_key(), id));
        c.pending_doc_downloads.remove(&(chat.stable_key(), id));
        replace(c, chat, id, placeholder);
    }
}

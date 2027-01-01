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
    Content(ChatId, i64),
    Message(ChatId, i64, Vec<types::JsonObjectValue>),
    Resolve(String),
    Open(mini_apps::PendingMiniAppLaunch),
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

pub(super) fn accept(c: &mut TelegramClient) {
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
        Request::Content(chat, id) => {
            let Some(values) = fields(body) else {
                return set(c, State::Unavailable);
            };
            if !covered(c, chat, id) {
                return cancel(c);
            }
            if super::downloads::restore::send(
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
    let messages = match Messages::from_bytes(body) {
        Ok(Messages::Messages(data)) => data.messages,
        Ok(Messages::Slice(data)) => data.messages,
        Ok(Messages::ChannelMessages(data)) => data.messages,
        _ => return set(c, State::Unavailable),
    };
    let Some(enums::Message::Message(mut item))=messages.into_iter().find(|raw|
        matches!(raw,enums::Message::Message(m) if crate::updates::peer_to_chat_id(&m.peer_id)==chat && i64::from(m.id)==id))
        else{return set(c,State::Unavailable);};
    let mut sensitive = false;
    for reason in item.restriction_reason.iter().flatten() {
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
            return set(c, State::Closed);
        }
        sensitive = true;
    }
    if sensitive {
        match policy(config) {
            Some(State::NotRequired) => {}
            other => return set(c, other.unwrap_or(State::Unavailable)),
        }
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
    if c.pending_rpcs.values().any(|pending| {
        matches!(
            pending,
            PendingRpc::AgeCheck(Request::Content(..) | Request::Message(..))
        )
    }) {
        cancel(c);
    }
    for ((chat, id), placeholder) in std::mem::take(&mut c.covered_messages) {
        c.media.cancel_message_downloads(chat, id);
        c.pending_doc_downloads.remove(&(chat.stable_key(), id));
        replace(c, chat, id, placeholder);
    }
}

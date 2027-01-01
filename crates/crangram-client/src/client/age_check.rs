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

fn policy(body: &[u8]) -> Option<State> {
    let AppConfig::AppConfig(config) = AppConfig::from_bytes(body).ok()? else {
        return None;
    };
    let JsonValue::JsonObject(object) = config.config else {
        return None;
    };
    let fields = &object.value;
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
        Request::Config => set(c, policy(body).unwrap_or(State::Unavailable)),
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

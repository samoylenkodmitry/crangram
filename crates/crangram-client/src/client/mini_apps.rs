// Telegram Mini App launch RPCs, attachment-menu bot management, and close guards (B02).

use crangram_tl::{
    api::{enums, functions, types},
    wire::{TlDeserialize, TlReader},
};

use super::{PendingRpc, TelegramClient};
use crate::{
    mini_apps::{
        ActiveMiniAppSession, AttachMenuBotEntry, AttachMenuPeerScope, AttachMenuToggleAction,
        MiniAppCloseGuard, MiniAppLaunchRequest, MiniAppLaunchSource, MiniAppPermissionPrompt,
        WriteAccessConsent, validate_mini_app_url,
    },
    model::{ChatId, DirtySlices},
};

pub(super) const MINI_APP_PLATFORM: &str = "tdesktop";
const MINI_APP_THEME_JSON: &str = r##"{"bg_color":"#0a2441","text_color":"#f4f9ff","hint_color":"#a7c0da","link_color":"#53d8ff","button_color":"#009dfc","button_text_color":"#ffffff"}"##;

pub(crate) struct PendingMiniAppLaunch {
    pub(crate) chat: ChatId,
    pub(crate) bot_id: i64,
    pub(crate) bot_name: String,
    pub(crate) title: String,
}

pub(super) fn load_attach_menu_bots(c: &mut TelegramClient) {
    c.mini_apps.loading_attach_menu = true;
    c.mini_apps.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::messages::GetAttachMenuBots { hash: 0 };
    c.send_rpc_tracked(&req, PendingRpc::GetAttachMenuBots);
}

pub(super) fn toggle_attach_menu_bot(
    c: &mut TelegramClient,
    bot_id: i64,
    action: AttachMenuToggleAction,
) {
    c.mini_apps.error = None;
    let Some(bot) = resolve_bot_input_user(c, bot_id) else {
        c.mini_apps.error = Some("Unable to resolve bot account for attachment menu.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let (enabled, write_allowed) = match action {
        AttachMenuToggleAction::Install(consent) => {
            (true, matches!(consent, WriteAccessConsent::Granted))
        }
        AttachMenuToggleAction::Remove => (false, false),
    };
    c.mini_apps.toggling_bot_id = Some(bot_id);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::messages::ToggleBotInAttachMenu {
        write_allowed,
        bot,
        enabled,
    };
    c.send_rpc_tracked(&req, PendingRpc::ToggleAttachMenuBot { bot_id, action });
}

pub(super) fn prompt_launch(c: &mut TelegramClient, request: MiniAppLaunchRequest) {
    if c.mini_apps.age_check != crate::AgeCheck::Closed {
        return;
    }
    c.mini_apps.error = None;
    c.mini_apps.status_message = None;
    if request.chat.is_secret() {
        c.mini_apps.error = Some("Mini Apps are unavailable in secret chats.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let validated_url = match request.url.as_deref() {
        Some(raw) => match validate_mini_app_url(raw) {
            Ok(clean) => Some(clean),
            Err(reason) => {
                c.mini_apps.error = Some(reason.to_owned());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            }
        },
        None => None,
    };
    let bot_id = if request.bot_id != 0 {
        request.bot_id
    } else if let ChatId::User(uid) = request.chat {
        uid
    } else {
        0
    };
    if bot_id == 0 {
        c.mini_apps.error = Some("Select a bot chat or attachment-menu bot to launch.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let attach_entry = c
        .mini_apps
        .attach_menu_bots
        .iter()
        .find(|entry| entry.bot_id == bot_id);
    let requests_write_access = attach_entry.is_some_and(|e| e.request_write_access);
    let needs_attach_install = matches!(request.source, MiniAppLaunchSource::AttachMenu)
        && attach_entry.is_some_and(|e| e.inactive);
    let side_menu_disclaimer = attach_entry.is_some_and(|e| e.side_menu_disclaimer_needed);
    let bot_name = if request.bot_name.trim().is_empty() {
        attach_entry
            .map(|e| e.display_name.clone())
            .or_else(|| {
                c.users
                    .get(&bot_id)
                    .map(crate::updates::UserRecord::display_name)
            })
            .unwrap_or_else(|| format!("Bot {bot_id}"))
    } else {
        request.bot_name
    };
    let title = if request.title.trim().is_empty() {
        bot_name.clone()
    } else {
        request.title
    };

    c.mini_apps.permission_prompt = Some(MiniAppPermissionPrompt {
        chat: request.chat,
        bot_id,
        bot_name,
        title,
        url: validated_url,
        start_param: request.start_param,
        source: request.source,
        requests_write_access,
        needs_attach_install,
        side_menu_disclaimer,
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn confirm_launch(c: &mut TelegramClient, write_consent: WriteAccessConsent) {
    let Some(prompt) = c.mini_apps.permission_prompt.take() else {
        return;
    };
    let Some(peer) = c.input_peer_for(prompt.chat) else {
        c.mini_apps.error = Some("Unable to resolve chat peer for Mini App.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let Some(bot) = resolve_bot_input_user(c, prompt.bot_id) else {
        c.mini_apps.error = Some("Unable to resolve bot user for Mini App.".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };

    if prompt.needs_attach_install {
        let install_req = functions::messages::ToggleBotInAttachMenu {
            write_allowed: matches!(write_consent, WriteAccessConsent::Granted),
            bot: bot.clone(),
            enabled: true,
        };
        c.send_rpc_tracked(
            &install_req,
            PendingRpc::ToggleAttachMenuBot {
                bot_id: prompt.bot_id,
                action: AttachMenuToggleAction::Install(write_consent),
            },
        );
    }

    c.mini_apps.launching = true;
    c.mini_apps.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);

    let theme_params = Some(types::DataJson {
        data: MINI_APP_THEME_JSON.to_owned(),
    });
    let pending = PendingMiniAppLaunch {
        chat: prompt.chat,
        bot_id: prompt.bot_id,
        bot_name: prompt.bot_name,
        title: prompt.title,
    };

    match prompt.source {
        MiniAppLaunchSource::MainApp => {
            let req = functions::messages::RequestMainWebView {
                compact: false,
                fullscreen: false,
                peer,
                bot,
                start_param: prompt.start_param,
                theme_params,
                platform: MINI_APP_PLATFORM.to_owned(),
            };
            c.send_rpc_tracked(&req, PendingRpc::RequestMiniApp(pending));
        }
        MiniAppLaunchSource::BotMenuButton
        | MiniAppLaunchSource::InlineButton
        | MiniAppLaunchSource::AttachMenu => {
            let req = functions::messages::RequestWebView {
                from_bot_menu: matches!(prompt.source, MiniAppLaunchSource::BotMenuButton),
                silent: false,
                compact: false,
                fullscreen: false,
                peer,
                bot,
                url: prompt.url,
                start_param: prompt.start_param,
                theme_params,
                platform: MINI_APP_PLATFORM.to_owned(),
                reply_to: None,
                send_as: None,
            };
            c.send_rpc_tracked(&req, PendingRpc::RequestMiniApp(pending));
        }
    }
}

pub(super) fn cancel_prompt(c: &mut TelegramClient) {
    if c.mini_apps.permission_prompt.take().is_some() {
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn request_close(c: &mut TelegramClient) {
    let Some(session) = c.mini_apps.active_session.as_mut() else {
        return;
    };
    match session.close_guard {
        MiniAppCloseGuard::RequireConfirm => {
            session.close_confirmation_pending = true;
        }
        MiniAppCloseGuard::AllowImmediate => {
            if super::age_check::active(c) {
                return super::age_check::cancel(c);
            }
            c.mini_apps.active_session = None;
            c.mini_apps.status_message = Some("Mini App closed".into());
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn confirm_close(c: &mut TelegramClient) {
    if super::age_check::active(c) {
        return super::age_check::cancel(c);
    }
    if c.mini_apps.active_session.take().is_some() {
        c.mini_apps.status_message = Some("Mini App closed".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn cancel_close(c: &mut TelegramClient) {
    if let Some(session) = c.mini_apps.active_session.as_mut()
        && session.close_confirmation_pending
    {
        session.close_confirmation_pending = false;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn set_close_guard(c: &mut TelegramClient, guard: MiniAppCloseGuard) {
    if let Some(session) = c.mini_apps.active_session.as_mut() {
        session.close_guard = guard;
        if guard == MiniAppCloseGuard::AllowImmediate {
            session.close_confirmation_pending = false;
        }
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

const MAX_MINIMIZED_MINI_APPS: usize = 8;

fn park_minimized_session(list: &mut Vec<ActiveMiniAppSession>, mut session: ActiveMiniAppSession) {
    session.close_confirmation_pending = false;
    list.retain(|existing| {
        !(existing.chat == session.chat
            && existing.bot_id == session.bot_id
            && existing.url == session.url)
    });
    list.push(session);
    if list.len() > MAX_MINIMIZED_MINI_APPS {
        let excess = list.len() - MAX_MINIMIZED_MINI_APPS;
        list.drain(..excess);
    }
}

pub(super) fn minimize_active(c: &mut TelegramClient) {
    if super::age_check::active(c) {
        return request_close(c);
    }
    let Some(session) = c.mini_apps.active_session.take() else {
        return;
    };
    let title = session.title.clone();
    park_minimized_session(&mut c.mini_apps.minimized_sessions, session);
    c.mini_apps.status_message = Some(format!("Minimized {title}"));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn restore_minimized(c: &mut TelegramClient, index: usize) {
    if c.mini_apps.age_check != crate::AgeCheck::Closed {
        return;
    }
    if index >= c.mini_apps.minimized_sessions.len() {
        return;
    }
    let restored = c.mini_apps.minimized_sessions.remove(index);
    if let Some(current) = c.mini_apps.active_session.take() {
        park_minimized_session(&mut c.mini_apps.minimized_sessions, current);
    }
    let title = restored.title.clone();
    c.mini_apps.active_session = Some(restored);
    c.mini_apps.status_message = Some(format!("Restored {title}"));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn dismiss_minimized(c: &mut TelegramClient, index: usize) {
    if index >= c.mini_apps.minimized_sessions.len() {
        return;
    }
    let removed = c.mini_apps.minimized_sessions.remove(index);
    c.mini_apps.status_message = Some(format!("Closed {}", removed.title));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn set_device_permission(
    c: &mut TelegramClient,
    bot_id: i64,
    feature: crate::MiniAppDeviceFeature,
    decision: crate::MiniAppPermissionDecision,
) {
    if let Some((_, perms)) = c
        .mini_apps
        .device_permissions
        .iter_mut()
        .find(|(id, _)| *id == bot_id)
    {
        perms.set(feature, decision);
    } else {
        let mut perms = crate::MiniAppDevicePermissions::default();
        perms.set(feature, decision);
        c.mini_apps.device_permissions.push((bot_id, perms));
    }
    let verb = match decision {
        crate::MiniAppPermissionDecision::Granted => "granted",
        crate::MiniAppPermissionDecision::Revoked => "revoked",
        crate::MiniAppPermissionDecision::NotRequested => "reset",
    };
    c.mini_apps.status_message = Some(format!("{} permission {verb}", feature.label()));
    c.mini_apps.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn prolong_session(c: &mut TelegramClient) {
    let Some(session) = c.mini_apps.active_session.as_ref() else {
        return;
    };
    let Some(query_id) = session.query_id else {
        return;
    };
    let Some(peer) = c.input_peer_for(session.chat) else {
        return;
    };
    let Some(bot) = resolve_bot_input_user(c, session.bot_id) else {
        return;
    };
    let req = functions::messages::ProlongWebView {
        silent: false,
        peer,
        bot,
        query_id,
        reply_to: None,
        send_as: None,
    };
    c.send_rpc_tracked(&req, PendingRpc::ProlongMiniApp);
}

pub(super) fn on_attach_menu_loaded(c: &mut TelegramClient, body: &[u8]) {
    c.mini_apps.loading_attach_menu = false;
    let mut r = TlReader::new(body);
    match enums::AttachMenuBots::deserialize_boxed(&mut r) {
        Ok(enums::AttachMenuBots::AttachMenuBots(list)) => {
            c.mini_apps.attach_menu_hash = list.hash;
            let mut user_lookup =
                std::collections::HashMap::<i64, (i64, String, Option<String>)>::new();
            for user in &list.users {
                if let enums::User::User(u) = user {
                    let name = format!(
                        "{} {}",
                        u.first_name.as_deref().unwrap_or(""),
                        u.last_name.as_deref().unwrap_or("")
                    )
                    .trim()
                    .to_owned();
                    user_lookup.insert(
                        u.id,
                        (
                            u.access_hash.unwrap_or(0),
                            if name.is_empty() {
                                format!("Bot {}", u.id)
                            } else {
                                name
                            },
                            u.username.clone(),
                        ),
                    );
                }
            }
            c.mini_apps.attach_menu_bots = list
                .bots
                .into_iter()
                .map(|b| {
                    let (access_hash, display_name, username) = user_lookup
                        .get(&b.bot_id)
                        .cloned()
                        .unwrap_or_else(|| (0, b.short_name.clone(), None));
                    let peer_scopes = b
                        .peer_types
                        .unwrap_or_default()
                        .into_iter()
                        .map(|p| match p {
                            enums::AttachMenuPeerType::SameBotPm(_) => {
                                AttachMenuPeerScope::SameBotPm
                            }
                            enums::AttachMenuPeerType::BotPm(_) => AttachMenuPeerScope::BotPm,
                            enums::AttachMenuPeerType::Pm(_) => AttachMenuPeerScope::PrivateChat,
                            enums::AttachMenuPeerType::Chat(_) => AttachMenuPeerScope::Group,
                            enums::AttachMenuPeerType::Broadcast(_) => AttachMenuPeerScope::Channel,
                        })
                        .collect();
                    AttachMenuBotEntry {
                        bot_id: b.bot_id,
                        access_hash,
                        short_name: b.short_name,
                        display_name,
                        username,
                        inactive: b.inactive,
                        has_settings: b.has_settings,
                        request_write_access: b.request_write_access,
                        show_in_attach_menu: b.show_in_attach_menu,
                        show_in_side_menu: b.show_in_side_menu,
                        side_menu_disclaimer_needed: b.side_menu_disclaimer_needed,
                        peer_scopes,
                    }
                })
                .collect();
            c.mini_apps.status_message = Some(format!(
                "Loaded {} attachment-menu Mini Apps",
                c.mini_apps.attach_menu_bots.len()
            ));
        }
        Ok(enums::AttachMenuBots::NotModified(_)) => {}
        Err(err) => {
            c.mini_apps.error = Some(format!("Failed to decode attachment-menu bots: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_attach_menu_toggled(
    c: &mut TelegramClient,
    bot_id: i64,
    action: AttachMenuToggleAction,
) {
    if c.mini_apps.toggling_bot_id == Some(bot_id) {
        c.mini_apps.toggling_bot_id = None;
    }
    let installed = matches!(action, AttachMenuToggleAction::Install(_));
    if let Some(entry) = c
        .mini_apps
        .attach_menu_bots
        .iter_mut()
        .find(|b| b.bot_id == bot_id)
    {
        entry.inactive = !installed;
        entry.show_in_attach_menu = installed;
    }
    c.mini_apps.status_message = Some(if installed {
        "Added Mini App to attachment menu".into()
    } else {
        "Removed Mini App from attachment menu".into()
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_mini_app_launched(
    c: &mut TelegramClient,
    pending: PendingMiniAppLaunch,
    body: &[u8],
) {
    c.mini_apps.launching = false;
    let mut r = TlReader::new(body);
    match types::WebViewResultUrl::deserialize_boxed(&mut r) {
        Ok(res) => match validate_mini_app_url(&res.url) {
            Ok(safe_url) => {
                if let Some(previous) = c.mini_apps.active_session.take() {
                    park_minimized_session(&mut c.mini_apps.minimized_sessions, previous);
                }
                c.mini_apps.minimized_sessions.retain(|existing| {
                    !(existing.chat == pending.chat
                        && existing.bot_id == pending.bot_id
                        && existing.url == safe_url)
                });
                c.mini_apps.active_session = Some(ActiveMiniAppSession {
                    chat: pending.chat,
                    bot_id: pending.bot_id,
                    bot_name: pending.bot_name,
                    title: pending.title,
                    query_id: res.query_id,
                    url: safe_url,
                    fullsize: res.fullsize,
                    fullscreen: res.fullscreen,
                    same_origin: res.same_origin,
                    close_guard: MiniAppCloseGuard::RequireConfirm,
                    close_confirmation_pending: false,
                });
                c.mini_apps.status_message = Some("Mini App session ready".into());
            }
            Err(reason) => {
                c.mini_apps.error = Some(reason.to_owned());
            }
        },
        Err(err) => {
            c.mini_apps.error = Some(format!("Failed to decode Mini App launch result: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_prolonged(c: &mut TelegramClient) {
    c.mini_apps.status_message = Some("Mini App session kept alive".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, message: &str) {
    c.mini_apps.loading_attach_menu = false;
    c.mini_apps.toggling_bot_id = None;
    c.mini_apps.launching = false;
    c.mini_apps.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn clear_on_disconnect(c: &mut TelegramClient) {
    if c.mini_apps.age_check != crate::AgeCheck::Closed {
        super::age_check::cancel(c);
    }
    if c.mini_apps.loading_attach_menu
        || c.mini_apps.toggling_bot_id.is_some()
        || c.mini_apps.launching
    {
        c.mini_apps.loading_attach_menu = false;
        c.mini_apps.toggling_bot_id = None;
        c.mini_apps.launching = false;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn clear_on_auth_reset(c: &mut TelegramClient) {
    c.covered_messages.clear();
    c.restricted_peers.clear();
    c.mini_apps = crate::MiniAppsState::default();
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn resolve_bot_input_user(c: &TelegramClient, bot_id: i64) -> Option<enums::InputUser> {
    if let Some(user) = c.users.get(&bot_id) {
        return Some(enums::InputUser::InputUser(types::InputUser {
            user_id: bot_id,
            access_hash: user.access_hash,
        }));
    }
    if let Some(entry) = c
        .mini_apps
        .attach_menu_bots
        .iter()
        .find(|b| b.bot_id == bot_id)
    {
        return Some(enums::InputUser::InputUser(types::InputUser {
            user_id: bot_id,
            access_hash: entry.access_hash,
        }));
    }
    None
}

// Extended appearance, per-chat wallpaper RPCs, chat themes, and accessibility preferences (X02).

use crangram_tl::{
    api::{enums, functions, types},
    wire::{TlDeserialize, TlReader},
};

use super::{PendingRpc, TelegramClient, sync};
use crate::{
    appearance_prefs::{
        AppearancePrefsUpdate, ChatWallpaperAction, ChatWallpaperOverride, ChatWallpaperScope,
        TelegramWallpaperEntry, clamp_text_scale, save_appearance_prefs,
    },
    model::{ChatId, DirtySlices},
    updates::peer_to_chat_id,
};

pub(crate) enum PendingChatWallpaper {
    Apply {
        chat: ChatId,
        wallpaper: TelegramWallpaperEntry,
        scope: ChatWallpaperScope,
    },
    Revert {
        chat: ChatId,
    },
}

pub(super) fn update_prefs(c: &mut TelegramClient, update: AppearancePrefsUpdate) {
    if let Some(accent) = update.accent_theme {
        c.appearance_prefs.accent_theme = accent;
    }
    if let Some(scale) = update.text_scale_percent {
        c.appearance_prefs.text_scale_percent = clamp_text_scale(scale);
    }
    if let Some(reduce_motion) = update.reduce_motion {
        c.appearance_prefs.reduce_motion = reduce_motion;
    }
    if let Some(reduce_transparency) = update.reduce_transparency {
        c.appearance_prefs.reduce_transparency = reduce_transparency;
    }
    c.appearance_prefs.error = None;
    c.appearance_prefs.status_message = Some("Appearance preferences updated".into());
    persist_prefs(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn load_wallpapers_catalog(c: &mut TelegramClient) {
    c.appearance_prefs.loading_wallpapers = true;
    c.appearance_prefs.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::account::GetWallPapers { hash: 0 };
    c.send_rpc_tracked(&req, PendingRpc::GetWallPapers);
}

pub(super) fn set_chat_wallpaper(
    c: &mut TelegramClient,
    chat: ChatId,
    action: ChatWallpaperAction,
) {
    c.appearance_prefs.error = None;
    match action {
        ChatWallpaperAction::SetLocal {
            local_backdrop,
            accent_override,
        } => {
            upsert_override(c, chat, |entry| {
                entry.local_backdrop = local_backdrop;
                entry.accent_override = accent_override;
                entry.overridden = true;
            });
            prune_empty_overrides(c);
            c.appearance_prefs.status_message = Some("Chat appearance updated".into());
            persist_prefs(c);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
        ChatWallpaperAction::SetTelegram { wallpaper, scope } => {
            if chat.is_secret() {
                upsert_override(c, chat, |entry| {
                    entry.telegram_wallpaper = Some(wallpaper);
                    entry.for_both = false;
                    entry.overridden = true;
                });
                c.appearance_prefs.status_message =
                    Some("Local chat wallpaper applied to secret chat".into());
                persist_prefs(c);
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            }
            let Some(peer) = c.input_peer_for(chat) else {
                c.appearance_prefs.error = Some("Unable to resolve chat peer".into());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            };
            let for_both =
                matches!(scope, ChatWallpaperScope::ForBoth) && matches!(chat, ChatId::User(_));
            let input_wp = to_input_wallpaper(&wallpaper);
            let settings = to_tl_settings(&wallpaper);
            c.appearance_prefs.updating_chat = Some(chat);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            let req = functions::messages::SetChatWallPaper {
                for_both,
                revert: false,
                peer,
                wallpaper: Some(input_wp),
                settings,
                id: None,
            };
            c.send_rpc_tracked(
                &req,
                PendingRpc::SetChatWallPaper(PendingChatWallpaper::Apply {
                    chat,
                    wallpaper,
                    scope: if for_both {
                        ChatWallpaperScope::ForBoth
                    } else {
                        ChatWallpaperScope::SelfOnly
                    },
                }),
            );
        }
        ChatWallpaperAction::Revert => {
            let had_server_wp = c
                .appearance_prefs
                .chat_override(chat)
                .is_some_and(|ov| ov.telegram_wallpaper.is_some());
            c.appearance_prefs
                .chat_wallpapers
                .retain(|entry| entry.chat_id != chat);
            persist_prefs(c);
            if !had_server_wp || chat.is_secret() {
                c.appearance_prefs.status_message = Some("Chat wallpaper reset to default".into());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            }
            let Some(peer) = c.input_peer_for(chat) else {
                c.appearance_prefs.status_message =
                    Some("Local chat wallpaper reset to default".into());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            };
            c.appearance_prefs.updating_chat = Some(chat);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            let req = functions::messages::SetChatWallPaper {
                for_both: false,
                revert: true,
                peer,
                wallpaper: None,
                settings: None,
                id: None,
            };
            c.send_rpc_tracked(
                &req,
                PendingRpc::SetChatWallPaper(PendingChatWallpaper::Revert { chat }),
            );
        }
    }
}

pub(super) fn set_chat_theme(c: &mut TelegramClient, chat: ChatId, emoticon: Option<String>) {
    c.appearance_prefs.error = None;
    let normalized = emoticon
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    if chat.is_secret() {
        upsert_override(c, chat, |entry| {
            entry.theme_emoticon = normalized;
        });
        prune_empty_overrides(c);
        c.appearance_prefs.status_message = Some("Chat theme updated locally".into());
        persist_prefs(c);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.appearance_prefs.error = Some("Unable to resolve chat peer".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    let theme = match &normalized {
        Some(emoji) => enums::InputChatTheme::InputChatTheme(types::InputChatTheme {
            emoticon: emoji.clone(),
        }),
        None => enums::InputChatTheme::Empty(types::InputChatThemeEmpty {}),
    };
    c.appearance_prefs.updating_chat = Some(chat);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::messages::SetChatTheme { peer, theme };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SetChatTheme {
            chat,
            emoticon: normalized,
        },
    );
}

pub(super) fn on_wallpapers_loaded(c: &mut TelegramClient, body: &[u8]) {
    c.appearance_prefs.loading_wallpapers = false;
    let mut r = TlReader::new(body);
    match enums::account::WallPapers::deserialize_boxed(&mut r) {
        Ok(enums::account::WallPapers::WallPapers(list)) => {
            c.appearance_prefs.wallpapers_catalog =
                list.wallpapers.iter().map(from_tl_wallpaper).collect();
            c.appearance_prefs.status_message = Some(format!(
                "Loaded {} Telegram wallpapers",
                c.appearance_prefs.wallpapers_catalog.len()
            ));
        }
        Ok(enums::account::WallPapers::NotModified(_)) => {}
        Err(err) => {
            c.appearance_prefs.error = Some(format!("Failed to decode wallpapers: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_chat_wallpaper_updated(
    c: &mut TelegramClient,
    pending: PendingChatWallpaper,
    body: &[u8],
    now_ms: u64,
) {
    c.appearance_prefs.updating_chat = None;
    sync::handle_updates_bytes(c, body, now_ms);
    match pending {
        PendingChatWallpaper::Revert { chat } => {
            c.appearance_prefs
                .chat_wallpapers
                .retain(|entry| entry.chat_id != chat);
            c.appearance_prefs.status_message = Some("Chat wallpaper reset".into());
        }
        PendingChatWallpaper::Apply {
            chat,
            wallpaper,
            scope,
        } => {
            let for_both = matches!(scope, ChatWallpaperScope::ForBoth);
            upsert_override(c, chat, |entry| {
                entry.telegram_wallpaper = Some(wallpaper);
                entry.for_both = for_both;
                entry.overridden = true;
            });
            c.appearance_prefs.status_message = Some("Chat wallpaper saved".into());
        }
    }
    persist_prefs(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_chat_theme_updated(
    c: &mut TelegramClient,
    chat: ChatId,
    emoticon: Option<String>,
    body: &[u8],
    now_ms: u64,
) {
    c.appearance_prefs.updating_chat = None;
    sync::handle_updates_bytes(c, body, now_ms);
    let label = if emoticon.is_some() {
        "Chat theme updated"
    } else {
        "Chat theme cleared"
    };
    upsert_override(c, chat, |entry| {
        entry.theme_emoticon = emoticon;
    });
    prune_empty_overrides(c);
    c.appearance_prefs.status_message = Some(label.into());
    persist_prefs(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, message: &str) {
    c.appearance_prefs.loading_wallpapers = false;
    c.appearance_prefs.updating_chat = None;
    c.appearance_prefs.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_peer_wallpaper_update(c: &mut TelegramClient, upd: &types::UpdatePeerWallpaper) {
    let chat = peer_to_chat_id(&upd.peer);
    let mapped = upd.wallpaper.as_ref().map(from_tl_wallpaper);
    match mapped {
        Some(wp) => {
            upsert_override(c, chat, |entry| {
                entry.telegram_wallpaper = Some(wp);
                entry.overridden = upd.wallpaper_overridden;
            });
        }
        None => {
            if let Some(entry) = c
                .appearance_prefs
                .chat_wallpapers
                .iter_mut()
                .find(|ov| ov.chat_id == chat)
            {
                entry.telegram_wallpaper = None;
                entry.overridden = upd.wallpaper_overridden;
            }
            prune_empty_overrides(c);
        }
    }
    persist_prefs(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn clear_on_disconnect(c: &mut TelegramClient) {
    if c.appearance_prefs.loading_wallpapers || c.appearance_prefs.updating_chat.is_some() {
        c.appearance_prefs.loading_wallpapers = false;
        c.appearance_prefs.updating_chat = None;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(super) fn clear_on_auth_reset(c: &mut TelegramClient) {
    c.appearance_prefs.wallpapers_catalog.clear();
    c.appearance_prefs.chat_wallpapers.clear();
    c.appearance_prefs.loading_wallpapers = false;
    c.appearance_prefs.updating_chat = None;
    c.appearance_prefs.status_message = None;
    c.appearance_prefs.error = None;
    persist_prefs(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn upsert_override(
    c: &mut TelegramClient,
    chat: ChatId,
    mutate: impl FnOnce(&mut ChatWallpaperOverride),
) {
    if let Some(existing) = c
        .appearance_prefs
        .chat_wallpapers
        .iter_mut()
        .find(|entry| entry.chat_id == chat)
    {
        mutate(existing);
        return;
    }
    let mut entry = ChatWallpaperOverride {
        chat_id: chat,
        local_backdrop: None,
        accent_override: None,
        telegram_wallpaper: None,
        theme_emoticon: None,
        for_both: false,
        overridden: false,
    };
    mutate(&mut entry);
    c.appearance_prefs.chat_wallpapers.push(entry);
}

fn prune_empty_overrides(c: &mut TelegramClient) {
    c.appearance_prefs.chat_wallpapers.retain(|entry| {
        entry.local_backdrop.is_some()
            || entry.accent_override.is_some()
            || entry.telegram_wallpaper.is_some()
            || entry.theme_emoticon.is_some()
    });
}

fn persist_prefs(c: &TelegramClient) {
    if let Err(err) = save_appearance_prefs(&c.appearance_prefs) {
        log::warn!("failed to persist appearance prefs: {err}");
    }
}

fn from_tl_wallpaper(wp: &enums::WallPaper) -> TelegramWallpaperEntry {
    match wp {
        enums::WallPaper::WallPaper(w) => {
            let s = w.settings.as_ref();
            TelegramWallpaperEntry {
                id: w.id,
                access_hash: Some(w.access_hash),
                slug: (!w.slug.is_empty()).then(|| w.slug.clone()),
                dark: w.dark,
                pattern: w.pattern,
                background_color: s.and_then(|v| v.background_color).map(i32_to_rgb24),
                second_background_color: s
                    .and_then(|v| v.second_background_color)
                    .map(i32_to_rgb24),
                third_background_color: s.and_then(|v| v.third_background_color).map(i32_to_rgb24),
                fourth_background_color: s
                    .and_then(|v| v.fourth_background_color)
                    .map(i32_to_rgb24),
                intensity: s.and_then(|v| v.intensity),
                rotation: s.and_then(|v| v.rotation),
                emoticon: s.and_then(|v| v.emoticon.clone()),
            }
        }
        enums::WallPaper::NoFile(w) => {
            let s = w.settings.as_ref();
            TelegramWallpaperEntry {
                id: w.id,
                access_hash: None,
                slug: None,
                dark: w.dark,
                pattern: false,
                background_color: s.and_then(|v| v.background_color).map(i32_to_rgb24),
                second_background_color: s
                    .and_then(|v| v.second_background_color)
                    .map(i32_to_rgb24),
                third_background_color: s.and_then(|v| v.third_background_color).map(i32_to_rgb24),
                fourth_background_color: s
                    .and_then(|v| v.fourth_background_color)
                    .map(i32_to_rgb24),
                intensity: s.and_then(|v| v.intensity),
                rotation: s.and_then(|v| v.rotation),
                emoticon: s.and_then(|v| v.emoticon.clone()),
            }
        }
    }
}

fn to_input_wallpaper(wp: &TelegramWallpaperEntry) -> enums::InputWallPaper {
    if let Some(access_hash) = wp.access_hash {
        enums::InputWallPaper::InputWallPaper(types::InputWallPaper {
            id: wp.id,
            access_hash,
        })
    } else if let Some(slug) = &wp.slug {
        enums::InputWallPaper::Slug(types::InputWallPaperSlug { slug: slug.clone() })
    } else {
        enums::InputWallPaper::NoFile(types::InputWallPaperNoFile { id: wp.id })
    }
}

// `second_background_color` and `rotation` share `flags.4` in Telegram's `wallPaperSettings`.
fn to_tl_settings(wp: &TelegramWallpaperEntry) -> Option<types::WallPaperSettings> {
    let has_any = wp.background_color.is_some()
        || wp.second_background_color.is_some()
        || wp.third_background_color.is_some()
        || wp.fourth_background_color.is_some()
        || wp.intensity.is_some()
        || wp.emoticon.is_some();
    if !has_any {
        return None;
    }
    let second = wp.second_background_color.map(rgb24_to_i32);
    let rotation = second.map(|_| wp.rotation.unwrap_or(0));
    Some(types::WallPaperSettings {
        blur: false,
        motion: false,
        background_color: wp.background_color.map(rgb24_to_i32),
        second_background_color: second,
        third_background_color: wp.third_background_color.map(rgb24_to_i32),
        fourth_background_color: wp.fourth_background_color.map(rgb24_to_i32),
        intensity: wp.intensity,
        rotation,
        emoticon: wp.emoticon.clone(),
    })
}

fn i32_to_rgb24(raw: i32) -> u32 {
    raw.cast_unsigned() & 0x00FF_FFFF
}

fn rgb24_to_i32(rgb: u32) -> i32 {
    (rgb & 0x00FF_FFFF).cast_signed()
}

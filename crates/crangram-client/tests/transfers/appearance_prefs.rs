//! Public client integration tests for extended appearance preferences, per-chat wallpapers,
//! chat themes, scalable text, and reduced motion / transparency (`X02`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AppearanceAccent, AppearancePrefsUpdate, ChatWallpaperAction, ChatWallpaperScope,
    ClientCommand, TEXT_SCALE_MAX_PERCENT, TEXT_SCALE_MIN_PERCENT, TelegramClient,
    TelegramWallpaperEntry,
};
use crangram_tl::api::{enums, functions, types};
use crangram_tl::wire::{TlDeserialize, TlReader, TlSerialize, TlWriter};

use super::support::{CHAT, Reply, SignedIn};

fn serialize_boxed<T: TlSerialize>(value: &T) -> Vec<u8> {
    let mut w = TlWriter::new();
    value.serialize_boxed(&mut w);
    w.into_bytes()
}

fn empty_updates() -> Vec<u8> {
    serialize_boxed(&enums::Updates::Updates(Box::new(types::Updates {
        updates: Vec::new(),
        users: Vec::new(),
        chats: Vec::new(),
        date: 1_735_000_000,
        seq: 1,
    })))
}

#[test]
fn appearance_prefs_clamp_scale_and_persist_global_and_local_chat_overrides() {
    let mut s = SignedIn::new(|_query| Reply::Silence);

    // Out-of-range high scale clamps to TEXT_SCALE_MAX_PERCENT.
    s.client.dispatch(ClientCommand::UpdateAppearancePrefs(
        AppearancePrefsUpdate {
            accent_theme: Some(AppearanceAccent::Emerald),
            text_scale_percent: Some(220),
            reduce_motion: Some(true),
            reduce_transparency: Some(true),
        },
    ));
    s.client.tick();
    let snap = s.client.snapshot();
    assert_eq!(
        snap.appearance_prefs.accent_theme,
        AppearanceAccent::Emerald
    );
    assert_eq!(
        snap.appearance_prefs.text_scale_percent,
        TEXT_SCALE_MAX_PERCENT
    );
    assert!(snap.appearance_prefs.reduce_motion);
    assert!(snap.appearance_prefs.reduce_transparency);

    // Out-of-range low scale clamps to TEXT_SCALE_MIN_PERCENT.
    s.client.dispatch(ClientCommand::UpdateAppearancePrefs(
        AppearancePrefsUpdate {
            text_scale_percent: Some(40),
            ..Default::default()
        },
    ));
    s.client.tick();
    assert_eq!(
        s.client.snapshot().appearance_prefs.text_scale_percent,
        TEXT_SCALE_MIN_PERCENT
    );

    // Set a realistic scale and a per-chat local backdrop + accent override.
    s.client.dispatch(ClientCommand::UpdateAppearancePrefs(
        AppearancePrefsUpdate {
            text_scale_percent: Some(115),
            ..Default::default()
        },
    ));
    s.client.dispatch(ClientCommand::SetChatWallpaper {
        chat: CHAT,
        action: ChatWallpaperAction::SetLocal {
            local_backdrop: Some("amethyst".into()),
            accent_override: Some(AppearanceAccent::Crimson),
        },
    });
    s.client.tick();
    let snap = s.client.snapshot();
    let ov = snap
        .appearance_prefs
        .chat_override(CHAT)
        .expect("chat local override");
    assert_eq!(ov.local_backdrop.as_deref(), Some("amethyst"));
    assert_eq!(ov.accent_override, Some(AppearanceAccent::Crimson));

    // Fresh client restores persisted appearance prefs and per-chat override from blob_store.
    let restored = TelegramClient::new().snapshot().appearance_prefs;
    assert_eq!(restored.accent_theme, AppearanceAccent::Emerald);
    assert_eq!(restored.text_scale_percent, 115);
    assert!(restored.reduce_motion);
    assert!(restored.reduce_transparency);
    let restored_ov = restored
        .chat_override(CHAT)
        .expect("restored chat override");
    assert_eq!(restored_ov.local_backdrop.as_deref(), Some("amethyst"));
    assert_eq!(restored_ov.accent_override, Some(AppearanceAccent::Crimson));
}

#[test]
fn telegram_wallpapers_catalog_per_chat_rpc_theme_and_revert() {
    let seen_set_wp = Arc::new(Mutex::new(
        Vec::<(bool, bool, Option<i32>, Option<i32>)>::new(),
    ));
    let seen_themes = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let wp_log = Arc::clone(&seen_set_wp);
    let theme_log = Arc::clone(&seen_themes);

    let mut s = SignedIn::new(move |query| {
        let mut r = TlReader::new(query);
        let ctor = r.read_u32().unwrap_or(0);
        if ctor == functions::account::GetWallPapers::CONSTRUCTOR_ID {
            let reply = enums::account::WallPapers::WallPapers(types::account::WallPapers {
                hash: 101,
                wallpapers: vec![enums::WallPaper::NoFile(types::WallPaperNoFile {
                    id: 9001,
                    default: false,
                    dark: true,
                    settings: Some(types::WallPaperSettings {
                        blur: false,
                        motion: false,
                        background_color: Some(0x102030),
                        second_background_color: Some(0x405060),
                        third_background_color: None,
                        fourth_background_color: None,
                        intensity: Some(30),
                        rotation: Some(45),
                        emoticon: None,
                    }),
                })],
            });
            return Reply::Result(serialize_boxed(&reply));
        }
        if ctor == functions::messages::SetChatWallPaper::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::messages::SetChatWallPaper::deserialize_boxed(&mut r)
                .expect("decode SetChatWallPaper");
            let second = req
                .settings
                .as_ref()
                .and_then(|s| s.second_background_color);
            let rotation = req.settings.as_ref().and_then(|s| s.rotation);
            wp_log
                .lock()
                .expect("lock wp")
                .push((req.for_both, req.revert, second, rotation));
            return Reply::Result(empty_updates());
        }
        if ctor == functions::messages::SetChatTheme::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::messages::SetChatTheme::deserialize_boxed(&mut r)
                .expect("decode SetChatTheme");
            let emoticon = match req.theme {
                enums::InputChatTheme::InputChatTheme(t) => Some(t.emoticon),
                _ => None,
            };
            theme_log.lock().expect("lock theme").push(emoticon);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    // 1. Load catalog via account.getWallPapers.
    s.client.dispatch(ClientCommand::LoadWallpapersCatalog);
    assert!(s.tick_until(|c| {
        !c.snapshot_ref()
            .appearance_prefs
            .wallpapers_catalog
            .is_empty()
    }));
    let catalog = s.client.snapshot().appearance_prefs.wallpapers_catalog;
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].id, 9001);
    assert_eq!(catalog[0].background_color, Some(0x102030));
    assert_eq!(catalog[0].second_background_color, Some(0x405060));

    // 2. Apply Telegram wallpaper for both participants -> verify flags.4 rotation paired cleanly.
    let chosen = TelegramWallpaperEntry {
        rotation: None,
        ..catalog[0].clone()
    };
    s.client.dispatch(ClientCommand::SetChatWallpaper {
        chat: CHAT,
        action: ChatWallpaperAction::SetTelegram {
            wallpaper: chosen,
            scope: ChatWallpaperScope::ForBoth,
        },
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .appearance_prefs
            .chat_override(CHAT)
            .is_some_and(|ov| ov.telegram_wallpaper.is_some() && ov.for_both)
    }));
    {
        let calls = seen_set_wp.lock().expect("lock wp");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0], (true, false, Some(0x405060), Some(0)));
    }

    // 3. Apply a chat theme emoticon via messages.setChatTheme.
    s.client.dispatch(ClientCommand::SetChatThemeEmoticon {
        chat: CHAT,
        emoticon: Some("🌊".into()),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .appearance_prefs
            .chat_override(CHAT)
            .and_then(|ov| ov.theme_emoticon.as_deref())
            == Some("🌊")
    }));
    assert_eq!(
        *seen_themes.lock().expect("lock theme"),
        vec![Some("🌊".to_owned())]
    );

    // 4. Revert wallpaper -> sends messages.setChatWallPaper { revert: true } and clears override.
    s.client.dispatch(ClientCommand::SetChatWallpaper {
        chat: CHAT,
        action: ChatWallpaperAction::Revert,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref().appearance_prefs.updating_chat.is_none()
            && c.snapshot_ref()
                .appearance_prefs
                .chat_override(CHAT)
                .is_none()
    }));
    let calls = seen_set_wp.lock().expect("lock wp");
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1], (false, true, None, None));
}

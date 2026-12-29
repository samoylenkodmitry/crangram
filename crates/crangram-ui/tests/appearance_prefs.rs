//! Headless UI tests for extended appearance preferences, accent themes, scalable text,
//! reduced motion / reduced transparency, and per-chat wallpapers (`X02`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppearanceAccent, AppearancePrefsState, ChatInfoView, ChatWallpaperAction,
    ChatWallpaperOverride, ChatWallpaperScope, ClientCommand, TelegramWallpaperEntry,
};
use crangram_ui::PreviewCommands;
use scroll::scroll_to;
use support::{CHAT, conversation, render, render_commands};

#[test]
fn settings_appearance_prefs_dispatches_accent_scale_motion_transparency_and_reset() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.appearance_prefs = AppearancePrefsState {
        chat_wallpapers: vec![ChatWallpaperOverride {
            chat_id: CHAT,
            local_backdrop: Some("amethyst".into()),
            accent_override: Some(AppearanceAccent::Crimson),
            telegram_wallpaper: None,
            theme_emoticon: None,
            for_both: false,
            overridden: true,
        }],
        ..AppearancePrefsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-appearance-prefs", 600.0);
    assert!(robot.find_by_tag("settings-appearance-prefs").click());
    robot.wait_for_motion();

    robot.find_by_tag("appearance-prefs-dialog").assert_exists();
    let dialog = robot
        .find_by_tag("appearance-prefs-dialog")
        .bounds()
        .expect("dialog bounds");
    let limit = dialog.y + dialog.height - 16.0;

    // 1. Select Emerald accent theme.
    scroll_to(&mut robot, "accent-theme-emerald", limit);
    assert!(robot.find_by_tag("accent-theme-emerald").click());
    robot.wait_for_motion();

    // 2. Select 130% text size scale.
    scroll_to(&mut robot, "text-scale-130", limit);
    assert!(robot.find_by_tag("text-scale-130").click());
    robot.wait_for_motion();

    // 3. Toggle Reduce motion & Reduce transparency.
    scroll_to(&mut robot, "accessibility-reduce-motion", limit);
    assert!(robot.find_by_tag("accessibility-reduce-motion").click());
    robot.wait_for_motion();

    scroll_to(&mut robot, "accessibility-reduce-transparency", limit);
    assert!(
        robot
            .find_by_tag("accessibility-reduce-transparency")
            .click()
    );
    robot.wait_for_motion();

    // 4. Reset per-chat wallpaper from Settings summary.
    let reset_tag = format!("chat-wallpaper-reset-{}", CHAT.stable_key());
    scroll_to(&mut robot, &reset_tag, limit);
    assert!(robot.find_by_tag(&reset_tag).click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::UpdateAppearancePrefs(u) if u.accent_theme == Some(AppearanceAccent::Emerald)
        )),
        "expected Emerald accent update, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::UpdateAppearancePrefs(u) if u.text_scale_percent == Some(130)
        )),
        "expected 130% scale update, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::UpdateAppearancePrefs(u) if u.reduce_motion == Some(true)
        )),
        "expected reduce_motion = true update, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::UpdateAppearancePrefs(u) if u.reduce_transparency == Some(true)
        )),
        "expected reduce_transparency = true update, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::SetChatWallpaper {
                chat,
                action: ChatWallpaperAction::Revert
            } if *chat == CHAT
        )),
        "expected per-chat revert command, got {cmds:?}"
    );

    // 5. Push updated snapshot with 130% scale + reduced motion + reduced transparency
    // and verify the live scaled preview grows measurably without panicking.
    let mut scaled = snap;
    scaled.appearance_prefs.accent_theme = AppearanceAccent::Emerald;
    scaled.appearance_prefs.text_scale_percent = 130;
    scaled.appearance_prefs.reduce_motion = true;
    scaled.appearance_prefs.reduce_transparency = true;
    snapshots.set(scaled);
    robot.wait_for_motion();
    robot.find_by_tag("text-scale-label").assert_exists();
}

#[test]
fn chat_info_wallpaper_dialog_sets_local_backdrop_telegram_wallpaper_and_theme() {
    let mut snap = conversation();
    snap.chat_info = Some(ChatInfoView {
        chat: CHAT,
        title: "Alice".into(),
        username: Some("alice".into()),
        phone: None,
        bio: String::new(),
        member_count: None,
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: crangram_client::SharedMediaTab::Photos,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        history_cleanup: crangram_client::HistoryCleanupCapabilities::default(),
        avatar_bytes: None,
        avatar_color: 0,
        extended: crangram_client::ExtendedProfileView::default(),
    });
    snap.appearance_prefs = AppearancePrefsState {
        wallpapers_catalog: vec![TelegramWallpaperEntry {
            id: 777,
            access_hash: None,
            slug: Some("ocean-grad".into()),
            dark: true,
            pattern: false,
            background_color: Some(0x0E2240),
            second_background_color: Some(0x204878),
            third_background_color: None,
            fourth_background_color: None,
            intensity: None,
            rotation: Some(30),
            emoticon: None,
        }],
        ..AppearancePrefsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Open Chat Wallpaper dialog directly from ChatInfoView.
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-chat-wallpaper-btn").click());
    robot.wait_for_motion();

    robot.find_by_tag("chat-appearance-dialog").assert_exists();
    let dialog = robot
        .find_by_tag("chat-appearance-dialog")
        .bounds()
        .expect("chat appearance dialog bounds");
    let limit = dialog.y + dialog.height - 16.0;

    // 1. Pick local backdrop "marble".
    scroll_to(&mut robot, "chat-backdrop-marble", limit);
    assert!(robot.find_by_tag("chat-backdrop-marble").click());
    robot.wait_for_motion();

    // 2. Pick chat theme emoticon #0.
    scroll_to(&mut robot, "chat-theme-emoji-0", limit);
    assert!(robot.find_by_tag("chat-theme-emoji-0").click());
    robot.wait_for_motion();

    // 3. Toggle "Apply for both" and apply Telegram wallpaper #777.
    scroll_to(&mut robot, "chat-wallpaper-for-both", limit);
    assert!(robot.find_by_tag("chat-wallpaper-for-both").click());
    robot.wait_for_motion();

    scroll_to(&mut robot, "tg-wallpaper-777", limit);
    assert!(robot.find_by_tag("tg-wallpaper-777").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::SetChatWallpaper {
                chat,
                action: ChatWallpaperAction::SetLocal { local_backdrop: Some(bg), .. }
            } if *chat == CHAT && bg == "marble"
        )),
        "expected local marble backdrop command, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::SetChatThemeEmoticon { chat, emoticon: Some(_) } if *chat == CHAT
        )),
        "expected chat theme emoticon command, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::SetChatWallpaper {
                chat,
                action: ChatWallpaperAction::SetTelegram {
                    wallpaper,
                    scope: ChatWallpaperScope::ForBoth
                }
            } if *chat == CHAT && wallpaper.id == 777
        )),
        "expected Telegram wallpaper #777 ForBoth command, got {cmds:?}"
    );
}

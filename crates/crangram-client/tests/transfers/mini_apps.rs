//! Public client integration tests for Telegram Mini App launches, explicit permission prompts,
//! close confirmation guards, and attachment-menu bot management (`B02`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AttachMenuToggleAction, ClientCommand, MiniAppCloseGuard, MiniAppLaunchRequest,
    MiniAppLaunchSource, WriteAccessConsent, validate_mini_app_url,
};
use crangram_tl::api::{enums, functions, types};
use crangram_tl::wire::{TlDeserialize, TlReader, TlSerialize, TlWriter};

use super::support::{CHAT, Reply, SignedIn};

const BOT_ID: i64 = 77_001;
const BOT_HASH: i64 = 888_123;

fn serialize_boxed<T: TlSerialize>(value: &T) -> Vec<u8> {
    let mut w = TlWriter::new();
    value.serialize_boxed(&mut w);
    w.into_bytes()
}

fn bool_true_bytes() -> Vec<u8> {
    let mut w = TlWriter::new();
    w.write_bool(true);
    w.into_bytes()
}

#[test]
fn mini_app_permission_prompt_launch_close_guard_and_attach_menu_integration() {
    let seen_toggles = Arc::new(Mutex::new(Vec::<(bool, bool)>::new()));
    let seen_launches = Arc::new(Mutex::new(Vec::<(bool, Option<String>)>::new()));
    let seen_prolongs = Arc::new(Mutex::new(Vec::<i64>::new()));
    let toggle_log = Arc::clone(&seen_toggles);
    let launch_log = Arc::clone(&seen_launches);
    let prolong_log = Arc::clone(&seen_prolongs);

    let mut s = SignedIn::new(move |query| {
        let mut r = TlReader::new(query);
        let ctor = r.read_u32().unwrap_or(0);
        if ctor == functions::messages::GetAttachMenuBots::CONSTRUCTOR_ID {
            let bot_user = enums::User::User(Box::new(types::User {
                self_: false,
                contact: false,
                mutual_contact: false,
                deleted: false,
                bot: true,
                bot_chat_history: false,
                bot_nochats: false,
                verified: true,
                restricted: false,
                min: false,
                bot_inline_geo: false,
                support: false,
                scam: false,
                apply_min_photo: false,
                fake: false,
                bot_attach_menu: true,
                premium: false,
                attach_menu_enabled: false,
                bot_can_edit: false,
                close_friend: false,
                stories_hidden: false,
                stories_unavailable: true,
                contact_require_premium: false,
                bot_business: false,
                bot_has_main_app: true,
                bot_forum_view: false,
                bot_forum_can_manage_topics: false,
                bot_can_manage_bots: false,
                bot_guestchat: false,
                bot_guard: false,
                bot_forum_sidebar: false,
                id: BOT_ID,
                access_hash: Some(BOT_HASH),
                first_name: Some("Docs".into()),
                last_name: Some("MiniApp".into()),
                username: Some("docs_mini_bot".into()),
                phone: None,
                photo: None,
                status: None,
                bot_info_version: Some(1),
                restriction_reason: None,
                bot_inline_placeholder: None,
                lang_code: None,
                emoji_status: None,
                usernames: None,
                stories_max_id: None,
                color: None,
                profile_color: None,
                bot_active_users: None,
                bot_verification_icon: None,
                send_paid_messages_stars: None,
                linked_community_id: None,
            }));
            let bots = enums::AttachMenuBots::AttachMenuBots(types::AttachMenuBots {
                hash: 55,
                bots: vec![types::AttachMenuBot {
                    inactive: true,
                    has_settings: true,
                    request_write_access: true,
                    show_in_attach_menu: false,
                    show_in_side_menu: true,
                    side_menu_disclaimer_needed: true,
                    bot_id: BOT_ID,
                    short_name: "Docs".into(),
                    peer_types: Some(vec![
                        enums::AttachMenuPeerType::Pm(types::AttachMenuPeerTypePm {}),
                        enums::AttachMenuPeerType::Chat(types::AttachMenuPeerTypeChat {}),
                    ]),
                    icons: vec![],
                }],
                users: vec![bot_user],
            });
            return Reply::Result(serialize_boxed(&bots));
        }
        if ctor == functions::messages::ToggleBotInAttachMenu::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::messages::ToggleBotInAttachMenu::deserialize_boxed(&mut r)
                .expect("decode ToggleBotInAttachMenu");
            toggle_log
                .lock()
                .expect("lock toggles")
                .push((req.enabled, req.write_allowed));
            return Reply::Result(bool_true_bytes());
        }
        if ctor == functions::messages::RequestWebView::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::messages::RequestWebView::deserialize_boxed(&mut r)
                .expect("decode RequestWebView");
            launch_log
                .lock()
                .expect("lock launches")
                .push((req.from_bot_menu, req.url));
            let res = types::WebViewResultUrl {
                fullsize: true,
                fullscreen: false,
                same_origin: true,
                query_id: Some(98_765),
                url: "https://docs.example.org/app?token=abc".into(),
            };
            return Reply::Result(serialize_boxed(&res));
        }
        if ctor == functions::messages::ProlongWebView::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::messages::ProlongWebView::deserialize_boxed(&mut r)
                .expect("decode ProlongWebView");
            prolong_log
                .lock()
                .expect("lock prolongs")
                .push(req.query_id);
            return Reply::Result(bool_true_bytes());
        }
        Reply::Silence
    });

    // 1. Load attachment-menu bots via messages.getAttachMenuBots.
    s.client.dispatch(ClientCommand::LoadAttachMenuBots);
    s.client.tick();
    assert!(s.tick_until(|c| !c.snapshot_ref().mini_apps.loading_attach_menu));
    let bots = s.client.snapshot().mini_apps.attach_menu_bots;
    assert_eq!(bots.len(), 1);
    assert_eq!(bots[0].bot_id, BOT_ID);
    assert!(bots[0].inactive);
    assert!(bots[0].supports_chat(CHAT));

    // 2. Prompt launch from attach menu -> must NOT fire RequestWebView until user explicitly confirms!
    s.client
        .dispatch(ClientCommand::PromptMiniAppLaunch(MiniAppLaunchRequest {
            chat: CHAT,
            bot_id: BOT_ID,
            bot_name: "Docs MiniApp".into(),
            title: "Docs".into(),
            url: None,
            start_param: Some("open".into()),
            source: MiniAppLaunchSource::AttachMenu,
        }));
    s.client.tick();
    let prompt = s
        .client
        .snapshot()
        .mini_apps
        .permission_prompt
        .expect("permission prompt");
    assert!(prompt.requests_write_access);
    assert!(prompt.needs_attach_install);
    assert!(seen_launches.lock().expect("lock launches").is_empty());

    // 3. Confirm launch with explicit write consent -> installs attach bot AND launches WebView.
    s.client.dispatch(ClientCommand::ConfirmMiniAppLaunch(
        WriteAccessConsent::Granted,
    ));
    s.client.tick();
    assert!(s.tick_until(|c| c.snapshot_ref().mini_apps.active_session.is_some()));
    let session = s
        .client
        .snapshot()
        .mini_apps
        .active_session
        .expect("active session");
    assert_eq!(session.query_id, Some(98_765));
    assert_eq!(session.close_guard, MiniAppCloseGuard::RequireConfirm);
    assert!(!session.close_confirmation_pending);
    assert_eq!(
        *seen_toggles.lock().expect("lock toggles"),
        vec![(true, true)]
    );
    assert_eq!(seen_launches.lock().expect("lock launches").len(), 1);

    // 4. Prolong session sends messages.prolongWebView with query_id 98_765.
    s.client.dispatch(ClientCommand::ProlongMiniAppSession);
    s.client.tick();
    assert!(s.tick_until(|c| {
        c.snapshot_ref().mini_apps.status_message.as_deref() == Some("Mini App session kept alive")
    }));
    assert_eq!(*seen_prolongs.lock().expect("lock prolongs"), vec![98_765]);

    // 5. RequestCloseMiniApp pauses on close confirmation when close_guard == RequireConfirm.
    s.client.dispatch(ClientCommand::RequestCloseMiniApp);
    s.client.tick();
    let pending = s
        .client
        .snapshot()
        .mini_apps
        .active_session
        .expect("session stays open pending confirmation");
    assert!(pending.close_confirmation_pending);

    // Cancel close returns to open session; ConfirmCloseMiniApp closes it.
    s.client.dispatch(ClientCommand::CancelCloseMiniApp);
    s.client.tick();
    assert!(
        !s.client
            .snapshot()
            .mini_apps
            .active_session
            .expect("session kept open")
            .close_confirmation_pending
    );
    s.client.dispatch(ClientCommand::RequestCloseMiniApp);
    s.client.dispatch(ClientCommand::ConfirmCloseMiniApp);
    s.client.tick();
    assert!(s.client.snapshot().mini_apps.active_session.is_none());

    // 6. Remove bot from attach menu.
    s.client.dispatch(ClientCommand::ToggleAttachMenuBot {
        bot_id: BOT_ID,
        action: AttachMenuToggleAction::Remove,
    });
    s.client.tick();
    assert!(s.tick_until(|c| c.snapshot_ref().mini_apps.toggling_bot_id.is_none()));
    assert!(s.client.snapshot().mini_apps.attach_menu_bots[0].inactive);
}

#[test]
fn mini_app_rejects_paid_wallet_and_non_https_urls() {
    assert!(validate_mini_app_url("https://app.example.org/tool").is_ok());
    assert!(validate_mini_app_url("http://insecure.example.org").is_err());
    assert!(validate_mini_app_url("javascript:alert(1)").is_err());
    assert!(validate_mini_app_url("ton://transfer/abc").is_err());
    assert!(validate_mini_app_url("https://t.me/wallet/start").is_err());
}

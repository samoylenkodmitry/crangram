//! Integration tests for Telegram `@username`, `t.me/`, and `tg://` link parsing (`D09`).

use crangram_client::{
    BotStartScope, ProxyKind, StickerPackKind, TelegramDeepLink, parse_telegram_link,
};

#[test]
fn native_settings_links_open_pages_without_invoking_account_actions() {
    use crangram_client::{NotifyCategory, SettingsLink as Page, SettingsSection as Section};
    for (raw, page) in [
        ("tg://settings", Page::Overview),
        ("tg://settings/data/storage/unknown", Page::Storage),
        ("tg://settings/privacy/unknown", Page::Privacy),
        ("tg://settings/unknown/privacy", Page::Overview),
        (
            "tg://settings/devices/terminate-sessions",
            Page::Section(Section::Devices),
        ),
        (
            "tg://settings/notifications/groups",
            Page::Section(Section::Notifications(NotifyCategory::Chats)),
        ),
        ("tg://settings/stars/top-up?amount=10", Page::Stars),
        ("tg://settings/saved-messages", Page::SavedMessages),
        ("tg://stars", Page::Stars),
    ] {
        assert_eq!(
            parse_telegram_link(raw),
            Some(TelegramDeepLink::Settings(page)),
            "{raw}"
        );
    }
    assert!(parse_telegram_link("tg://settings.example/privacy").is_none());
    assert!(matches!(
        parse_telegram_link("https://t.me/settings"),
        Some(TelegramDeepLink::Username { .. })
    ));
}

#[test]
fn parses_usernames_channel_posts_and_invites() {
    assert_eq!(
        parse_telegram_link("@notmyname2"),
        Some(TelegramDeepLink::Username {
            media_time: None,
            username: "notmyname2".into(),
            message_id: None,
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/leetcode_daily"),
        Some(TelegramDeepLink::Username {
            media_time: None,
            username: "leetcode_daily".into(),
            message_id: None,
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/leetcode_daily/42"),
        Some(TelegramDeepLink::Username {
            media_time: None,
            username: "leetcode_daily".into(),
            message_id: Some(42),
        })
    );
    assert_eq!(
        parse_telegram_link("t.me/s/durov/100"),
        Some(TelegramDeepLink::Username {
            media_time: None,
            username: "durov".into(),
            message_id: Some(100),
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/+AbCdEf123"),
        Some(TelegramDeepLink::Invite {
            hash: "AbCdEf123".into(),
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/joinchat/XYZ_999"),
        Some(TelegramDeepLink::Invite {
            hash: "XYZ_999".into(),
        })
    );
    assert_eq!(
        parse_telegram_link("tg://resolve?domain=durov&post=7"),
        Some(TelegramDeepLink::Username {
            media_time: None,
            username: "durov".into(),
            message_id: Some(7),
        })
    );
    assert_eq!(
        parse_telegram_link("tg://join?invite=SecretHash"),
        Some(TelegramDeepLink::Invite {
            hash: "SecretHash".into(),
        })
    );
    assert_eq!(parse_telegram_link("https://example.com/durov"), None);
    assert_eq!(parse_telegram_link("@ab"), None);
}

#[test]
fn mixed_case_hosts_and_fragments_keep_the_target_message() {
    assert_eq!(
        parse_telegram_link("HTTPS://T.Me/public_test/87#anchor"),
        parse_telegram_link("t.me/public_test/87"),
    );
}

#[test]
fn invalid_or_ambiguous_post_links_never_jump_to_a_different_message() {
    for url in [
        "https://t.me/public_test/0",
        "https://t.me/public_test/-9",
        "https://t.me/public_test/999999999999",
        "https://t.me/public_test/17/not-a-post",
        "https://t.me/public_test/17/82/45",
        "https://t.me/public_test/17/82?thread=18",
        "tg://resolve?domain=public_test&post=82&post=83",
        "tg://privatepost?channel=7&thread=11",
        "https://t.me.example.org/public_test/17/82",
    ] {
        assert_eq!(parse_telegram_link(url), None, "{url}");
    }
}

#[test]
fn equivalent_topic_urls_keep_the_thread_and_post_separate() {
    for raw in [
        "https://t.me/public_test/17/82",
        "https://telegram.me/public_test/82?thread=17&single",
        "tg://resolve?thread=17&post=82&domain=public_test",
        "t.me/s/public_test/17/82#fragment",
    ] {
        assert_eq!(
            parse_telegram_link(raw),
            Some(TelegramDeepLink::Topic {
                media_time: None,
                username: "public_test".into(),
                topic_id: 17,
                message_id: 82,
            }),
            "{raw}"
        );
    }
    for raw in [
        "t.me/c/77/17/82",
        "https://t.me/c/77/82?thread=17",
        "tg://privatepost?channel=77&post=82&thread=17",
    ] {
        assert_eq!(
            parse_telegram_link(raw),
            Some(TelegramDeepLink::ChannelPost {
                media_time: None,
                channel_id: 77,
                topic_id: Some(17),
                message_id: 82,
            }),
            "{raw}"
        );
    }
    assert_eq!(
        parse_telegram_link("t.me/c/77/82"),
        Some(TelegramDeepLink::ChannelPost {
            media_time: None,
            channel_id: 77,
            topic_id: None,
            message_id: 82,
        })
    );
}

#[test]
fn parses_bot_share_proxy_sticker_story_folder_and_call_links() {
    assert_eq!(
        parse_telegram_link("https://t.me/my_helper_bot?start=ref_42"),
        Some(TelegramDeepLink::BotStart {
            username: "my_helper_bot".into(),
            param: Some("ref_42".into()),
            scope: BotStartScope::Direct,
        })
    );
    assert_eq!(
        parse_telegram_link("tg://resolve?domain=my_helper_bot&startgroup=grp_1"),
        Some(TelegramDeepLink::BotStart {
            username: "my_helper_bot".into(),
            param: Some("grp_1".into()),
            scope: BotStartScope::Group,
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/my_helper_bot?startchannel"),
        Some(TelegramDeepLink::BotStart {
            username: "my_helper_bot".into(),
            param: None,
            scope: BotStartScope::Channel,
        })
    );

    assert_eq!(
        parse_telegram_link("https://t.me/share/url?url=https%3A%2F%2Fexample.org&text=Check+this"),
        Some(TelegramDeepLink::Share {
            url: Some("https://example.org".into()),
            text: Some("Check this".into()),
        })
    );
    assert_eq!(
        parse_telegram_link("tg://msg_url?url=https%3A%2F%2Fexample.org&text=Hello%20World"),
        Some(TelegramDeepLink::Share {
            url: Some("https://example.org".into()),
            text: Some("Hello World".into()),
        })
    );

    assert_eq!(
        parse_telegram_link("https://t.me/addstickers/CatPack"),
        Some(TelegramDeepLink::StickerPack {
            short_name: "CatPack".into(),
            kind: StickerPackKind::Stickers,
        })
    );
    assert_eq!(
        parse_telegram_link("tg://addemoji?set=FancyEmoji"),
        Some(TelegramDeepLink::StickerPack {
            short_name: "FancyEmoji".into(),
            kind: StickerPackKind::CustomEmoji,
        })
    );

    assert_eq!(
        parse_telegram_link("https://t.me/alice/s/45"),
        Some(TelegramDeepLink::Story {
            username: "alice".into(),
            story_id: 45,
        })
    );
    assert_eq!(
        parse_telegram_link("tg://story?domain=alice&id=45"),
        Some(TelegramDeepLink::Story {
            username: "alice".into(),
            story_id: 45,
        })
    );

    assert_eq!(
        parse_telegram_link("https://t.me/addlist/folderSlug99"),
        Some(TelegramDeepLink::FolderInvite {
            slug: "folderSlug99".into(),
        })
    );
    assert_eq!(
        parse_telegram_link("tg://addlist?slug=folderSlug99"),
        Some(TelegramDeepLink::FolderInvite {
            slug: "folderSlug99".into(),
        })
    );

    assert_eq!(
        parse_telegram_link("https://t.me/rust_community?videochat=live42"),
        Some(TelegramDeepLink::Call {
            username: Some("rust_community".into()),
            slug: Some("live42".into()),
            video: true,
        })
    );
    assert_eq!(
        parse_telegram_link("tg://call?slug=callRoom9&video=1"),
        Some(TelegramDeepLink::Call {
            username: None,
            slug: Some("callRoom9".into()),
            video: true,
        })
    );
}

#[test]
fn proxy_links_redact_secrets_and_passwords_in_debug() {
    let mtproto =
        parse_telegram_link("https://t.me/proxy?server=1.2.3.4&port=443&secret=dddeadbeef99")
            .expect("mtproto proxy");
    let socks = parse_telegram_link(
        "tg://socks?server=proxy.example.org&port=1080&user=alice&pass=TopSecretPass123",
    )
    .expect("socks5 proxy");

    assert_eq!(
        mtproto,
        TelegramDeepLink::Proxy {
            server: "1.2.3.4".into(),
            port: 443,
            kind: ProxyKind::MtProto {
                secret: "dddeadbeef99".into(),
            },
        }
    );
    assert_eq!(
        socks,
        TelegramDeepLink::Proxy {
            server: "proxy.example.org".into(),
            port: 1080,
            kind: ProxyKind::Socks5 {
                username: Some("alice".into()),
                password: Some("TopSecretPass123".into()),
            },
        }
    );

    let mtproto_dbg = format!("{mtproto:?}");
    let socks_dbg = format!("{socks:?}");
    assert!(!mtproto_dbg.contains("dddeadbeef99"), "{mtproto_dbg}");
    assert!(mtproto_dbg.contains("<redacted>"), "{mtproto_dbg}");
    assert!(!socks_dbg.contains("TopSecretPass123"), "{socks_dbg}");
    assert!(socks_dbg.contains("<redacted>"), "{socks_dbg}");
}

#[test]
fn message_times_follow_telegram_links_and_preserve_the_exact_post() {
    use std::time::Duration;

    use crangram_client::ChatId;
    let at = Duration::from_millis(4_990_895);
    // GIO may add a slash between the action and the query.
    let launched = parse_telegram_link("tg://resolve/?domain=public_test&post=45&t=1m23s");
    assert!(launched.is_some());
    assert_eq!(
        launched,
        parse_telegram_link("https://t.me/public_test/45?t=83")
    );
    for time in ["4990", "83:10", "83%3A10", "1h23m10s"] {
        let target = parse_telegram_link(&format!("https://t.me/public_test/17/82?t={time}"));
        assert_eq!(
            target,
            Some(TelegramDeepLink::Topic {
                username: "public_test".into(),
                topic_id: 17,
                message_id: 82,
                media_time: Some(Duration::from_secs(at.as_secs())),
            })
        );
        assert_eq!(
            target,
            parse_telegram_link(&format!(
                "tg://resolve?domain=public_test&thread=17&post=82&t={time}"
            ))
        );
    }
    let chat = ChatId::Channel(77);
    let private = TelegramDeepLink::video_url(chat, None, Some(17), 82, at).expect("private post");
    assert_eq!(private, "https://t.me/c/77/17/82?t=4990");
    assert_eq!(
        parse_telegram_link(&private),
        parse_telegram_link("tg://privatepost?channel=77&post=82&thread=17&t=1h23m10s")
    );
    let public =
        TelegramDeepLink::video_url(chat, Some("public_test"), None, 82, at).expect("public post");
    assert_eq!(public, "https://t.me/public_test/82?t=4990");
    assert!(TelegramDeepLink::video_url(ChatId::User(77), None, None, 82, at).is_none());
    assert!(TelegramDeepLink::video_url(chat, None, None, -1, at).is_none());
    assert!(TelegramDeepLink::video_url(chat, None, Some(0), 82, at).is_none());
    for invalid in [
        "",
        "-1",
        "0:60",
        "18446744073709551615h3s",
        "3&t=4",
        "15&comment=2",
        "+5",
        "1m",
        "1h:4",
    ] {
        assert_eq!(
            parse_telegram_link(&format!("t.me/public_test/82?t={invalid}")),
            parse_telegram_link("t.me/public_test/82"),
            "{invalid}"
        );
    }
}

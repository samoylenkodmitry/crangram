//! Integration tests for Telegram `@username`, `t.me/`, and `tg://` link parsing (`D09`).

use crangram_client::{
    BotStartScope, ProxyKind, StickerPackKind, TelegramDeepLink, parse_telegram_link,
};

#[test]
fn parses_usernames_channel_posts_and_invites() {
    assert_eq!(
        parse_telegram_link("@notmyname2"),
        Some(TelegramDeepLink::Username {
            username: "notmyname2".into(),
            message_id: None,
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/leetcode_daily"),
        Some(TelegramDeepLink::Username {
            username: "leetcode_daily".into(),
            message_id: None,
        })
    );
    assert_eq!(
        parse_telegram_link("https://t.me/leetcode_daily/42"),
        Some(TelegramDeepLink::Username {
            username: "leetcode_daily".into(),
            message_id: Some(42),
        })
    );
    assert_eq!(
        parse_telegram_link("t.me/s/durov/100"),
        Some(TelegramDeepLink::Username {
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

//! Integration tests for Telegram `@username`, `t.me/`, and `tg://` link parsing.

use crangram_client::{TelegramDeepLink, parse_telegram_link};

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

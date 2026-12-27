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

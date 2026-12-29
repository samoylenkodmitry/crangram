//! Telegram chat and post destinations. Both URL schemes carry the same post address.

/// A destination parsed from a Telegram link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TelegramDeepLink {
    /// A public peer or a post outside a specific thread.
    Username {
        /// Username without the leading at sign.
        username: String,
        /// Post to reveal after opening the chat.
        message_id: Option<i64>,
    },
    /// A message inside a public forum topic.
    Topic {
        /// Public group username.
        username: String,
        /// ID of the thread root.
        topic_id: i32,
        /// ID of the actual post.
        message_id: i32,
    },
    /// A message in a channel or group whose access data must already be available.
    ChannelPost {
        /// Telegram channel ID without a prefix.
        channel_id: i64,
        /// Optional thread root.
        topic_id: Option<i32>,
        /// ID of the post.
        message_id: i32,
    },
    /// A private invitation.
    Invite {
        /// Invite hash without the leading plus.
        hash: String,
    },
}

fn telegram_host(host: &str) -> bool {
    [
        "t.me",
        "www.t.me",
        "telegram.me",
        "www.telegram.me",
        "telegram.dog",
    ]
    .iter()
    .any(|name| host.eq_ignore_ascii_case(name))
}

impl TelegramDeepLink {
    /// Returns the link to the creation message of a forum topic. General uses
    /// its reserved ID. A private address grants no access to nonmembers.
    /// See <https://core.telegram.org/api/links#forum-topic-links>.
    #[must_use]
    pub fn forum_topic_url(
        chat: crate::ChatId,
        public_name: Option<&str>,
        topic_id: i32,
    ) -> Option<String> {
        let crate::ChatId::Channel(channel_id) = chat else {
            return None;
        };
        if channel_id <= 0 || topic_id <= 0 {
            return None;
        }
        match public_name.filter(|name| !name.is_empty()) {
            Some(name) if valid_username(name) => Some(format!("https://t.me/{name}/{topic_id}")),
            Some(_) => None,
            None => Some(format!("https://t.me/c/{channel_id}/{topic_id}")),
        }
    }

    /// Identifies Telegram URLs even while the user edits their paths. Search
    /// clients must keep unfinished invitation links out of directory queries.
    #[must_use]
    pub fn is_telegram_url(raw: &str) -> bool {
        let raw = raw.trim();
        let (scheme, rest) = raw.split_once("://").unwrap_or(("https", raw));
        scheme.eq_ignore_ascii_case("tg")
            || ((scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
                && rest
                    .split_once('/')
                    .is_some_and(|(host, _)| telegram_host(host)))
    }
}

/// Parses Telegram usernames, web links and native deep links.
///
/// Post and thread IDs must fit a positive Telegram message ID. Ambiguous
/// paths fail as a whole so a partial link never opens a different message.
#[must_use]
pub fn parse_telegram_link(raw: &str) -> Option<TelegramDeepLink> {
    let trimmed = raw.trim().trim_end_matches(['/', '.', ',', ')', ']', ';']);
    let link = trimmed.split('#').next()?;
    if let Some(user) = link.strip_prefix('@') {
        return username(user, None, None);
    }
    let (address, query) = link.split_once('?').unwrap_or((link, ""));
    let (scheme, rest) = address.split_once("://").unwrap_or(("https", address));
    if scheme.eq_ignore_ascii_case("tg") {
        return native(rest.trim_end_matches('/'), query);
    }
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (host, path) = rest.split_once('/')?;
    if !telegram_host(host) {
        return None;
    }
    let path = path.trim_end_matches('/');
    if let Some(hash) = path
        .strip_prefix('+')
        .or_else(|| path.strip_prefix("joinchat/"))
    {
        return invite(hash);
    }
    let mut segments = path.strip_prefix("s/").unwrap_or(path).split('/');
    let user = segments.next()?;
    let channel = if user == "c" {
        Some(positive(segments.next()?)?)
    } else {
        None
    };
    let (thread, post) = match (segments.next(), segments.next(), segments.next()) {
        (None, None, None) => (None, None),
        (Some(id), None, None) => (None, Some(positive(id)?)),
        (Some(root), Some(id), None) => (Some(positive(root)?), Some(positive(id)?)),
        _ => return None,
    };
    let query_thread = optional_id(query, "thread")?;
    if thread.is_some() && query_thread.is_some() && thread != query_thread {
        return None;
    }
    let thread = thread.or(query_thread);
    match channel {
        Some(channel_id) => Some(TelegramDeepLink::ChannelPost {
            channel_id,
            topic_id: thread,
            message_id: post?,
        }),
        None => username(user, thread, post),
    }
}

fn native(action: &str, query: &str) -> Option<TelegramDeepLink> {
    if action.eq_ignore_ascii_case("join") {
        return invite(parameter(query, "invite")??);
    }
    let thread = optional_id(query, "thread")?;
    let post = optional_id(query, "post")?;
    if action.eq_ignore_ascii_case("resolve") {
        username(parameter(query, "domain")??, thread, post)
    } else if action.eq_ignore_ascii_case("privatepost") {
        Some(TelegramDeepLink::ChannelPost {
            channel_id: positive(parameter(query, "channel")??)?,
            topic_id: thread,
            message_id: post?,
        })
    } else {
        None
    }
}

fn valid_username(user: &str) -> bool {
    (3..=32).contains(&user.len()) && user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn username(user: &str, thread: Option<i32>, post: Option<i32>) -> Option<TelegramDeepLink> {
    if !valid_username(user) {
        return None;
    }
    let username = user.to_owned();
    Some(match thread {
        Some(topic_id) => TelegramDeepLink::Topic {
            username,
            topic_id,
            message_id: post?,
        },
        None => TelegramDeepLink::Username {
            username,
            message_id: post.map(i64::from),
        },
    })
}

fn invite(hash: &str) -> Option<TelegramDeepLink> {
    (!hash.is_empty()
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then(|| TelegramDeepLink::Invite {
        hash: hash.to_owned(),
    })
}

pub(crate) fn positive<T: std::str::FromStr + Ord + From<u8>>(value: &str) -> Option<T> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|n| *n > T::from(0))
}

fn parameter<'a>(query: &'a str, name: &str) -> Option<Option<&'a str>> {
    let mut values = query
        .split('&')
        .map(|s| s.split_once('=').unwrap_or((s, "")))
        .filter_map(|(key, value)| (key == name).then_some(value));
    let value = values.next();
    values.next().is_none().then_some(value)
}

fn optional_id(query: &str, name: &str) -> Option<Option<i32>> {
    match parameter(query, name)? {
        Some(id) => Some(Some(positive(id)?)),
        None => Some(None),
    }
}

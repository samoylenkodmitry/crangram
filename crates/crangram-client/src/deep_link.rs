//! Telegram chat, post, bot, share, proxy, sticker pack, story, folder, call, and private
//! invite destinations. Both `https://t.me/...` and `tg://...` URL schemes are supported (`D09`).

mod settings;
use std::{fmt, time::Duration};

pub use settings::{SettingsLink, SettingsSection};

/// Target scope for a bot start deep link (`?start`, `?startgroup`, `?startchannel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotStartScope {
    /// Start the bot in a direct chat (`?start=...`).
    Direct,
    /// Add/start the bot in a group (`?startgroup=...`).
    Group,
    /// Add/start the bot in a channel (`?startchannel`).
    Channel,
}

/// Kind of Telegram sticker or custom emoji pack referenced by a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerPackKind {
    /// Standard or animated sticker pack (`t.me/addstickers/<name>`).
    Stickers,
    /// Custom emoji pack (`t.me/addemoji/<name>`).
    CustomEmoji,
}

/// Proxy protocol and credentials parsed from a `t.me/proxy` or `t.me/socks` link.
///
/// Secrets and passwords are redacted in [`Debug`] output.
#[derive(Clone, PartialEq, Eq)]
pub enum ProxyKind {
    /// Telegram MTProto proxy (`server`, `port`, `secret`).
    MtProto {
        /// Hex or base64 MTProto secret.
        secret: String,
    },
    /// SOCKS5 proxy (`server`, `port`, optional `username` and `password`).
    Socks5 {
        /// Optional SOCKS5 username.
        username: Option<String>,
        /// Optional SOCKS5 password.
        password: Option<String>,
    },
}

impl fmt::Debug for ProxyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MtProto { secret } => f
                .debug_struct("MtProto")
                .field("secret", &(!secret.is_empty()).then_some("<redacted>"))
                .finish(),
            Self::Socks5 { username, password } => f
                .debug_struct("Socks5")
                .field("username", username)
                .field("password", &password.as_ref().map(|_| "<redacted>"))
                .finish(),
        }
    }
}

/// A gift slug can be redeemed. Diagnostic output must omit its value.
#[derive(Clone, PartialEq, Eq)]
pub struct GiftCode(pub(crate) String);

impl fmt::Debug for GiftCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GiftCode(<redacted>)")
    }
}

/// A destination parsed from a Telegram link (`D09`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TelegramDeepLink {
    /// A local settings page for the active account.
    Settings(SettingsLink),
    /// A business chat with a suggested message.
    BusinessChat {
        /// Public link identifier passed to Telegram.
        slug: String,
    },
    /// A public auction link with its Telegram slug.
    GiftAuction {
        /// Telegram auction identifier.
        slug: String,
    },
    /// A read-only Telegram Premium gift check.
    GiftCode(GiftCode),
    /// A public peer or a post outside a specific thread.
    Username {
        /// Username without the leading at sign.
        username: String,
        /// Post to reveal after opening the chat.
        message_id: Option<i64>,
        /// Optional start time for a playable message.
        media_time: Option<Duration>,
    },
    /// A message inside a public forum topic.
    Topic {
        /// Public group username.
        username: String,
        /// ID of the thread root.
        topic_id: i32,
        /// ID of the actual post.
        message_id: i32,
        /// Optional start time for a playable message.
        media_time: Option<Duration>,
    },
    /// A message in a channel or group whose access data must already be available.
    ChannelPost {
        /// Telegram channel ID without a prefix.
        channel_id: i64,
        /// Optional thread root.
        topic_id: Option<i32>,
        /// ID of the post.
        message_id: i32,
        /// Optional start time for a playable message.
        media_time: Option<Duration>,
    },
    /// A private invitation (`t.me/+hash`, `t.me/joinchat/hash`, `tg://join?invite=hash`).
    Invite {
        /// Invite hash without the leading plus.
        hash: String,
    },
    /// A bot deep link with start parameter (`t.me/bot?start=...`, `?startgroup=...`, `?startchannel`).
    BotStart {
        /// Bot username without `@`.
        username: String,
        /// Optional start payload passed to `messages.startBot`.
        param: Option<String>,
        /// Direct chat, group, or channel start target.
        scope: BotStartScope,
    },
    /// A share intent (`t.me/share/url?url=...&text=...`, `tg://msg_url?...`).
    Share {
        /// Optional shared URL.
        url: Option<String>,
        /// Optional accompanying share text.
        text: Option<String>,
    },
    /// A Telegram MTProto or SOCKS5 proxy configuration link.
    Proxy {
        /// Proxy hostname or IP address.
        server: String,
        /// Proxy TCP port.
        port: u16,
        /// Protocol and masked credentials.
        kind: ProxyKind,
    },
    /// A sticker pack or custom emoji pack link (`t.me/addstickers/...`, `t.me/addemoji/...`).
    StickerPack {
        /// Pack short name.
        short_name: String,
        /// Stickers vs. custom emoji pack.
        kind: StickerPackKind,
    },
    /// A public story link (`t.me/<user>/s/<id>`, `tg://story?domain=<user>&id=<id>`).
    Story {
        /// Story author username without `@`.
        username: String,
        /// Story identifier.
        story_id: i32,
    },
    /// A shareable chat folder invite link (`t.me/addlist/<slug>`, `tg://addlist?slug=<slug>`).
    FolderInvite {
        /// Folder invite slug.
        slug: String,
    },
    /// A group call, voice chat, or livestream link (`t.me/call/<slug>`, `t.me/<user>?voicechat`).
    Call {
        /// Optional host channel/group username.
        username: Option<String>,
        /// Optional call join slug.
        slug: Option<String>,
        /// Whether video/livestream mode is requested.
        video: bool,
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
    /// A link to the current video position in a public or members-only channel or forum.
    #[must_use]
    pub fn video_url(
        chat: crate::ChatId,
        public_name: Option<&str>,
        topic_id: Option<i32>,
        message_id: i64,
        position: Duration,
    ) -> Option<String> {
        let id = i32::try_from(message_id).ok().filter(|id| *id > 0)?;
        let path = match topic_id {
            Some(topic) => format!("{}/{id}", Self::forum_topic_url(chat, public_name, topic)?),
            None => Self::forum_topic_url(chat, public_name, id)?,
        };
        Some(format!("{path}?t={}", position.as_secs()))
    }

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
        return username(user, None, None, "");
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
    if let Some(slug) = path.strip_prefix("m/") {
        return business_chat(slug);
    }
    if path == "m" {
        return None;
    }
    if let Some(slug) = path.strip_prefix("auction/") {
        return auction(slug);
    }
    if path.eq_ignore_ascii_case("auction") || path.eq_ignore_ascii_case("giftcode") {
        return None;
    }
    if let Some(slug) = path.strip_prefix("giftcode/") {
        return gift_code(slug);
    }
    if let Some(slug) = path.strip_prefix("addlist/") {
        return folder_invite(slug);
    }
    if let Some(short_name) = path.strip_prefix("addstickers/") {
        return sticker_pack(short_name, StickerPackKind::Stickers);
    }
    if let Some(short_name) = path.strip_prefix("addemoji/") {
        return sticker_pack(short_name, StickerPackKind::CustomEmoji);
    }
    if let Some(slug) = path.strip_prefix("call/") {
        return call_slug(slug);
    }
    if path.eq_ignore_ascii_case("share") || path.eq_ignore_ascii_case("share/url") {
        return share_intent(query);
    }
    if path.eq_ignore_ascii_case("proxy") {
        return mtproto_proxy(query);
    }
    if path.eq_ignore_ascii_case("socks") {
        return socks_proxy(query);
    }

    let mut segments = path.strip_prefix("s/").unwrap_or(path).split('/');
    let user = segments.next()?;
    let channel = if user == "c" {
        Some(positive(segments.next()?)?)
    } else {
        None
    };
    let s1 = segments.next();
    let s2 = segments.next();
    let s3 = segments.next();

    // Public story URL: `t.me/<username>/s/<story_id>`.
    if channel.is_none()
        && s1 == Some("s")
        && let Some(id_str) = s2
        && s3.is_none()
    {
        return story(user, id_str);
    }

    let (thread, post) = match (s1, s2, s3) {
        (None, None, None) => (None, None),
        (Some(id), None, None) => (None, Some(positive(id)?)),
        (Some(root), Some(id), None) => (Some(positive(root)?), Some(positive(id)?)),
        _ => return None,
    };

    if channel.is_none() && thread.is_none() && post.is_none() && !query.is_empty() {
        if let Some(bot) = bot_start(user, query)? {
            return Some(bot);
        }
        if let Some(call) = peer_call(user, query)? {
            return Some(call);
        }
    }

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
            media_time: media_time(query),
        }),
        None => username(user, thread, post, query),
    }
}

fn native(action: &str, query: &str) -> Option<TelegramDeepLink> {
    if let Some(page) = SettingsLink::parse(action) {
        return Some(TelegramDeepLink::Settings(page));
    }
    if action.eq_ignore_ascii_case("join") {
        return invite(parameter(query, "invite")??);
    }
    if action.eq_ignore_ascii_case("message") {
        return business_chat(parameter(query, "slug")??);
    }
    if action.eq_ignore_ascii_case("stargift_auction") {
        return auction(parameter(query, "slug")??);
    }
    if action.eq_ignore_ascii_case("giftcode") {
        return gift_code(parameter(query, "slug")??);
    }
    if action.eq_ignore_ascii_case("addlist") {
        return folder_invite(parameter(query, "slug")??);
    }
    if action.eq_ignore_ascii_case("addstickers") {
        return sticker_pack(parameter(query, "set")??, StickerPackKind::Stickers);
    }
    if action.eq_ignore_ascii_case("addemoji") {
        return sticker_pack(parameter(query, "set")??, StickerPackKind::CustomEmoji);
    }
    if action.eq_ignore_ascii_case("msg_url") {
        return share_intent(query);
    }
    if action.eq_ignore_ascii_case("proxy") {
        return mtproto_proxy(query);
    }
    if action.eq_ignore_ascii_case("socks") {
        return socks_proxy(query);
    }
    if action.eq_ignore_ascii_case("story") {
        return story(parameter(query, "domain")??, parameter(query, "id")??);
    }
    if action.eq_ignore_ascii_case("call") {
        let slug = parameter(query, "slug")??;
        let video = matches!(parameter(query, "video")?, Some("1" | "true" | ""));
        return valid_slug(slug).then(|| TelegramDeepLink::Call {
            username: None,
            slug: Some(slug.to_owned()),
            video,
        });
    }
    let thread = optional_id(query, "thread")?;
    let post = optional_id(query, "post")?;
    if action.eq_ignore_ascii_case("resolve") {
        let domain = parameter(query, "domain")??;
        if thread.is_none() && post.is_none() {
            if let Some(bot) = bot_start(domain, query)? {
                return Some(bot);
            }
            if let Some(call) = peer_call(domain, query)? {
                return Some(call);
            }
        }
        username(domain, thread, post, query)
    } else if action.eq_ignore_ascii_case("privatepost") {
        Some(TelegramDeepLink::ChannelPost {
            channel_id: positive(parameter(query, "channel")??)?,
            topic_id: thread,
            message_id: post?,
            media_time: media_time(query),
        })
    } else {
        None
    }
}

fn valid_username(user: &str) -> bool {
    (3..=32).contains(&user.len()) && user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn username(
    user: &str,
    thread: Option<i32>,
    post: Option<i32>,
    query: &str,
) -> Option<TelegramDeepLink> {
    if !valid_username(user) {
        return None;
    }
    let username = user.to_owned();
    Some(match thread {
        Some(topic_id) => TelegramDeepLink::Topic {
            username,
            topic_id,
            message_id: post?,
            media_time: media_time(query),
        },
        None => TelegramDeepLink::Username {
            username,
            message_id: post.map(i64::from),
            media_time: post.and_then(|_| media_time(query)),
        },
    })
}

fn invite(hash: &str) -> Option<TelegramDeepLink> {
    valid_slug(hash).then(|| TelegramDeepLink::Invite {
        hash: hash.to_owned(),
    })
}

fn business_chat(slug: &str) -> Option<TelegramDeepLink> {
    valid_slug(slug).then(|| TelegramDeepLink::BusinessChat {
        slug: slug.to_owned(),
    })
}

fn auction(slug: &str) -> Option<TelegramDeepLink> {
    valid_slug(slug).then(|| TelegramDeepLink::GiftAuction {
        slug: slug.to_owned(),
    })
}

pub(crate) fn gift_code(slug: &str) -> Option<TelegramDeepLink> {
    valid_slug(slug).then(|| TelegramDeepLink::GiftCode(GiftCode(slug.to_owned())))
}

fn folder_invite(slug: &str) -> Option<TelegramDeepLink> {
    valid_slug(slug).then(|| TelegramDeepLink::FolderInvite {
        slug: slug.to_owned(),
    })
}

fn sticker_pack(short_name: &str, kind: StickerPackKind) -> Option<TelegramDeepLink> {
    valid_slug(short_name).then(|| TelegramDeepLink::StickerPack {
        short_name: short_name.to_owned(),
        kind,
    })
}

fn story(user: &str, id_str: &str) -> Option<TelegramDeepLink> {
    if !valid_username(user) {
        return None;
    }
    Some(TelegramDeepLink::Story {
        username: user.to_owned(),
        story_id: positive(id_str)?,
    })
}

fn call_slug(slug: &str) -> Option<TelegramDeepLink> {
    valid_slug(slug).then(|| TelegramDeepLink::Call {
        username: None,
        slug: Some(slug.to_owned()),
        video: false,
    })
}

fn bot_start(user: &str, query: &str) -> Option<Option<TelegramDeepLink>> {
    let direct = parameter(query, "start")?;
    let group = parameter(query, "startgroup")?;
    let channel = parameter(query, "startchannel")?;
    let present = usize::from(direct.is_some())
        + usize::from(group.is_some())
        + usize::from(channel.is_some());
    if present == 0 {
        return Some(None);
    }
    if present > 1 || !valid_username(user) {
        return None;
    }
    let (raw_param, scope) = if let Some(p) = direct {
        (p, BotStartScope::Direct)
    } else if let Some(p) = group {
        (p, BotStartScope::Group)
    } else if let Some(p) = channel {
        (p, BotStartScope::Channel)
    } else {
        return Some(None);
    };
    let decoded = percent_decode(raw_param);
    let param = (!decoded.trim().is_empty()).then_some(decoded);
    Some(Some(TelegramDeepLink::BotStart {
        username: user.to_owned(),
        param,
        scope,
    }))
}

fn peer_call(user: &str, query: &str) -> Option<Option<TelegramDeepLink>> {
    let voice = parameter(query, "voicechat")?;
    let video = parameter(query, "videochat")?;
    let live = parameter(query, "livestream")?;
    let present =
        usize::from(voice.is_some()) + usize::from(video.is_some()) + usize::from(live.is_some());
    if present == 0 {
        return Some(None);
    }
    if present > 1 || !valid_username(user) {
        return None;
    }
    let (raw_slug, is_video) = if let Some(s) = voice {
        (s, false)
    } else if let Some(s) = video {
        (s, true)
    } else if let Some(s) = live {
        (s, true)
    } else {
        return Some(None);
    };
    let slug = if raw_slug.is_empty() {
        None
    } else if valid_slug(raw_slug) {
        Some(raw_slug.to_owned())
    } else {
        return None;
    };
    Some(Some(TelegramDeepLink::Call {
        username: Some(user.to_owned()),
        slug,
        video: is_video,
    }))
}

fn share_intent(query: &str) -> Option<TelegramDeepLink> {
    let url = parameter(query, "url")?
        .map(percent_decode)
        .filter(|s| !s.trim().is_empty());
    let text = parameter(query, "text")?
        .map(percent_decode)
        .filter(|s| !s.trim().is_empty());
    if url.is_none() && text.is_none() {
        return None;
    }
    Some(TelegramDeepLink::Share { url, text })
}

fn mtproto_proxy(query: &str) -> Option<TelegramDeepLink> {
    let server = percent_decode(parameter(query, "server")??);
    let port: u16 = parameter(query, "port")??.parse().ok()?;
    let secret = percent_decode(parameter(query, "secret")??);
    if server.trim().is_empty() || port == 0 || secret.trim().is_empty() {
        return None;
    }
    Some(TelegramDeepLink::Proxy {
        server,
        port,
        kind: ProxyKind::MtProto { secret },
    })
}

fn socks_proxy(query: &str) -> Option<TelegramDeepLink> {
    let server = percent_decode(parameter(query, "server")??);
    let port: u16 = parameter(query, "port")??.parse().ok()?;
    if server.trim().is_empty() || port == 0 {
        return None;
    }
    let username = parameter(query, "user")?
        .map(percent_decode)
        .filter(|s| !s.is_empty());
    let password = parameter(query, "pass")?
        .map(percent_decode)
        .filter(|s| !s.is_empty());
    Some(TelegramDeepLink::Proxy {
        server,
        port,
        kind: ProxyKind::Socks5 { username, password },
    })
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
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
        .filter(|part| !part.is_empty())
        .map(|s| s.split_once('=').unwrap_or((s, "")))
        .filter_map(|(key, value)| (key == name).then_some(value));
    let value = values.next();
    values.next().is_none().then_some(value)
}

// Ignore a malformed time without losing navigation to the message.
fn media_time(query: &str) -> Option<Duration> {
    // A comment points to the discussion group, not the media in the parent post.
    if parameter(query, "comment")?.is_some() {
        return None;
    }
    let raw = percent_decode(parameter(query, "t")??);
    fn digits(value: &str) -> Option<u64> {
        value
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| value.parse().ok())
            .flatten()
    }
    fn part(value: &str) -> Option<u64> {
        digits(value).filter(|n| value.len() <= 2 && *n < 60)
    }
    let seconds = if let Some((minutes, seconds)) = raw.split_once(':') {
        digits(minutes)?
            .checked_mul(60)?
            .checked_add(part(seconds)?)?
    } else if let Some(clock) = raw.strip_suffix('s') {
        let (hours, rest) = match clock.split_once('h') {
            Some((h, rest)) => (digits(h)?, rest),
            None => (0, clock),
        };
        let (minutes, seconds) = match rest.split_once('m') {
            Some((m, rest)) => (part(m)?, rest),
            None => (0, rest),
        };
        hours
            .checked_mul(3600)?
            .checked_add(minutes * 60 + part(seconds)?)?
    } else {
        digits(&raw)?
    };
    Some(Duration::from_secs(seconds))
}

fn optional_id(query: &str, name: &str) -> Option<Option<i32>> {
    match parameter(query, name)? {
        Some(id) => Some(Some(positive(id)?)),
        None => Some(None),
    }
}

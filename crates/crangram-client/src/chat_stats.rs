//! Channel and supergroup statistics, async chart loading, and public post forward details (`G10`).

use std::collections::HashMap;

use crate::ChatId;

/// Default page size for `stats.getMessagePublicForwards`.
pub const PUBLIC_FORWARDS_PAGE_LIMIT: i32 = 25;

/// Period covered by channel or supergroup statistics (Unix timestamps in seconds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsDateRange {
    /// Start of the statistics window (Unix timestamp, seconds).
    pub min_date: i32,
    /// End of the statistics window (Unix timestamp, seconds).
    pub max_date: i32,
}

/// Scalar KPI metric comparing the current window against the previous window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatsMetricValue {
    /// Value during the current reporting period.
    pub current: f64,
    /// Value during the previous reporting period.
    pub previous: f64,
    /// Signed difference (`current - previous`).
    pub delta: f64,
    /// Signed percentage change relative to `previous`, when `previous > 0.0`.
    pub percent_change: Option<f64>,
}

impl StatsMetricValue {
    /// Builds a [`StatsMetricValue`] from Telegram's `current` and `previous` figures.
    #[must_use]
    pub fn from_pair(current: f64, previous: f64) -> Self {
        let safe_cur = if current.is_finite() { current } else { 0.0 };
        let safe_prev = if previous.is_finite() { previous } else { 0.0 };
        let delta = safe_cur - safe_prev;
        let percent_change = if safe_prev.abs() > f64::EPSILON {
            Some((delta / safe_prev) * 100.0)
        } else {
            None
        };
        Self {
            current: safe_cur,
            previous: safe_prev,
            delta,
            percent_change,
        }
    }
}

/// Ratio metric (e.g. enabled notifications share).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatsPercentMetric {
    /// Numerator count.
    pub part: f64,
    /// Denominator total.
    pub total: f64,
    /// Percentage in `0.0..=100.0`.
    pub percent: f64,
}

impl StatsPercentMetric {
    /// Builds a [`StatsPercentMetric`] from Telegram's `part` and `total` fields.
    #[must_use]
    pub fn from_ratio(part: f64, total: f64) -> Self {
        let safe_part = if part.is_finite() { part.max(0.0) } else { 0.0 };
        let safe_total = if total.is_finite() {
            total.max(0.0)
        } else {
            0.0
        };
        let percent = if safe_total > f64::EPSILON {
            ((safe_part / safe_total) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        Self {
            part: safe_part,
            total: safe_total,
            percent,
        }
    }
}

/// Identifies a specific chart slot within broadcast, supergroup, or message statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatsGraphSlot {
    /// Subscriber / member growth over time.
    Growth,
    /// Daily follower joins and leaves.
    Followers,
    /// Notification mute/unmute rate.
    Mute,
    /// Activity by hour of day.
    TopHours,
    /// Post views and shares interactions.
    Interactions,
    /// Post views broken down by traffic source.
    ViewsBySource,
    /// New followers or members by source.
    NewFollowersBySource,
    /// Audience language distribution.
    Languages,
    /// Post reactions broken down by emotion.
    ReactionsByEmotion,
    /// Supergroup daily messages.
    Messages,
    /// Supergroup member actions.
    Actions,
    /// Supergroup activity by weekday.
    Weekdays,
    /// Individual message views over time.
    MessageViews,
    /// Individual message reactions by emotion.
    MessageReactions,
}

/// One decoded numeric series extracted from a Telegram `DataJSON` statistics graph.
#[derive(Clone, Debug, PartialEq)]
pub struct StatsGraphSeries {
    /// Column identifier (e.g. `"y0"`).
    pub key: String,
    /// Human-readable display label (e.g. `"Views"`).
    pub label: String,
    /// Ordered sample values for sparkline / bar rendering.
    pub values: Vec<f64>,
}

/// Resolution state of one Telegram `StatsGraph`.
#[derive(Clone, Debug, PartialEq)]
pub enum StatsGraphState {
    /// Chart JSON has been parsed into plottable numeric series.
    Ready {
        /// Decoded numeric series (excluding the X-axis timestamps column).
        series: Vec<StatsGraphSeries>,
        /// Optional Telegram zoom token for detailed drill-down.
        zoom_token: Option<String>,
    },
    /// Telegram returned `StatsGraphAsync`; must be resolved via `stats.loadAsyncGraph`.
    AsyncPending {
        /// Opaque async graph token.
        token: String,
        /// True while `stats.loadAsyncGraph` is in flight.
        loading: bool,
    },
    /// Telegram returned `StatsGraphError` or graph data is unavailable.
    Unavailable(String),
}

/// One labeled statistics chart card displayed in the Statistics sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct StatsGraphCard {
    /// Stable slot identifier for async updates.
    pub slot: StatsGraphSlot,
    /// User-facing chart title.
    pub title: String,
    /// Current chart state (`Ready`, `AsyncPending`, or `Unavailable`).
    pub state: StatsGraphState,
}

/// Recent channel post or story interaction counters from `BroadcastStats`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostInteractionRow {
    /// Server message ID (or story ID when `is_story` is `true`).
    pub message_id: i32,
    /// Whether this entry refers to a channel story rather than a channel post.
    pub is_story: bool,
    /// Total view count.
    pub views: i32,
    /// Total forward count.
    pub forwards: i32,
    /// Total reaction count.
    pub reactions: i32,
}

/// Active member leaderboard entry from `MegagroupStats.top_posters`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopGroupPoster {
    /// Member user ID.
    pub user_id: i64,
    /// Resolved display name.
    pub display_name: String,
    /// Messages sent during the period.
    pub messages: i32,
    /// Average message length in characters.
    pub avg_chars: i32,
}

/// Admin moderation leaderboard entry from `MegagroupStats.top_admins`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopGroupAdmin {
    /// Admin user ID.
    pub user_id: i64,
    /// Resolved display name.
    pub display_name: String,
    /// Deleted message count.
    pub deleted: i32,
    /// Kicked member count.
    pub kicked: i32,
    /// Banned member count.
    pub banned: i32,
}

/// Member invitation leaderboard entry from `MegagroupStats.top_inviters`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopGroupInviter {
    /// Inviter user ID.
    pub user_id: i64,
    /// Resolved display name.
    pub display_name: String,
    /// Successful invitations during the period.
    pub invitations: i32,
}

/// Decoded broadcast channel statistics (`stats.broadcastStats`).
#[derive(Clone, Debug, PartialEq)]
pub struct BroadcastStatsSummary {
    /// Optional owner-only revenue balances.
    pub revenue: std::sync::Arc<crate::ChannelRevenue>,
    /// Reporting date window.
    pub period: StatsDateRange,
    /// Subscriber count and growth.
    pub followers: StatsMetricValue,
    /// Average views per post.
    pub views_per_post: StatsMetricValue,
    /// Average shares/forwards per post.
    pub shares_per_post: StatsMetricValue,
    /// Average reactions per post.
    pub reactions_per_post: StatsMetricValue,
    /// Average views per story.
    pub views_per_story: StatsMetricValue,
    /// Average shares per story.
    pub shares_per_story: StatsMetricValue,
    /// Average reactions per story.
    pub reactions_per_story: StatsMetricValue,
    /// Percentage of subscribers with notifications enabled.
    pub enabled_notifications: StatsPercentMetric,
    /// Channel overview graphs.
    pub graphs: Vec<StatsGraphCard>,
    /// Recent channel posts and stories with interaction totals.
    pub recent_posts: Vec<PostInteractionRow>,
}

/// Decoded supergroup statistics (`stats.megagroupStats`).
#[derive(Clone, Debug, PartialEq)]
pub struct MegagroupStatsSummary {
    /// Reporting date window.
    pub period: StatsDateRange,
    /// Total members and growth.
    pub members: StatsMetricValue,
    /// Total messages and delta.
    pub messages: StatsMetricValue,
    /// Daily active viewers.
    pub viewers: StatsMetricValue,
    /// Daily active posters.
    pub posters: StatsMetricValue,
    /// Group overview graphs.
    pub graphs: Vec<StatsGraphCard>,
    /// Most active posters during the period.
    pub top_posters: Vec<TopGroupPoster>,
    /// Most active admins during the period.
    pub top_admins: Vec<TopGroupAdmin>,
    /// Top member inviters during the period.
    pub top_inviters: Vec<TopGroupInviter>,
}

/// One public channel forward returned by `stats.getMessagePublicForwards`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicForwardEntry {
    /// Public channel chat ID that forwarded the post.
    pub chat_id: ChatId,
    /// Public channel title.
    pub channel_title: String,
    /// Public channel username without `@`, if available.
    pub channel_username: Option<String>,
    /// Server message ID of the forwarded post inside `chat_id`.
    pub message_id: i32,
    /// Forward timestamp (Unix seconds).
    pub date: i32,
    /// View count on the forwarded copy, if reported.
    pub views: Option<i32>,
    /// Forward count on the forwarded copy, if reported.
    pub forwards: Option<i32>,
    /// Short preview snippet of the forwarded post.
    pub snippet: String,
}

/// Per-post statistics and paginated public forwards (`stats.getMessageStats` +
/// `stats.getMessagePublicForwards`).
#[derive(Clone, Debug, PartialEq)]
pub struct MessageStatsSummary {
    /// Server message ID of the inspected channel post.
    pub message_id: i32,
    /// True while initial message stats are loading.
    pub loading: bool,
    /// Optional error banner for post statistics or public forwards.
    pub error: Option<String>,
    /// Post views graph state.
    pub views_graph: StatsGraphState,
    /// Post reactions-by-emotion graph state.
    pub reactions_graph: StatsGraphState,
    /// Total number of public forwards reported by Telegram.
    pub public_forwards_total: i32,
    /// Loaded public forwards across fetched pages.
    pub public_forwards: Vec<PublicForwardEntry>,
    /// Pagination offset for loading the next page of public forwards.
    pub next_offset: Option<String>,
    /// True while fetching another page of public forwards.
    pub loading_more_forwards: bool,
}

/// Discriminated overview payload for either a broadcast channel or a supergroup.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatStatsPayload {
    /// Broadcast channel metrics (`stats.broadcastStats`).
    Broadcast(BroadcastStatsSummary),
    /// Supergroup metrics (`stats.megagroupStats`).
    Megagroup(MegagroupStatsSummary),
}

/// Complete snapshot slice for the `G10` Statistics modal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatStatsState {
    /// Whether the Statistics modal is currently open.
    pub open: bool,
    /// Target channel or supergroup ID.
    pub chat: Option<ChatId>,
    /// Display title of the inspected channel or supergroup.
    pub title: String,
    /// True while the overview statistics RPC is in flight.
    pub loading: bool,
    /// Human-readable error or access restriction message.
    pub error: Option<String>,
    /// Decoded broadcast channel or supergroup overview metrics.
    pub payload: Option<ChatStatsPayload>,
    /// Optional drill-down statistics and public forwards for one channel post.
    pub message_stats: Option<MessageStatsSummary>,
}

/// Parses Telegram's Chart `DataJSON` string into plottable numeric series (`columns` + `names`).
///
/// Tolerates missing fields or unknown keys cleanly without panicking or allocating unboundedly.
#[must_use]
pub fn parse_stats_graph_json(raw: &str) -> Vec<StatsGraphSeries> {
    let names = extract_string_map(raw, "\"names\"");
    let Some(columns_start) = find_key_value_start(raw, "\"columns\"") else {
        return Vec::new();
    };
    let rest = &raw[columns_start..];
    if !rest.starts_with('[') {
        return Vec::new();
    }
    let Some(columns_block) = extract_balanced(rest, b'[', b']') else {
        return Vec::new();
    };
    let inner = &columns_block[1..columns_block.len().saturating_sub(1)];
    let mut series = Vec::new();
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(col_slice) = extract_balanced(&inner[i..], b'[', b']') {
                if let Some(parsed) = parse_column_array(col_slice, &names) {
                    series.push(parsed);
                }
                i += col_slice.len();
                continue;
            }
            break;
        }
        i += 1;
    }
    series
}

fn parse_column_array(
    col_slice: &str,
    names: &HashMap<String, String>,
) -> Option<StatsGraphSeries> {
    let inner = col_slice.strip_prefix('[')?.strip_suffix(']')?.trim();
    let (key, rest) = parse_leading_json_string(inner)?;
    if key == "x" {
        return None;
    }
    let mut values = Vec::new();
    for token in rest.split(',') {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(v) = trimmed.parse::<f64>()
            && v.is_finite()
        {
            values.push(v);
        }
    }
    if values.is_empty() {
        return None;
    }
    let label = names.get(&key).cloned().unwrap_or_else(|| key.clone());
    Some(StatsGraphSeries { key, label, values })
}

fn extract_string_map(raw: &str, key: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(start) = find_key_value_start(raw, key) else {
        return out;
    };
    let rest = &raw[start..];
    if !rest.starts_with('{') {
        return out;
    }
    let Some(obj) = extract_balanced(rest, b'{', b'}') else {
        return out;
    };
    let mut cursor = &obj[1..obj.len().saturating_sub(1)];
    while let Some((k, after_k)) = parse_leading_json_string(cursor) {
        let after_colon = after_k.trim_start().strip_prefix(':');
        let Some(val_part) = after_colon else {
            break;
        };
        let Some((v, after_v)) = parse_leading_json_string(val_part.trim_start()) else {
            break;
        };
        out.insert(k, v);
        cursor = after_v.trim_start().trim_start_matches(',').trim_start();
    }
    out
}

fn find_key_value_start(raw: &str, quoted_key: &str) -> Option<usize> {
    let idx = raw.find(quoted_key)?;
    let after_key = &raw[idx + quoted_key.len()..];
    let colon = after_key.find(':')?;
    let after_colon = &after_key[colon + 1..];
    let trimmed_len = after_colon.len() - after_colon.trim_start().len();
    Some(idx + quoted_key.len() + colon + 1 + trimmed_len)
}

fn extract_balanced(input: &str, open: u8, close: u8) -> Option<&str> {
    let bytes = input.as_bytes();
    if bytes.first().copied() != Some(open) {
        return None;
    }
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    for (idx, &b) in bytes.iter().enumerate() {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == open {
            depth += 1;
        } else if b == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(&input[..=idx]);
            }
        }
    }
    None
}

fn parse_leading_json_string(input: &str) -> Option<(String, &str)> {
    let s = input.trim_start();
    let rest = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.char_indices();
    let mut escape = false;
    for (idx, ch) in chars.by_ref() {
        if escape {
            out.push(ch);
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if ch == '"' {
            return Some((out, &rest[idx + 1..]));
        } else {
            out.push(ch);
        }
    }
    None
}

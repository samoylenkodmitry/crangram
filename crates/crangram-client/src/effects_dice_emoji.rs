//! Custom emoji pack discovery/search, animated reaction bursts, message effects, and
//! interactive Telegram dice (`C08`).

use crate::ChatId;

/// Duration in milliseconds that an animated reaction burst stays active.
pub const EFFECT_BURST_DURATION_MS: u64 = 2400;

/// Canonical Telegram interactive dice emoticons and display names.
pub const INTERACTIVE_DICE_EMOTICONS: &[(&str, &str)] = &[
    ("🎲", "Dice"),
    ("🎯", "Darts"),
    ("🏀", "Basketball"),
    ("⚽", "Football"),
    ("🎳", "Bowling"),
    ("🎰", "Slot Machine"),
];

/// Decoded semantic outcome of a Telegram `messageMediaDice` attachment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiceOutcome {
    /// Emoticon identifying the dice game (`🎲`, `🎯`, `🏀`, `⚽`, `🎳`, `🎰`).
    pub emoticon: String,
    /// Server-rolled integer value (`1..=6`, `1..=5`, or `1..=64` for slots).
    pub value: i32,
    /// Maximum possible value for this dice kind (`0` if still rolling/pending).
    pub max_value: i32,
    /// Human-readable outcome label (e.g. `"Bullseye!"`, `"777 Jackpot!"`, `"Rolled 6"`).
    pub label: String,
    /// Whether this roll represents a winning / high-score outcome.
    pub is_win: bool,
    /// Three decoded slot-machine reel symbols when `emoticon == "🎰"` and `value` is `1..=64`.
    pub slot_reels: Option<[&'static str; 3]>,
}

/// Decodes a Telegram interactive dice emoticon and server-rolled `value` into a [`DiceOutcome`].
#[must_use]
pub fn decode_dice_outcome(emoticon: &str, value: i32) -> DiceOutcome {
    let normalized = emoticon.trim();
    if value <= 0 {
        return DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: dice_max_value(normalized),
            label: "Rolling…".to_owned(),
            is_win: false,
            slot_reels: None,
        };
    }

    match normalized {
        "🎲" => DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: 6,
            label: if value == 6 {
                "Rolled 6!".to_owned()
            } else {
                format!("Rolled {value}")
            },
            is_win: value == 6,
            slot_reels: None,
        },
        "🎯" => DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: 6,
            label: match value {
                1 => "Miss".to_owned(),
                6 => "Bullseye!".to_owned(),
                n => format!("Ring {n}/6"),
            },
            is_win: value == 6,
            slot_reels: None,
        },
        "🏀" => DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: 5,
            label: match value {
                4 => "Swish!".to_owned(),
                5 => "Clean Shot!".to_owned(),
                _ => "Missed Rim".to_owned(),
            },
            is_win: value >= 4,
            slot_reels: None,
        },
        "⚽" => DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: 5,
            label: match value {
                3..=5 => "Goal!".to_owned(),
                _ => "Saved / Miss".to_owned(),
            },
            is_win: value >= 3,
            slot_reels: None,
        },
        "🎳" => DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: 6,
            label: match value {
                1 => "Gutter".to_owned(),
                6 => "Strike!".to_owned(),
                n => format!("Knocked {n}/6"),
            },
            is_win: value == 6,
            slot_reels: None,
        },
        "🎰" => {
            let reels = decode_slot_reels(value);
            let (label, is_win) = match value {
                64 => ("777 Jackpot!".to_owned(), true),
                1 | 22 | 43 => ("Triple Match!".to_owned(), true),
                _ => ("Spin complete".to_owned(), false),
            };
            DiceOutcome {
                emoticon: normalized.to_owned(),
                value,
                max_value: 64,
                label,
                is_win,
                slot_reels: reels,
            }
        }
        _ => DiceOutcome {
            emoticon: normalized.to_owned(),
            value,
            max_value: 6,
            label: format!("Result {value}"),
            is_win: false,
            slot_reels: None,
        },
    }
}

/// Returns whether `emoticon` is one of the supported Telegram interactive dice games.
#[must_use]
pub fn is_supported_dice_emoticon(emoticon: &str) -> bool {
    let trimmed = emoticon.trim();
    INTERACTIVE_DICE_EMOTICONS
        .iter()
        .any(|(symbol, _)| *symbol == trimmed)
}

fn dice_max_value(emoticon: &str) -> i32 {
    match emoticon {
        "🏀" | "⚽" => 5,
        "🎰" => 64,
        _ => 6,
    }
}

fn decode_slot_reels(value: i32) -> Option<[&'static str; 3]> {
    if !(1..=64).contains(&value) {
        return None;
    }
    let idx = value - 1;
    let symbol = |code: i32| match code & 3 {
        0 => "BAR",
        1 => "🍇",
        2 => "🍋",
        _ => "7️⃣",
    };
    Some([symbol(idx), symbol(idx >> 2), symbol(idx >> 4)])
}

/// One Telegram message effect returned by `messages.getAvailableEffects`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageEffectItem {
    /// Server effect ID passed to `SendMessage.effect`.
    pub id: i64,
    /// Representative emoji for the effect (e.g. `"❤️"`, `"🔥"`, `"🎉"`).
    pub emoticon: String,
    /// Optional static icon document ID.
    pub static_icon_id: Option<i64>,
    /// Sticker document ID rendered when playing the effect.
    pub effect_sticker_id: i64,
    /// Optional fullscreen animation document ID.
    pub effect_animation_id: Option<i64>,
    /// Whether Telegram restricts this effect to Premium subscribers.
    pub premium_required: bool,
}

/// Active transient message effect playback triggered by send, arrival, or tap replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveEffectBurst {
    /// A distinct playback request, even when two taps share a timestamp.
    pub playback_id: u64,
    /// Telegram animation data. The playback surface requests it on first composition.
    pub animation: Option<crate::SharedBytes>,
    /// Chat containing the message.
    pub chat: ChatId,
    /// Message ID playing the effect.
    pub message_id: i64,
    /// Server effect ID.
    pub effect_id: i64,
    /// Representative emoticon for display/fallback rendering.
    pub emoticon: String,
    /// Monotonic timestamp (ms) when this burst began.
    pub started_at_ms: u64,
}

/// Active transient animated reaction burst triggered by toggling or receiving a reaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnimatedReactionBurst {
    /// Chat containing the message.
    pub chat: ChatId,
    /// Message ID whose reaction chip is animating.
    pub message_id: i64,
    /// Emoji or custom-emoji label being animated.
    pub emoji: String,
    /// Monotonic timestamp (ms) when this burst began.
    pub started_at_ms: u64,
}

/// One custom emoji pack discovered via `messages.getEmojiStickers`,
/// `messages.getFeaturedEmojiStickers`, or `messages.searchEmojiStickerSets`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomEmojiPackSummary {
    /// Telegram sticker set ID.
    pub id: i64,
    /// Access hash required for install/uninstall.
    pub access_hash: i64,
    /// Human-readable pack title.
    pub title: String,
    /// Public short name (`t.me/addemoji/<short_name>`).
    pub short_name: String,
    /// Number of custom emojis in the pack.
    pub count: i32,
    /// Whether the user has this pack installed.
    pub installed: bool,
    /// Sample representative emoji characters decoded from cover documents.
    pub sample_emojis: Vec<String>,
}

/// One custom emoji document returned by `messages.searchCustomEmoji` and resolved via
/// `messages.getCustomEmojiDocuments`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomEmojiMatch {
    /// Telegram custom emoji document ID.
    pub document_id: i64,
    /// Base emoji fallback character.
    pub alt: String,
}

/// Availability of an animated sticker in the message effect picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectPreview {
    /// Telegram supplied a sticker reference. The visible tile may request it.
    Available,
    /// The complete TGS document for a visible effect.
    Ready(crate::SharedBytes),
}

/// Snapshot slice for `C08`: custom emoji packs, message effects, and animated bursts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectsDiceEmojiState {
    /// Available message effects loaded from Telegram (`messages.getAvailableEffects`).
    pub available_effects: Vec<MessageEffectItem>,
    /// Preview state by effect sticker document ID.
    pub previews: std::collections::BTreeMap<i64, EffectPreview>,
    /// Whether `messages.getAvailableEffects` is currently loading.
    pub effects_loading: bool,
    /// Whether this account can select effects marked as Premium.
    pub premium_effects_available: bool,
    /// Selected effect for the active private conversation.
    pub selected_effect_id: Option<i64>,
    /// Message effect IDs attached to messages in the active chat (`(message_id, effect_id)`).
    pub active_chat_message_effects: Vec<(i64, i64)>,
    /// Currently playing transient message effect burst, if any.
    pub active_effect_burst: Option<ActiveEffectBurst>,
    /// Currently playing animated reaction bursts for the active chat.
    pub active_reaction_bursts: Vec<AnimatedReactionBurst>,
    /// Installed custom emoji packs (`messages.getEmojiStickers`).
    pub installed_emoji_packs: Vec<CustomEmojiPackSummary>,
    /// Featured custom emoji packs (`messages.getFeaturedEmojiStickers`).
    pub featured_emoji_packs: Vec<CustomEmojiPackSummary>,
    /// Search results from `messages.searchEmojiStickerSets`.
    pub searched_emoji_packs: Vec<CustomEmojiPackSummary>,
    /// Current custom emoji pack search query string.
    pub emoji_pack_search_query: String,
    /// Whether a custom emoji pack load or search is currently in flight.
    pub emoji_packs_loading: bool,
    /// Custom emoji document matches returned by `messages.searchCustomEmoji`.
    pub matched_custom_emojis: Vec<CustomEmojiMatch>,
    /// Thumbnails supplied with custom emoji documents for visible message text.
    pub inline_thumbnails: std::sync::Arc<std::collections::HashMap<i64, crate::SharedBytes>>,
    /// Last emoticon queried via `messages.searchCustomEmoji`.
    pub custom_emoji_query: String,
    /// Optional status/error note for the C08 picker sheet.
    pub error: Option<String>,
}

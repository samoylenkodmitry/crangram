//! The quotas available to standard and Premium accounts.
use crangram_tl::api::{enums::JsonValue, types::JsonObjectValue};

/// One comparable quota in Telegram's configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitPair {
    /// Maximum item counts for the two account types.
    Count {
        /// Name of the quota for display.
        name: &'static str,
        /// Value for a standard account.
        standard: u32,
        /// Value for a Premium account.
        premium: u32,
    },
    /// Maximum file size for Telegram's largest upload part.
    Upload {
        /// Bytes per file for a standard account.
        standard: i64,
        /// Bytes per file for a Premium account.
        premium: i64,
    },
}

/// Result of an explicit account limits request in Settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AccountLimits {
    /// No request yet.
    #[default]
    Hidden,
    /// Waiting for Telegram.
    Loading,
    /// Request error or no complete pairs.
    Unavailable,
    /// Pairs with both a standard and a Premium value.
    Available {
        /// Active plan at refresh time. No value until Telegram returns the signed-in user.
        premium: Option<bool>,
        /// Quotas in display order.
        rows: Vec<LimitPair>,
    },
}

pub(crate) fn quota(fields: &[JsonObjectValue], key: &str) -> Option<u32> {
    let mut matches = fields.iter().filter(|field| field.key == key);
    let JsonValue::JsonNumber(number) = &matches.next()?.value else {
        return None;
    };
    let value = number.value;
    if matches.next().is_some()
        || !(0.0..=f64::from(u32::MAX)).contains(&value)
        || value.fract() != 0.0
    {
        return None;
    }
    Some(value as u32)
}

pub(crate) fn comparison(fields: &[JsonObjectValue], premium: Option<bool>) -> AccountLimits {
    // Telegram names upload limits by part count. The byte limit depends on the selected part size.
    let mut rows: Vec<_> = [
        ("Chat folders", "dialog_filters_limit"),
        ("Chats per folder", "dialog_filters_chats_limit"),
        ("Pinned chats", "dialogs_pinned_limit"),
        ("Pins per folder", "dialogs_folder_pinned_limit"),
        ("Joined channels", "channels_limit"),
        ("Public channels and groups", "channels_public_limit"),
        ("Channel recommendations", "recommended_channels_limit"),
        (
            "Pinned chats in Saved Messages",
            "saved_dialogs_pinned_limit",
        ),
        ("Bio characters", "about_length_limit"),
        ("Caption characters", "caption_length_limit"),
        ("Reactions per message", "reactions_user_max"),
        ("Saved GIFs", "saved_gifs_limit"),
        ("Favorite stickers", "stickers_faved_limit"),
        ("Shared folders", "chatlists_joined_limit"),
        ("Invite links per folder", "chatlist_invites_limit"),
        ("Active stories", "story_expiring_limit"),
        ("Stories per week", "stories_sent_weekly_limit"),
        ("Stories per month", "stories_sent_monthly_limit"),
        ("Story caption characters", "story_caption_length_limit"),
        (
            "Reaction stickers per story",
            "stories_suggested_reactions_limit",
        ),
        ("Bots per account", "bots_create_limit"),
    ]
    .into_iter()
    .filter_map(|(name, prefix)| {
        Some(LimitPair::Count {
            name,
            standard: quota(fields, &format!("{prefix}_default"))?,
            premium: quota(fields, &format!("{prefix}_premium"))?,
        })
    })
    .collect();
    if let (Some(standard), Some(paid)) = (
        quota(fields, "upload_max_fileparts_default"),
        quota(fields, "upload_max_fileparts_premium"),
    ) {
        // https://core.telegram.org/api/files#uploading-files specifies this part size.
        const MAX_PART_BYTES: i64 = 512 * 1024;
        rows.push(LimitPair::Upload {
            standard: i64::from(standard) * MAX_PART_BYTES,
            premium: i64::from(paid) * MAX_PART_BYTES,
        });
    }
    if rows.is_empty() {
        AccountLimits::Unavailable
    } else {
        AccountLimits::Available { premium, rows }
    }
}

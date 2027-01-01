//! Extended user/channel profile fields (birthday, personal channel, saved music, peer colors,
//! emoji status, groups in common) and contact-specific profile photos (`D07`).

use crangram_tl::api::{enums, types};

use crate::{ChatId, SharedBytes, updates::inline_photo_preview};

/// Validated profile birthday (`day`, `month`, optional `year`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileBirthday {
    /// Day of month (`1..=31`, bounded by month length).
    pub day: u8,
    /// Month of year (`1..=12`).
    pub month: u8,
    /// Optional birth year (`1900..=2100`).
    pub year: Option<i32>,
}

impl ProfileBirthday {
    /// Validates calendar bounds (including leap-year rules when `year` is set).
    ///
    /// # Errors
    /// Returns a human-readable validation error when the date is not a valid calendar day.
    pub fn validate(self) -> Result<(), &'static str> {
        if !(1..=12).contains(&self.month) {
            return Err("Month must be between 1 and 12");
        }
        if let Some(y) = self.year
            && !(1900..=2100).contains(&y)
        {
            return Err("Birth year must be between 1900 and 2100");
        }
        let max_day = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => match self.year {
                Some(y) if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
                Some(_) => 28,
                None => 29,
            },
            _ => 0,
        };
        if self.day < 1 || self.day > max_day {
            return Err("Day is not valid for the selected month");
        }
        Ok(())
    }

    /// Formats the birthday for profile display (e.g. `"May 14, 1995"` or `"May 14"`).
    #[must_use]
    pub fn format_label(self) -> String {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let month_name = MONTHS
            .get(usize::from(self.month.saturating_sub(1)))
            .copied()
            .unwrap_or("?");
        match self.year {
            Some(year) => format!("{month_name} {}, {year}", self.day),
            None => format!("{month_name} {}", self.day),
        }
    }

    /// Converts a TL [`types::Birthday`] into a [`ProfileBirthday`] if values are in range.
    #[must_use]
    pub fn from_tl(raw: &types::Birthday) -> Option<Self> {
        let day = u8::try_from(raw.day).ok()?;
        let month = u8::try_from(raw.month).ok()?;
        let b = Self {
            day,
            month,
            year: raw.year,
        };
        b.validate().ok()?;
        Some(b)
    }

    /// Converts to TL [`types::Birthday`].
    #[must_use]
    pub const fn to_tl(self) -> types::Birthday {
        types::Birthday {
            day: self.day as i32,
            month: self.month as i32,
            year: self.year,
        }
    }
}

/// Linked personal broadcast channel displayed on a user's profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalChannelSummary {
    /// Channel chat identifier.
    pub chat: ChatId,
    /// Channel display title.
    pub title: String,
    /// Public `@username` without leading `@`, when available.
    pub username: Option<String>,
    /// Subscriber count, when known.
    pub member_count: Option<i32>,
}

/// Audio track pinned or saved on a user's profile (`UserFull.saved_music` / `users.getSavedMusic`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileMusicTrack {
    /// Telegram document ID.
    pub doc_id: i64,
    /// Telegram document access hash.
    pub access_hash: i64,
    /// Current file reference bytes.
    pub file_reference: Vec<u8>,
    /// Track title (falls back to filename or `"Audio track"`).
    pub title: String,
    /// Artist/performer name, when available.
    pub performer: Option<String>,
    /// Track duration in seconds.
    pub duration_secs: i32,
    /// Document MIME type.
    pub mime_type: String,
}

/// Accent or profile banner color configuration (`PeerColor`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerColorSummary {
    /// Standard Telegram palette index, if set.
    pub color_id: Option<i32>,
    /// Background custom emoji document ID, if set.
    pub background_emoji_id: Option<i64>,
    /// Collectible accent RGB hex value (`0xRRGGBB`), when backed by a collectible.
    pub collectible_accent_rgb: Option<i32>,
}

/// Selects whether a color update targets message/name accents or profile header colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerColorTarget {
    /// Name and reply accent color (`for_profile = false`).
    Name,
    /// Profile header banner color (`for_profile = true`).
    Profile,
}

/// Custom emoji status badge attached to a user or channel profile (`EmojiStatus`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiStatusSummary {
    /// Custom emoji document ID.
    pub document_id: i64,
    /// Optional Unix expiration timestamp in seconds.
    pub until: Option<i32>,
    /// Collectible gift title when backed by `EmojiStatusCollectible`.
    pub collectible_title: Option<String>,
}

/// One shared group returned by `messages.getCommonChats`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommonChatSummary {
    /// Group or supergroup identifier.
    pub chat: ChatId,
    /// Group display title.
    pub title: String,
    /// Public `@username` without leading `@`, when available.
    pub username: Option<String>,
    /// Member count, when known.
    pub member_count: Option<i32>,
    /// Cached or stripped thumbnail avatar bytes.
    pub avatar_bytes: Option<SharedBytes>,
}

/// Pagination request mode for `messages.getCommonChats`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommonChatsPage {
    /// Reset cursor and fetch the first page of common groups.
    First,
    /// Continue from the current lowest chat ID cursor.
    More,
}

/// Action on a contact's profile photo (`photos.uploadContactProfilePhoto`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactPhotoAction {
    /// Save a custom local-only contact photo visible only to you (`save = true`).
    SavePersonal,
    /// Suggest a new profile photo to the contact (`suggest = true`).
    Suggest,
    /// Remove any previously saved personal contact photo (`save = true`, no file).
    ResetPersonal,
}

/// Whether to save or remove a track from your profile music list (`account.saveMusic`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileMusicAction {
    /// Add or pin the track on your profile (`unsave = false`).
    Save,
    /// Remove the track from your profile (`unsave = true`).
    Unsave,
}

/// Extended profile slice attached to [`crate::ChatInfoView`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtendedProfileView {
    /// Access granted to the account owner's business bot in this chat.
    pub bot_chat: Option<crate::BotChatAccess>,
    /// Gift categories accepted on this profile, independent of displayed gifts.
    pub gift_access: Option<crate::GiftAccess>,
    /// The recipient permits collectible gifts from this account.
    pub accepts_collectibles: bool,
    /// Active order for this recipient.
    pub gift_shop: Option<std::sync::Arc<crate::GiftShop>>,
    /// Public gifts advertised by the full user or channel profile.
    pub gifts: Option<std::sync::Arc<crate::ProfileGifts>>,
    /// Published location and hours, when available.
    pub business: crate::BusinessProfile,
    /// Only cached details are available until Telegram supplies a full channel peer.
    pub local_preview: bool,
    /// User's birthday, when visible.
    pub birthday: Option<ProfileBirthday>,
    /// Linked personal channel, when set.
    pub personal_channel: Option<PersonalChannelSummary>,
    /// Featured audio track on the user's profile (`UserFull.saved_music`).
    pub pinned_music: Option<ProfileMusicTrack>,
    /// Full saved music tracks loaded via `users.getSavedMusic`.
    pub saved_music: Vec<ProfileMusicTrack>,
    /// Total saved music count reported by server, if loaded.
    pub saved_music_count: Option<i32>,
    /// Whether `users.getSavedMusic` is currently loading.
    pub saved_music_loading: bool,
    /// Message/name accent color.
    pub name_color: Option<PeerColorSummary>,
    /// Profile header color.
    pub profile_color: Option<PeerColorSummary>,
    /// Active custom emoji status badge.
    pub emoji_status: Option<EmojiStatusSummary>,
    /// Whether you have set a custom personal photo for this contact.
    pub has_personal_photo: bool,
    /// Inline preview thumbnail of the personal contact photo, when available.
    pub personal_photo_bytes: Option<SharedBytes>,
    /// Whether this user has a public fallback photo configured.
    pub has_fallback_photo: bool,
    /// Whether a contact-photo upload or reset RPC is currently in flight.
    pub contact_photo_busy: bool,
    /// Status or error message for contact-photo actions.
    pub contact_photo_status: Option<String>,
    /// Loaded groups in common (`messages.getCommonChats`).
    pub common_chats: Vec<CommonChatSummary>,
    /// Whether `messages.getCommonChats` has been loaded at least once for this sheet.
    pub common_chats_loaded: bool,
    /// Whether a `messages.getCommonChats` request is in flight.
    pub common_chats_loading: bool,
    /// Private 1:1 chat sharing / forwarding restriction state (`UserFull.noforwards_*`, `L166`).
    pub private_no_forwards: Option<crate::PrivateNoForwardsState>,
    /// Whether additional pages of common groups may exist on Telegram.
    pub common_chats_has_more: bool,
}

/// The Telegram list selected in the profile status chooser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmojiStatusList {
    /// Suggestions supplied by Telegram.
    Suggested,
    /// Statuses previously used by the current account.
    Recent,
    /// Statuses from owned or hosted gifts.
    Collectibles,
}

/// One collectible that Telegram allows this account to wear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectibleStatus {
    /// Server ID for the gift. Several gifts may share an image.
    pub id: i64,
    /// Image document for the picker and active profile.
    pub document_id: i64,
    /// Visible gift name.
    pub title: String,
    /// Identifies this edition of the gift.
    pub slug: String,
    /// Revision of the collectible list.
    pub revision: u64,
}

/// Progress and accessible labels for selectable custom emoji statuses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StatusChoices {
    /// The user has not opened a list.
    #[default]
    Closed,
    /// A list request is in flight.
    Loading(EmojiStatusList),
    /// The selected list and its usable documents in Telegram order.
    Ready(EmojiStatusList, Vec<crate::CustomEmojiMatch>),
    /// Eligible collectibles in server order.
    Collectibles(Vec<CollectibleStatus>),
    /// A user action can retry this list.
    Failed(EmojiStatusList),
}

/// Settings editor state for the logged-in user's own extended profile (`D07`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelfExtendedProfileState {
    /// Account-owned connections and the last authoritative permissions.
    pub business_bots: crate::BusinessBots,
    /// Account-wide quick replies for private conversations.
    pub quick_replies: crate::QuickReplies,
    /// Automatic response for new or returning correspondents.
    pub greeting: Option<crate::BusinessReply>,
    /// Automatic absence response.
    pub away: Option<crate::BusinessReply>,
    /// Owner's public address and optional map pin.
    pub business_address: Option<crate::BusinessAddress>,
    /// Current weekly schedule for review in settings.
    pub business_schedule: Option<crate::BusinessSchedule>,
    /// Time zones for business settings, requested on demand.
    pub business_timezones: crate::BusinessTimezones,
    /// Availability of the outside-opening-hours schedule.
    pub business_hours_set: bool,
    /// Owner's published chat links loaded on demand.
    pub business_links: crate::BusinessLinks,
    /// Read-only Stars balance requested for this signed-in account.
    pub stars_balance: crate::StarsBalance,
    /// Limits supplied by the current account's Telegram configuration.
    pub account_limits: crate::AccountLimits,
    /// Activity loaded by the current account's transaction history page.
    pub stars_history: crate::StarsHistory,
    /// Recurring Stars payments for this account.
    pub stars_subscriptions: crate::StarsSubscriptions,
    /// Current change to the renewal or membership of one subscription.
    pub subscription_review: Option<crate::SubscriptionReview>,
    /// Whether `users.getFullUser(self)` has loaded at least once.
    pub loaded: bool,
    /// Whether initial or refresh load is in flight.
    pub loading: bool,
    /// Whether an extended-profile mutation RPC is in flight.
    pub busy: bool,
    /// Current account birthday.
    pub birthday: Option<ProfileBirthday>,
    /// Current linked personal channel.
    pub personal_channel: Option<PersonalChannelSummary>,
    /// Current saved music tracks on your profile.
    pub saved_music: Vec<ProfileMusicTrack>,
    /// Current name/reply accent color.
    pub name_color: Option<PeerColorSummary>,
    /// Current profile header color.
    pub profile_color: Option<PeerColorSummary>,
    /// The active list in the account's emoji status picker.
    pub status_choices: StatusChoices,
    /// Current custom emoji status.
    pub emoji_status: Option<EmojiStatusSummary>,
    /// Broadcast channels owned/postable by the user that can be linked as personal channel.
    pub eligible_channels: Vec<PersonalChannelSummary>,
    /// Transient confirmation banner for Settings extended-profile actions.
    pub status_message: Option<String>,
    /// Transient error message for Settings extended-profile actions.
    pub error: Option<String>,
}

/// Extracts a [`PeerColorSummary`] from a TL [`enums::PeerColor`].
#[must_use]
pub fn extract_peer_color(raw: Option<&enums::PeerColor>) -> Option<PeerColorSummary> {
    match raw? {
        enums::PeerColor::PeerColor(c) => {
            if c.color.is_none() && c.background_emoji_id.is_none() {
                return None;
            }
            Some(PeerColorSummary {
                color_id: c.color,
                background_emoji_id: c.background_emoji_id,
                collectible_accent_rgb: None,
            })
        }
        enums::PeerColor::Collectible(c) => Some(PeerColorSummary {
            color_id: None,
            background_emoji_id: (c.background_emoji_id != 0).then_some(c.background_emoji_id),
            collectible_accent_rgb: Some(c.accent_color),
        }),
        enums::PeerColor::InputPeerColorCollectible(_) => None,
    }
}

/// Extracts an [`EmojiStatusSummary`] from a TL [`enums::EmojiStatus`].
#[must_use]
pub fn extract_emoji_status(raw: Option<&enums::EmojiStatus>) -> Option<EmojiStatusSummary> {
    match raw? {
        enums::EmojiStatus::Empty(_) | enums::EmojiStatus::InputEmojiStatusCollectible(_) => None,
        enums::EmojiStatus::EmojiStatus(s) => Some(EmojiStatusSummary {
            document_id: s.document_id,
            until: s.until,
            collectible_title: None,
        }),
        enums::EmojiStatus::Collectible(c) => Some(EmojiStatusSummary {
            document_id: c.document_id,
            until: c.until,
            collectible_title: (!c.title.trim().is_empty()).then(|| c.title.clone()),
        }),
    }
}

/// Extracts a [`ProfileMusicTrack`] from a TL [`enums::Document`].
#[must_use]
pub fn extract_music_track(doc: &enums::Document) -> Option<ProfileMusicTrack> {
    let enums::Document::Document(d) = doc else {
        return None;
    };
    let mut audio = None;
    let mut name = "";
    for attr in &d.attributes {
        match attr {
            enums::DocumentAttribute::Audio(a) => audio = Some(a.as_ref()),
            enums::DocumentAttribute::Filename(f) if !f.file_name.trim().is_empty() => {
                name = &f.file_name;
            }
            _ => {}
        }
    }
    let track = crate::track_metadata::TrackMetadata::new(audio, name, &d.mime_type);
    Some(ProfileMusicTrack {
        doc_id: d.id,
        access_hash: d.access_hash,
        file_reference: d.file_reference.clone(),
        title: track.title,
        performer: track.performer,
        duration_secs: audio.map_or(0, |a| a.duration),
        mime_type: track.mime_type,
    })
}

/// Extracts inline stripped/cached preview bytes from a TL [`enums::Photo`], if present.
#[must_use]
pub fn extract_photo_preview(photo: Option<&enums::Photo>) -> Option<SharedBytes> {
    let enums::Photo::Photo(p) = photo? else {
        return None;
    };
    inline_photo_preview(&p.sizes)
}

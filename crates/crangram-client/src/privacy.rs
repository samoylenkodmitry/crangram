//! Account privacy rules and per-peer exceptions (`account.getPrivacy`, `account.setPrivacy`,
//! `updatePrivacy`) (`A06`).

use crangram_tl::api::{enums, types};

/// Privacy category supported by Telegram's privacy settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrivacySettingKind {
    /// Who can see my phone number.
    PhoneNumber,
    /// Who can find the account by adding its hidden number.
    PhoneDiscovery,
    /// Who can see my last seen & online status.
    LastSeen,
    /// Who can call me.
    Calls,
    /// Who can add me to groups and channels.
    Invites,
    /// Who can see my profile photos and videos.
    ProfilePhotos,
    /// Who can add a link to my account when forwarding my messages.
    Forwards,
    /// Who can send me voice or video messages.
    VoiceMessages,
    /// Who can use a direct connection during a call.
    CallPeerToPeer,
    /// Who can see the profile bio.
    Bio,
    /// Who can see the account birthday.
    Birthday,
    /// Who can see the music pinned to the profile.
    ProfileMusic,
    /// Whose gifts appear on the profile automatically.
    GiftDisplay,
    /// Additional senders who can message without a Stars fee.
    FreeMessages,
}

impl PrivacySettingKind {
    /// Privacy categories in Settings display order.
    pub const ALL: [Self; 14] = [
        Self::PhoneNumber,
        Self::PhoneDiscovery,
        Self::LastSeen,
        Self::Calls,
        Self::Invites,
        Self::ProfilePhotos,
        Self::Forwards,
        Self::VoiceMessages,
        Self::CallPeerToPeer,
        Self::Bio,
        Self::Birthday,
        Self::ProfileMusic,
        Self::GiftDisplay,
        Self::FreeMessages,
    ];

    /// Human-readable label shown in Settings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PhoneNumber => "Phone Number",
            Self::PhoneDiscovery => "Find Me by Number",
            Self::LastSeen => "Last Seen & Online",
            Self::Calls => "Calls",
            Self::Invites => "Groups & Channels",
            Self::ProfilePhotos => "Profile Photos",
            Self::Forwards => "Forwarded Messages",
            Self::VoiceMessages => "Voice Messages",
            Self::CallPeerToPeer => "Peer-to-Peer Calls",
            Self::Bio => "Bio",
            Self::Birthday => "Birthday",
            Self::ProfileMusic => "Profile Music",
            Self::GiftDisplay => "Show Gifts Automatically",
            Self::FreeMessages => "Free Message Exceptions",
        }
    }

    /// Stable lowercase test-tag suffix.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::PhoneNumber => "phone-number",
            Self::PhoneDiscovery => "phone-discovery",
            Self::LastSeen => "last-seen",
            Self::Calls => "calls",
            Self::Invites => "invites",
            Self::ProfilePhotos => "profile-photos",
            Self::Forwards => "forwards",
            Self::VoiceMessages => "voice-messages",
            Self::CallPeerToPeer => "call-p2p",
            Self::Bio => "bio",
            Self::Birthday => "birthday",
            Self::ProfileMusic => "profile-music",
            Self::GiftDisplay => "gift-display",
            Self::FreeMessages => "free-messages",
        }
    }

    /// Encodes as Telegram `InputPrivacyKey`.
    #[must_use]
    pub fn to_tl_input(self) -> enums::InputPrivacyKey {
        match self {
            Self::PhoneNumber => {
                enums::InputPrivacyKey::PhoneNumber(types::InputPrivacyKeyPhoneNumber)
            }
            Self::PhoneDiscovery => {
                enums::InputPrivacyKey::AddedByPhone(types::InputPrivacyKeyAddedByPhone)
            }
            Self::LastSeen => {
                enums::InputPrivacyKey::StatusTimestamp(types::InputPrivacyKeyStatusTimestamp)
            }
            Self::Calls => enums::InputPrivacyKey::PhoneCall(types::InputPrivacyKeyPhoneCall),
            Self::Invites => enums::InputPrivacyKey::ChatInvite(types::InputPrivacyKeyChatInvite),
            Self::ProfilePhotos => {
                enums::InputPrivacyKey::ProfilePhoto(types::InputPrivacyKeyProfilePhoto)
            }
            Self::Forwards => enums::InputPrivacyKey::Forwards(types::InputPrivacyKeyForwards),
            Self::VoiceMessages => {
                enums::InputPrivacyKey::VoiceMessages(types::InputPrivacyKeyVoiceMessages)
            }
            Self::CallPeerToPeer => {
                enums::InputPrivacyKey::PhoneP2P(types::InputPrivacyKeyPhoneP2P)
            }
            Self::Bio => enums::InputPrivacyKey::About(types::InputPrivacyKeyAbout),
            Self::Birthday => enums::InputPrivacyKey::Birthday(types::InputPrivacyKeyBirthday),
            Self::ProfileMusic => {
                enums::InputPrivacyKey::SavedMusic(types::InputPrivacyKeySavedMusic)
            }
            Self::GiftDisplay => {
                enums::InputPrivacyKey::StarGiftsAutoSave(types::InputPrivacyKeyStarGiftsAutoSave)
            }
            Self::FreeMessages => {
                enums::InputPrivacyKey::NoPaidMessages(types::InputPrivacyKeyNoPaidMessages)
            }
        }
    }

    /// Decodes from a Telegram `PrivacyKey` (for live `Update::Privacy` sync).
    #[must_use]
    pub const fn from_tl(key: &enums::PrivacyKey) -> Option<Self> {
        match key {
            enums::PrivacyKey::PhoneNumber(_) => Some(Self::PhoneNumber),
            enums::PrivacyKey::AddedByPhone(_) => Some(Self::PhoneDiscovery),
            enums::PrivacyKey::StatusTimestamp(_) => Some(Self::LastSeen),
            enums::PrivacyKey::PhoneCall(_) => Some(Self::Calls),
            enums::PrivacyKey::ChatInvite(_) => Some(Self::Invites),
            enums::PrivacyKey::ProfilePhoto(_) => Some(Self::ProfilePhotos),
            enums::PrivacyKey::Forwards(_) => Some(Self::Forwards),
            enums::PrivacyKey::VoiceMessages(_) => Some(Self::VoiceMessages),
            enums::PrivacyKey::PhoneP2P(_) => Some(Self::CallPeerToPeer),
            enums::PrivacyKey::About(_) => Some(Self::Bio),
            enums::PrivacyKey::Birthday(_) => Some(Self::Birthday),
            enums::PrivacyKey::SavedMusic(_) => Some(Self::ProfileMusic),
            enums::PrivacyKey::StarGiftsAutoSave(_) => Some(Self::GiftDisplay),
            enums::PrivacyKey::NoPaidMessages(_) => Some(Self::FreeMessages),
        }
    }
}

/// Base audience for a Telegram privacy rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PrivacyAudience {
    /// Visible/allowed for everyone.
    Everybody,
    /// Visible/allowed for Telegram contacts only.
    #[default]
    MyContacts,
    /// Visible/allowed for nobody (except explicit allow exceptions).
    Nobody,
}

impl PrivacyAudience {
    /// Human-readable label shown in the privacy picker.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Everybody => "Everybody",
            Self::MyContacts => "My Contacts",
            Self::Nobody => "Nobody",
        }
    }
}

/// One named user or chat exception attached to a privacy rule.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrivacyPeerEntry {
    /// Telegram user ID or bare chat/channel ID.
    pub id: i64,
    /// Display name resolved from Telegram metadata.
    pub name: String,
    /// Whether this entry is a group/channel (`true`) or an individual user (`false`).
    pub is_chat: bool,
}

/// Resolved rule set for one [`PrivacySettingKind`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PrivacyRuleView {
    /// Base audience rule (`Everybody`, `MyContacts`, or `Nobody`).
    pub audience: PrivacyAudience,
    /// Individual users explicitly allowed regardless of base audience.
    pub always_allow_users: Vec<PrivacyPeerEntry>,
    /// Individual users explicitly disallowed regardless of base audience.
    pub never_allow_users: Vec<PrivacyPeerEntry>,
    /// Groups/channels whose participants are explicitly allowed.
    pub always_allow_chats: Vec<PrivacyPeerEntry>,
    /// Groups/channels whose participants are explicitly disallowed.
    pub never_allow_chats: Vec<PrivacyPeerEntry>,
    /// Preserves Telegram's `PrivacyValueAllowCloseFriends` flag across edits.
    pub allow_close_friends: bool,
    /// Preserves Telegram's `PrivacyValueAllowPremium` flag across edits.
    pub allow_premium: bool,
    /// Preserves Telegram's `PrivacyValueAllowBots` flag across edits.
    pub allow_bots: bool,
    /// Preserves Telegram's `PrivacyValueDisallowBots` flag across edits.
    pub disallow_bots: bool,
    /// Whether Telegram has supplied this category since the last refresh.
    pub loaded: bool,
}

/// User-submitted update payload for `account.setPrivacy`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivacyRuleUpdate {
    /// Server state at the start of editing. A newer snapshot invalidates this edit.
    pub original: std::sync::Arc<PrivacyRuleView>,
    /// Target privacy category.
    pub kind: PrivacySettingKind,
    /// Selected base audience.
    pub audience: PrivacyAudience,
    /// User IDs to always allow.
    pub always_allow_users: Vec<i64>,
    /// User IDs to never allow.
    pub never_allow_users: Vec<i64>,
    /// Bare group/channel IDs to always allow.
    pub always_allow_chats: Vec<i64>,
    /// Bare group/channel IDs to never allow.
    pub never_allow_chats: Vec<i64>,
}

/// Account-wide privacy settings snapshot surfaced in Settings -> Privacy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivacySettingsState {
    /// Ordered entries matching [`PrivacySettingKind::ALL`].
    pub entries: Vec<(PrivacySettingKind, PrivacyRuleView)>,
    /// Whether one or more `account.getPrivacy` requests are loading.
    pub loading: bool,
    /// Whether an `account.setPrivacy` mutation is in flight.
    pub saving: bool,
    /// Latest RPC, validation, or connectivity error message.
    pub error: Option<String>,
}

impl Default for PrivacySettingsState {
    fn default() -> Self {
        Self {
            entries: PrivacySettingKind::ALL
                .into_iter()
                .map(|kind| (kind, PrivacyRuleView::default()))
                .collect(),
            loading: false,
            saving: false,
            error: None,
        }
    }
}

impl PrivacySettingsState {
    /// Telegram offers phone lookup choices only when number visibility is Nobody.
    #[must_use]
    pub fn offers(&self, kind: PrivacySettingKind) -> bool {
        kind != PrivacySettingKind::PhoneDiscovery
            || self
                .rule(PrivacySettingKind::PhoneNumber)
                .is_some_and(|phone| phone.loaded && phone.audience == PrivacyAudience::Nobody)
    }

    /// Returns the rule view for `kind`.
    #[must_use]
    pub fn rule(&self, kind: PrivacySettingKind) -> Option<&PrivacyRuleView> {
        self.entries
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| v)
    }

    /// Returns a mutable reference to the rule view for `kind`.
    pub fn rule_mut(&mut self, kind: PrivacySettingKind) -> Option<&mut PrivacyRuleView> {
        self.entries
            .iter_mut()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| v)
    }
}

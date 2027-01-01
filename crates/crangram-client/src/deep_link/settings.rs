//! Native settings links open a page. Action paths never change account state.
//! See <https://core.telegram.org/api/links#settings-links>.

use crate::NotifyCategory;

/// An existing group of settings that a link can show on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    /// Notifications for a chat category.
    Notifications(NotifyCategory),
    /// Connected devices for this account.
    Devices,
    /// Default message expiry.
    AutoDelete,
    /// Device lock controls.
    Lock,
    /// Account name and bio.
    EditProfile,
    /// Telegram Business tools.
    Business,
    /// Data and storage preferences.
    Data,
}

impl SettingsSection {
    /// Title displayed in navigation and confirmation.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Notifications(NotifyCategory::Chats) => "Group notifications",
            Self::Notifications(NotifyCategory::Broadcasts) => "Channel notifications",
            Self::Notifications(NotifyCategory::Users) => "Notifications",
            Self::Devices => "Devices",
            Self::AutoDelete => "Auto-delete messages",
            Self::Lock => "App lock",
            Self::EditProfile => "Edit profile",
            Self::Business => "Telegram Business",
            Self::Data => "Data and storage",
        }
    }
}

/// A local destination for the active account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsLink {
    /// Settings.
    #[default]
    Overview,
    /// Group of controls that normally appears in the overview.
    Section(SettingsSection),
    /// Appearance.
    Appearance,
    /// App language.
    Language,
    /// Translation.
    Translation,
    /// Chat folders.
    Folders,
    /// Storage usage.
    Storage,
    /// Data usage.
    Usage,
    /// Proxy.
    Proxy,
    /// Privacy.
    Privacy,
    /// Blocked users.
    Blocked,
    /// Connected websites.
    Websites,
    /// Two-step verification.
    Password,
    /// Passkeys.
    Passkeys,
    /// Profile.
    Profile,
    /// Profile photos and usernames.
    ProfileMedia,
    /// Accounts.
    Accounts,
    /// Calls.
    Calls,
    /// My Stars.
    Stars,
    /// Saved Messages.
    SavedMessages,
}

impl SettingsLink {
    pub(super) fn parse(action: &str) -> Option<Self> {
        use SettingsSection as Section;
        let mut parts = action.split('/');
        let host = parts.next()?;
        if host.eq_ignore_ascii_case("stars") && parts.next().is_none() {
            return Some(Self::Stars);
        }
        if !host.eq_ignore_ascii_case("settings") {
            return None;
        }
        // Retain only the nearest supported page. Unknown suffixes and queries
        // cannot trigger logout, account changes, payments or device pairing.
        let page = parts.next().unwrap_or_default();
        let section = parts.next().unwrap_or_default();
        Some(match (page, section) {
            ("appearance" | "themes", _) => Self::Appearance,
            ("language", "translate-chats" | "do-not-translate") => Self::Translation,
            ("language", _) => Self::Language,
            ("folders", _) => Self::Folders,
            ("data", "storage") => Self::Storage,
            ("data", "usage") => Self::Usage,
            ("data", "proxy") => Self::Proxy,
            ("data", _) => Self::Section(Section::Data),
            ("business", _) => Self::Section(Section::Business),
            ("devices", _) => Self::Section(Section::Devices),
            ("notifications", _) => Self::Section(Section::Notifications(match section {
                "groups" => NotifyCategory::Chats,
                "channels" => NotifyCategory::Broadcasts,
                _ => NotifyCategory::Users,
            })),
            ("privacy", "auto-delete") => Self::Section(Section::AutoDelete),
            ("privacy", "passcode") => Self::Section(Section::Lock),
            ("privacy", "blocked") => Self::Blocked,
            ("privacy", "active-websites") => Self::Websites,
            ("privacy", "2sv") | ("password", _) => Self::Password,
            ("privacy", "passkey") => Self::Passkeys,
            ("privacy", _) => Self::Privacy,
            ("edit", "username" | "set-photo") => Self::ProfileMedia,
            ("edit", "add-account") => Self::Accounts,
            ("edit", "birthday" | "channel") | ("my-profile", _) => Self::Profile,
            ("edit", _) => Self::Section(Section::EditProfile),
            ("calls", _) => Self::Calls,
            ("stars", _) => Self::Stars,
            ("saved-messages", _) => Self::SavedMessages,
            _ => Self::Overview,
        })
    }

    /// The destination name for confirmation and link search, without any URL parameters.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Overview => "Settings",
            Self::Section(section) => section.title(),
            Self::Appearance => "Appearance",
            Self::Language => "App language",
            Self::Translation => "Translation",
            Self::Folders => "Chat folders",
            Self::Storage => "Storage usage",
            Self::Usage => "Data usage",
            Self::Proxy => "Proxy",
            Self::Privacy => "Privacy",
            Self::Blocked => "Blocked users",
            Self::Websites => "Connected websites",
            Self::Password => "Two-step verification",
            Self::Passkeys => "Passkeys",
            Self::Profile => "Profile",
            Self::ProfileMedia => "Profile photos and usernames",
            Self::Accounts => "Accounts",
            Self::Calls => "Calls",
            Self::Stars => "My Stars",
            Self::SavedMessages => "Saved Messages",
        }
    }
}

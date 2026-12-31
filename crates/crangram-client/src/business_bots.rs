//! Business bot permissions shown to the account owner.
use std::sync::Arc;

/// One business connection. Access hashes stay in the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessBot {
    /// Telegram bot user ID.
    pub id: i64,
    /// Display name or public username.
    pub name: String,
    /// Recipient rule with named inclusions and exceptions.
    pub audience: String,
    /// Additional actions allowed by the account owner.
    pub permissions: Vec<&'static str>,
    /// Current recipient filters and actions. The revision binds edits to this server response.
    pub grant: BusinessBotGrant,
    /// Telegram always excludes these private chats in addition to the selected filters.
    pub exceptions: Vec<(i64, String)>,
    /// Whether the bot can be addressed for revocation.
    pub can_disconnect: bool,
}

/// Outcome of an account connection request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusinessBotsStatus {
    /// Settings has not requested the list yet.
    #[default]
    Unloaded,
    /// Telegram is checking current connections.
    Loading,
    /// The owner can inspect or revoke an existing connection.
    Ready,
    /// Looking up a bot without granting access.
    Finding,
    /// Telegram did not return an eligible business bot.
    Unavailable,
    /// Waiting for Telegram to accept the reviewed grant.
    Connecting,
    /// Telegram has not confirmed the revocation.
    Disconnecting,
    /// The last response was missing or invalid. Fetch a new list before any change.
    RefreshRequired,
}

/// Snapshot of bot access to this account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessBots {
    /// Eligible bot found by username. Lookup alone never grants access.
    pub candidate: Option<BusinessBotCandidate>,
    /// Revision of the list on which a confirmation depends.
    pub revision: u64,
    /// Current list or removal operation.
    pub status: BusinessBotsStatus,
    /// Last complete list returned by Telegram.
    pub entries: Arc<Vec<BusinessBot>>,
}

/// Business bot identity checked by Telegram before authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessBotCandidate {
    /// Stable user ID bound to this lookup.
    pub id: i64,
    /// Display name with the public username.
    pub name: String,
}

/// Explicit owner approval for one particular bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessBotGrant {
    /// Revision of the lookup response.
    pub revision: u64,
    /// User ID from the reviewed lookup.
    pub bot: i64,
    /// Selected private chats and exceptions.
    pub audience: crate::BusinessAudience,
    /// Only permissions explicitly selected by the owner.
    pub permissions: std::collections::BTreeSet<BusinessBotPermission>,
}

// Keep the permission editor and wire representation in sync.
macro_rules! business_rights {
    ($($right:ident => $field:ident, $label:literal;)+) => {
        /// Optional actions allowed in addition to receiving messages.
        #[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord,Hash)]
        pub enum BusinessBotPermission {
            $(#[doc=$label] $right,)+
        }
        impl BusinessBotPermission {
            /// Available actions in display order.
            pub const ALL:&[Self]=&[$(Self::$right,)+];
            /// Description shared by review and revocation screens.
            pub const fn label(self)->&'static str{
                match self { $(Self::$right=>$label,)+ }
            }
            pub(crate) fn selected(r:&crangram_tl::api::types::BusinessBotRights)->std::collections::BTreeSet<Self>{
                [$(r.$field.then_some(Self::$right),)+].into_iter().flatten().collect()
            }
            pub(crate) fn rights(selected:&std::collections::BTreeSet<Self>)->crangram_tl::api::types::BusinessBotRights{
                crangram_tl::api::types::BusinessBotRights{$($field:selected.contains(&Self::$right),)+}
            }
        }
    }
}

business_rights! {
    Reply => reply, "Send and edit replies within 24 hours of an incoming message";
    ReadMessages => read_messages, "Mark messages as read";
    DeleteSentMessages => delete_sent_messages, "Delete the bot’s messages";
    DeleteReceivedMessages => delete_received_messages, "Delete incoming messages";
    EditName => edit_name, "Change your name";
    EditBio => edit_bio, "Change your bio";
    EditProfilePhoto => edit_profile_photo, "Change your profile photo";
    EditUsername => edit_username, "Change your username";
    ViewGifts => view_gifts, "View gifts and Stars balance";
    SellGifts => sell_gifts, "Convert gifts to Stars";
    ChangeGiftSettings => change_gift_settings, "Change gift privacy";
    TransferAndUpgradeGifts => transfer_and_upgrade_gifts, "Transfer and upgrade gifts";
    TransferStars => transfer_stars, "Transfer or spend your Stars";
    ManageStories => manage_stories, "Post, edit or delete stories";
}

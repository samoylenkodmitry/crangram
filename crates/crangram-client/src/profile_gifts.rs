//! Public profile gifts. Private notes, purchase details and ownership data stay out of snapshots.
use std::sync::Arc;

use crate::{SearchPhase, SharedBytes, StarsList};

/// A server-provided tab. Collection IDs are local to a single profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftCollection {
    /// Telegram's collection selector.
    pub id: i32,
    /// Label chosen by the profile owner.
    pub title: String,
}

/// Identity for overlapping pages. Multiple regular gifts can use the same design.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum ProfileGiftKey {
    /// Unique collectible.
    Collectible(i64),
    /// Channel gift.
    Saved(i64),
    /// User gift service message.
    Message(i32),
}

/// Public presentation data for one displayed gift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileGift {
    /// A public response can omit the service message and saved ID.
    pub key: Option<ProfileGiftKey>,
    /// Design name with the collectible number, when available.
    pub name: String,
    /// Public sender name, if Telegram permits attribution.
    pub sender: Option<String>,
    /// Sticker or model thumbnail supplied with the gift.
    pub preview: Option<SharedBytes>,
    /// Public design attributes in server order.
    pub attributes: Vec<String>,
    /// The profile owner pinned this gift to the top.
    pub pinned: bool,
    /// The profile displays a hosted collectible.
    pub hosted: bool,
}

/// Gift tabs and the selected collection on an open profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileGifts {
    /// Collections from this peer, in server order.
    pub collections: Vec<GiftCollection>,
    /// Collection discovery can fail independently from the public list.
    pub collection_phase: SearchPhase,
    /// Active collection. None selects all public gifts.
    pub collection: Option<i32>,
    /// No page exists until the user opens Gifts.
    pub page: Option<StarsList<ProfileGift>>,
}

impl ProfileGifts {
    pub(crate) fn advertised(count: Option<i32>) -> Option<Arc<Self>> {
        count.is_some_and(|n| n > 0).then(Arc::default)
    }
}

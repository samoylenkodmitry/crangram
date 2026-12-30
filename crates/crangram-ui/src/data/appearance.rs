// What the user chose for the look of the app: the material behind the glass and the colour of
// the glass.

use std::rc::Rc;

use coroflow::{MutableStateFlow, StateFlow};

use super::saved_text::SavedText;

/// What the wallpaper is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Backdrop {
    #[default]
    Water,
    Silk,
    Marble,
    Mercury,
    Pearl,
    Walnut,
    Leather,
    Sand,
    Amethyst,
    Ice,
    Lava,
    Rain,
    /// Painted tiles. A tap turns one to its next picture.
    Tiles,
    /// Tiles with ornaments. A tap turns one to its next ornament.
    Mosaic,
    Snow,
    /// Fir branches with lights. A tap on a light changes its colour.
    Christmas,
}

impl Backdrop {
    pub(crate) const ALL: [Self; 16] = [
        Self::Water,
        Self::Silk,
        Self::Marble,
        Self::Mercury,
        Self::Pearl,
        Self::Walnut,
        Self::Leather,
        Self::Sand,
        Self::Amethyst,
        Self::Ice,
        Self::Lava,
        Self::Rain,
        Self::Tiles,
        Self::Mosaic,
        Self::Snow,
        Self::Christmas,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Water => "Water",
            Self::Silk => "Silk",
            Self::Marble => "Marble",
            Self::Mercury => "Metal",
            Self::Pearl => "Pearl",
            Self::Walnut => "Wood",
            Self::Leather => "Leather",
            Self::Sand => "Sand",
            Self::Amethyst => "Amethyst",
            Self::Ice => "Ice",
            Self::Lava => "Lava",
            Self::Rain => "Rain",
            Self::Tiles => "Tiles",
            Self::Mosaic => "Mosaic",
            Self::Snow => "Snow",
            Self::Christmas => "Christmas",
        }
    }

    /// The name in the saved text and in test tags.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Water => "water",
            Self::Silk => "silk",
            Self::Marble => "marble",
            Self::Mercury => "mercury",
            Self::Pearl => "pearl",
            Self::Walnut => "walnut",
            Self::Leather => "leather",
            Self::Sand => "sand",
            Self::Amethyst => "amethyst",
            Self::Ice => "ice",
            Self::Lava => "lava",
            Self::Rain => "rain",
            Self::Tiles => "tiles",
            Self::Mosaic => "mosaic",
            Self::Snow => "snow",
            Self::Christmas => "christmas",
        }
    }
}

/// The colour of the glass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GlassTint {
    #[default]
    Blue,
    /// Glass without a colour of its own. Accents stay blue.
    Clear,
    Teal,
    Green,
    Gold,
    Coral,
    Rose,
    Violet,
}

impl GlassTint {
    pub(crate) const ALL: [Self; 8] = [
        Self::Blue,
        Self::Clear,
        Self::Teal,
        Self::Green,
        Self::Gold,
        Self::Coral,
        Self::Rose,
        Self::Violet,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Clear => "Clear",
            Self::Teal => "Teal",
            Self::Green => "Green",
            Self::Gold => "Gold",
            Self::Coral => "Coral",
            Self::Rose => "Rose",
            Self::Violet => "Violet",
        }
    }

    /// The name in the saved text and in test tags.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Clear => "clear",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Gold => "gold",
            Self::Coral => "coral",
            Self::Rose => "rose",
            Self::Violet => "violet",
        }
    }
}

/// Configurable quick action triggered by swiping a chat row horizontally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatSwipeAction {
    /// Mark chat read or unread.
    ReadUnread,
    /// Move chat into or out of the Archived Chats folder.
    Archive,
    /// Toggle notifications mute for the chat.
    Mute,
    /// Pin or unpin the chat in its folder.
    Pin,
    /// Disable swipe action in this direction.
    Off,
}

impl ChatSwipeAction {
    pub(crate) const ALL: [Self; 5] = [
        Self::ReadUnread,
        Self::Archive,
        Self::Mute,
        Self::Pin,
        Self::Off,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ReadUnread => "Read / Unread",
            Self::Archive => "Archive",
            Self::Mute => "Mute",
            Self::Pin => "Pin",
            Self::Off => "Off",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::ReadUnread => "read",
            Self::Archive => "archive",
            Self::Mute => "mute",
            Self::Pin => "pin",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Appearance {
    pub(crate) backdrop: Backdrop,
    pub(crate) tint: GlassTint,
    pub(crate) swipe_right: ChatSwipeAction,
    pub(crate) swipe_left: ChatSwipeAction,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            backdrop: Backdrop::default(),
            tint: GlassTint::default(),
            swipe_right: ChatSwipeAction::ReadUnread,
            swipe_left: ChatSwipeAction::Archive,
        }
    }
}

impl Appearance {
    fn to_text(self) -> String {
        format!(
            "backdrop = {}\ntint = {}\nswipe_right = {}\nswipe_left = {}\n",
            self.backdrop.key(),
            self.tint.key(),
            self.swipe_right.key(),
            self.swipe_left.key(),
        )
    }

    // A line that names nothing known is skipped, so an older version of the app can read the
    // text of a newer one.
    fn from_text(text: &str) -> Self {
        let mut read = Self::default();
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let value = value.trim();
            match name.trim() {
                "backdrop" => {
                    let known = Backdrop::ALL.into_iter().find(|known| known.key() == value);
                    read.backdrop = known.unwrap_or_default();
                }
                "tint" => {
                    let known = GlassTint::ALL
                        .into_iter()
                        .find(|known| known.key() == value);
                    read.tint = known.unwrap_or_default();
                }
                "swipe_right" => {
                    if let Some(known) = ChatSwipeAction::ALL
                        .into_iter()
                        .find(|known| known.key() == value)
                    {
                        read.swipe_right = known;
                    }
                }
                "swipe_left" => {
                    if let Some(known) = ChatSwipeAction::ALL
                        .into_iter()
                        .find(|known| known.key() == value)
                    {
                        read.swipe_left = known;
                    }
                }
                _ => {}
            }
        }
        read
    }
}

/// Holds the look of the app and keeps it between two starts.
#[derive(Clone)]
pub(crate) struct AppearanceRepository {
    look: MutableStateFlow<Appearance>,
    saved: Rc<SavedText>,
}

impl AppearanceRepository {
    pub(super) fn new(saved: SavedText) -> Self {
        Self {
            look: MutableStateFlow::new(Appearance::from_text(&saved.load())),
            saved: Rc::new(saved),
        }
    }

    pub(crate) fn look(&self) -> StateFlow<Appearance> {
        self.look.as_state_flow()
    }

    pub(crate) fn choose(&self, look: Appearance) {
        self.saved.save(&look.to_text());
        self.look.set(look);
    }
}

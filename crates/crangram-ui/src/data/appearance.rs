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
    /// A mountain lake at dusk or on a misty morning.
    Lake,
}

impl Backdrop {
    pub(crate) const ALL: [Self; 17] = [
        Self::Lake,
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
            Self::Lake => "Lake",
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
            Self::Lake => "lake",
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
    /// Open the menu beside the chat list. The row stays where it is.
    Menu,
    /// Disable swipe action in this direction.
    Off,
}

impl ChatSwipeAction {
    /// The choices for a swipe to the right. The menu lies on the left side.
    pub(crate) const RIGHT: [Self; 6] = [
        Self::Menu,
        Self::ReadUnread,
        Self::Archive,
        Self::Mute,
        Self::Pin,
        Self::Off,
    ];

    /// The choices for a swipe to the left.
    pub(crate) const LEFT: [Self; 5] = [
        Self::ReadUnread,
        Self::Archive,
        Self::Mute,
        Self::Pin,
        Self::Off,
    ];

    /// Whether the row moves under the finger.
    pub(crate) fn moves_row(self) -> bool {
        !matches!(self, Self::Menu | Self::Off)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ReadUnread => "Read / Unread",
            Self::Archive => "Archive",
            Self::Mute => "Mute",
            Self::Pin => "Pin",
            Self::Menu => "Menu",
            Self::Off => "Off",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::ReadUnread => "read_unread",
            Self::Archive => "archive",
            Self::Mute => "mute",
            Self::Pin => "pin",
            Self::Menu => "menu",
            Self::Off => "off",
        }
    }
}

/// How the app switches automatically between day and night palettes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AutoNightMode {
    /// Follow Cranpose's OS system theme (`isSystemInDarkTheme`).
    #[default]
    System,
    /// Switch to dark between `night_start_hour` and `night_end_hour`.
    Scheduled,
    /// Always use the daytime palette.
    Light,
    /// Always use the nighttime palette.
    Dark,
}

impl AutoNightMode {
    pub(crate) const ALL: [Self; 4] = [Self::System, Self::Scheduled, Self::Light, Self::Dark];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Scheduled => "Scheduled",
            Self::Light => "Day",
            Self::Dark => "Night",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Scheduled => "scheduled",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(crate) fn resolve_dark(
        self,
        unix_secs: i64,
        night_start_hour: u8,
        night_end_hour: u8,
    ) -> Option<bool> {
        match self {
            Self::System => None,
            Self::Light => Some(false),
            Self::Dark => Some(true),
            Self::Scheduled => {
                let hour = (unix_secs.rem_euclid(86_400) / 3_600) as u8;
                let start = night_start_hour % 24;
                let end = night_end_hour % 24;
                let is_night = if start < end {
                    hour >= start && hour < end
                } else if start > end {
                    hour >= start || hour < end
                } else {
                    false
                };
                Some(is_night)
            }
        }
    }
}

/// Battery threshold at which Power Saving Mode engages automatically via Cranpose `power`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PowerSavingThreshold {
    #[default]
    Off,
    Battery10,
    Battery20,
    Battery30,
    Always,
}

impl PowerSavingThreshold {
    pub(crate) const ALL: [Self; 5] = [
        Self::Off,
        Self::Battery10,
        Self::Battery20,
        Self::Battery30,
        Self::Always,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Battery10 => "10%",
            Self::Battery20 => "20%",
            Self::Battery30 => "30%",
            Self::Always => "Always",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Battery10 => "10",
            Self::Battery20 => "20",
            Self::Battery30 => "30",
            Self::Always => "always",
        }
    }

    pub(crate) const fn battery_percent(self) -> Option<u8> {
        match self {
            Self::Battery10 => Some(10),
            Self::Battery20 => Some(20),
            Self::Battery30 => Some(30),
            Self::Off | Self::Always => None,
        }
    }
}

/// Granular Power Saving Mode rules evaluated against Cranpose [`cranpose_services::PowerState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PowerSavingPrefs {
    pub(crate) threshold: PowerSavingThreshold,
    pub(crate) disable_animations: bool,
    pub(crate) disable_autoplay_gifs: bool,
    pub(crate) disable_autoplay_videos: bool,
}

impl Default for PowerSavingPrefs {
    fn default() -> Self {
        Self {
            threshold: PowerSavingThreshold::Off,
            disable_animations: true,
            disable_autoplay_gifs: true,
            disable_autoplay_videos: true,
        }
    }
}

impl PowerSavingPrefs {
    pub(crate) fn is_active(self, power: cranpose_services::PowerState) -> bool {
        match self.threshold {
            PowerSavingThreshold::Off => false,
            PowerSavingThreshold::Always => true,
            threshold => {
                if power.should_pause_work() {
                    return true;
                }
                if let (Some(limit), cranpose_services::PowerReading::Known(battery)) =
                    (threshold.battery_percent(), power.battery)
                {
                    !battery.charging && battery.percent <= limit
                } else {
                    false
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Appearance {
    pub(crate) backdrop: Backdrop,
    pub(crate) tint: GlassTint,
    pub(crate) swipe_right: ChatSwipeAction,
    pub(crate) swipe_left: ChatSwipeAction,
    pub(crate) night_mode: AutoNightMode,
    pub(crate) night_start_hour: u8,
    pub(crate) night_end_hour: u8,
    pub(crate) power_saving: PowerSavingPrefs,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            backdrop: Backdrop::default(),
            tint: GlassTint::default(),
            swipe_right: ChatSwipeAction::Menu,
            swipe_left: ChatSwipeAction::Archive,
            night_mode: AutoNightMode::System,
            night_start_hour: 22,
            night_end_hour: 7,
            power_saving: PowerSavingPrefs::default(),
        }
    }
}

impl Appearance {
    fn to_text(self) -> String {
        use std::fmt::Write as _;

        let defaults = Self::default();
        let mut out = format!(
            "backdrop = {}\ntint = {}\nswipe_right = {}\nswipe_left = {}\n",
            self.backdrop.key(),
            self.tint.key(),
            self.swipe_right.key(),
            self.swipe_left.key(),
        );
        if self.night_mode != defaults.night_mode {
            let _ = writeln!(out, "night_mode = {}", self.night_mode.key());
        }
        if self.night_start_hour % 24 != defaults.night_start_hour {
            let _ = writeln!(out, "night_start_hour = {}", self.night_start_hour % 24);
        }
        if self.night_end_hour % 24 != defaults.night_end_hour {
            let _ = writeln!(out, "night_end_hour = {}", self.night_end_hour % 24);
        }
        if self.power_saving.threshold != defaults.power_saving.threshold {
            let _ = writeln!(
                out,
                "power_threshold = {}",
                self.power_saving.threshold.key()
            );
        }
        if self.power_saving.disable_animations != defaults.power_saving.disable_animations {
            let _ = writeln!(
                out,
                "power_animations = {}",
                self.power_saving.disable_animations
            );
        }
        if self.power_saving.disable_autoplay_gifs != defaults.power_saving.disable_autoplay_gifs {
            let _ = writeln!(
                out,
                "power_gifs = {}",
                self.power_saving.disable_autoplay_gifs
            );
        }
        if self.power_saving.disable_autoplay_videos
            != defaults.power_saving.disable_autoplay_videos
        {
            let _ = writeln!(
                out,
                "power_videos = {}",
                self.power_saving.disable_autoplay_videos
            );
        }
        out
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
                    // Older versions wrote "read" for everybody who chose nothing. It reads as the
                    // default.
                    if let Some(known) = ChatSwipeAction::RIGHT
                        .into_iter()
                        .find(|known| known.key() == value)
                    {
                        read.swipe_right = known;
                    }
                }
                "swipe_left" => {
                    if value == "read" {
                        read.swipe_left = ChatSwipeAction::ReadUnread;
                    } else if let Some(known) = ChatSwipeAction::LEFT
                        .into_iter()
                        .find(|known| known.key() == value)
                    {
                        read.swipe_left = known;
                    }
                }
                "night_mode" => {
                    if let Some(known) = AutoNightMode::ALL
                        .into_iter()
                        .find(|known| known.key() == value)
                    {
                        read.night_mode = known;
                    }
                }
                "night_start_hour" => {
                    if let Ok(hour) = value.parse::<u8>() {
                        read.night_start_hour = hour % 24;
                    }
                }
                "night_end_hour" => {
                    if let Ok(hour) = value.parse::<u8>() {
                        read.night_end_hour = hour % 24;
                    }
                }
                "power_threshold" => {
                    if let Some(known) = PowerSavingThreshold::ALL
                        .into_iter()
                        .find(|known| known.key() == value)
                    {
                        read.power_saving.threshold = known;
                    }
                }
                "power_animations" => {
                    if let Ok(flag) = value.parse::<bool>() {
                        read.power_saving.disable_animations = flag;
                    }
                }
                "power_gifs" => {
                    if let Ok(flag) = value.parse::<bool>() {
                        read.power_saving.disable_autoplay_gifs = flag;
                    }
                }
                "power_videos" => {
                    if let Ok(flag) = value.parse::<bool>() {
                        read.power_saving.disable_autoplay_videos = flag;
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

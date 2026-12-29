//! Extended appearance preferences, per-chat wallpapers, accent themes,
//! scalable text sizing, and reduced motion / reduced transparency controls (`X02`).

use cranpose_services::blob_store;

use crate::{ClientError, model::ChatId};

const NAMESPACE: &str = "crangram";
const STORAGE_KEY: &str = "appearance_prefs";
const MAGIC: &[u8; 4] = b"CGAP";
const VERSION: u8 = 1;

/// Minimum supported UI text scale percentage.
pub const TEXT_SCALE_MIN_PERCENT: u16 = 85;
/// Default UI text scale percentage.
pub const TEXT_SCALE_DEFAULT_PERCENT: u16 = 100;
/// Maximum supported UI text scale percentage.
pub const TEXT_SCALE_MAX_PERCENT: u16 = 150;
/// Standard user-selectable text scale presets in Settings.
pub const TEXT_SCALE_PRESETS: [u16; 5] = [85, 100, 115, 130, 150];

/// Curated accent colour themes independent of the glass tint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppearanceAccent {
    /// Follow the chosen glass tint's accent hue.
    #[default]
    Default,
    /// Deep cobalt blue accent.
    Ocean,
    /// Botanical emerald green accent.
    Emerald,
    /// Warm amber gold accent.
    Amber,
    /// Vivid crimson red accent.
    Crimson,
    /// Royal orchid violet accent.
    Orchid,
    /// Neutral graphite slate accent.
    Slate,
    /// Cool seafoam mint accent.
    Mint,
}

impl AppearanceAccent {
    /// All selectable accent presets in display order.
    pub const ALL: [Self; 8] = [
        Self::Default,
        Self::Ocean,
        Self::Emerald,
        Self::Amber,
        Self::Crimson,
        Self::Orchid,
        Self::Slate,
        Self::Mint,
    ];

    /// Short human-readable label for Settings chips and semantics.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Follow Glass",
            Self::Ocean => "Ocean",
            Self::Emerald => "Emerald",
            Self::Amber => "Amber",
            Self::Crimson => "Crimson",
            Self::Orchid => "Orchid",
            Self::Slate => "Slate",
            Self::Mint => "Mint",
        }
    }

    /// Stable lowercase key used in UI test tags and serialization.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Ocean => "ocean",
            Self::Emerald => "emerald",
            Self::Amber => "amber",
            Self::Crimson => "crimson",
            Self::Orchid => "orchid",
            Self::Slate => "slate",
            Self::Mint => "mint",
        }
    }

    /// Encodes the preset to a single stable byte tag.
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Ocean => 1,
            Self::Emerald => 2,
            Self::Amber => 3,
            Self::Crimson => 4,
            Self::Orchid => 5,
            Self::Slate => 6,
            Self::Mint => 7,
        }
    }

    /// Decodes a stable byte tag into an accent preset.
    pub const fn from_u8(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Default),
            1 => Some(Self::Ocean),
            2 => Some(Self::Emerald),
            3 => Some(Self::Amber),
            4 => Some(Self::Crimson),
            5 => Some(Self::Orchid),
            6 => Some(Self::Slate),
            7 => Some(Self::Mint),
            _ => None,
        }
    }
}

/// Summary of a Telegram cloud or gradient wallpaper (`WallPaper` / `WallPaperNoFile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TelegramWallpaperEntry {
    /// Telegram wallpaper identifier (`0` for ad-hoc solid/gradient specs).
    pub id: i64,
    /// Access hash for file-backed `WallPaper` entries (`None` for `WallPaperNoFile`).
    pub access_hash: Option<i64>,
    /// Shareable wallpaper slug when present.
    pub slug: Option<String>,
    /// Whether the wallpaper is marked for dark mode.
    pub dark: bool,
    /// Whether the wallpaper uses a pattern overlay.
    pub pattern: bool,
    /// Primary 24-bit RGB background colour (`0xRRGGBB`), if specified.
    pub background_color: Option<u32>,
    /// Secondary 24-bit RGB gradient stop, if specified.
    pub second_background_color: Option<u32>,
    /// Third 24-bit RGB gradient stop, if specified.
    pub third_background_color: Option<u32>,
    /// Fourth 24-bit RGB gradient stop, if specified.
    pub fourth_background_color: Option<u32>,
    /// Pattern intensity (`-100..=100`), if specified.
    pub intensity: Option<i32>,
    /// Gradient rotation angle in degrees, if specified.
    pub rotation: Option<i32>,
    /// Associated chat theme emoticon, if any.
    pub emoticon: Option<String>,
}

/// Per-chat wallpaper and accent override stored locally and/or synced with Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatWallpaperOverride {
    /// Target conversation identifier.
    pub chat_id: ChatId,
    /// Optional local shader backdrop key (e.g. `"amethyst"`, `"marble"`, `"sand"`).
    pub local_backdrop: Option<String>,
    /// Optional per-chat accent theme override.
    pub accent_override: Option<AppearanceAccent>,
    /// Optional Telegram cloud or gradient wallpaper applied to this chat.
    pub telegram_wallpaper: Option<TelegramWallpaperEntry>,
    /// Optional Telegram chat theme emoticon applied via `messages.setChatTheme`.
    pub theme_emoticon: Option<String>,
    /// Whether a cloud wallpaper was applied for both participants in a private chat.
    pub for_both: bool,
    /// Whether the local user explicitly overrode a peer-suggested wallpaper.
    pub overridden: bool,
}

/// Scope when applying a Telegram cloud wallpaper to a private chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatWallpaperScope {
    /// Apply only on this account's side.
    #[default]
    SelfOnly,
    /// Apply for both participants where Telegram permits it.
    ForBoth,
}

/// Mutation dispatched by `ClientCommand::SetChatWallpaper`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatWallpaperAction {
    /// Sets local backdrop key and/or accent theme override for this chat immediately.
    SetLocal {
        /// Local shader backdrop key (`None` keeps default backdrop).
        local_backdrop: Option<String>,
        /// Per-chat accent preset (`None` keeps global accent).
        accent_override: Option<AppearanceAccent>,
    },
    /// Applies a Telegram server or gradient wallpaper via `messages.setChatWallPaper`.
    SetTelegram {
        /// Selected wallpaper definition.
        wallpaper: TelegramWallpaperEntry,
        /// Whether to apply only for self or for both chat participants.
        scope: ChatWallpaperScope,
    },
    /// Reverts both local and Telegram server wallpaper overrides for this chat.
    Revert,
}

/// Partial update for global extended appearance and accessibility settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppearancePrefsUpdate {
    /// Updated global accent theme preset.
    pub accent_theme: Option<AppearanceAccent>,
    /// Updated text size scale percentage (clamped to `85..=150`).
    pub text_scale_percent: Option<u16>,
    /// Updated reduced motion toggle.
    pub reduce_motion: Option<bool>,
    /// Updated reduced transparency toggle.
    pub reduce_transparency: Option<bool>,
}

/// Public snapshot slice for extended appearance, per-chat wallpapers, and accessibility (`X02`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppearancePrefsState {
    /// Active global accent theme preset.
    pub accent_theme: AppearanceAccent,
    /// Active UI text scale percentage (`85..=150`, default `100`).
    pub text_scale_percent: u16,
    /// Whether in-app reduced motion mode is active.
    pub reduce_motion: bool,
    /// Whether in-app reduced transparency (opaque high-contrast glass) is active.
    pub reduce_transparency: bool,
    /// Available Telegram cloud/gradient wallpapers loaded from `account.getWallPapers`.
    pub wallpapers_catalog: Vec<TelegramWallpaperEntry>,
    /// Per-chat wallpaper, accent, and chat-theme overrides.
    pub chat_wallpapers: Vec<ChatWallpaperOverride>,
    /// Whether `account.getWallPapers` is currently in flight.
    pub loading_wallpapers: bool,
    /// Chat currently awaiting a `messages.setChatWallPaper` or `messages.setChatTheme` reply.
    pub updating_chat: Option<ChatId>,
    /// Transient confirmation banner inside appearance dialogs.
    pub status_message: Option<String>,
    /// Last appearance RPC error, if any.
    pub error: Option<String>,
}

impl Default for AppearancePrefsState {
    fn default() -> Self {
        Self {
            accent_theme: AppearanceAccent::Default,
            text_scale_percent: TEXT_SCALE_DEFAULT_PERCENT,
            reduce_motion: false,
            reduce_transparency: false,
            wallpapers_catalog: Vec::new(),
            chat_wallpapers: Vec::new(),
            loading_wallpapers: false,
            updating_chat: None,
            status_message: None,
            error: None,
        }
    }
}

impl AppearancePrefsState {
    /// Text scale multiplier derived from `text_scale_percent` (`0.85..=1.50`).
    pub fn text_scale_factor(&self) -> f32 {
        f32::from(clamp_text_scale(self.text_scale_percent)) / 100.0
    }

    /// Returns the per-chat wallpaper/accent override for `chat_id`, if any.
    pub fn chat_override(&self, chat_id: ChatId) -> Option<&ChatWallpaperOverride> {
        self.chat_wallpapers
            .iter()
            .find(|entry| entry.chat_id == chat_id)
    }
}

pub(crate) fn clamp_text_scale(percent: u16) -> u16 {
    percent.clamp(TEXT_SCALE_MIN_PERCENT, TEXT_SCALE_MAX_PERCENT)
}

pub(crate) fn load_appearance_prefs() -> Result<Option<AppearancePrefsState>, ClientError> {
    let Some(bytes) = blob_store().read(NAMESPACE, STORAGE_KEY)? else {
        return Ok(None);
    };
    decode_prefs(&bytes).map(Some)
}

pub(crate) fn save_appearance_prefs(state: &AppearancePrefsState) -> Result<(), ClientError> {
    let bytes = encode_prefs(state);
    blob_store().write(NAMESPACE, STORAGE_KEY, &bytes)?;
    blob_store().flush()?;
    Ok(())
}

fn encode_prefs(state: &AppearancePrefsState) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + state.chat_wallpapers.len() * 48);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(state.accent_theme.to_u8());
    out.extend_from_slice(&clamp_text_scale(state.text_scale_percent).to_le_bytes());
    let mut flags = 0_u8;
    if state.reduce_motion {
        flags |= 1 << 0;
    }
    if state.reduce_transparency {
        flags |= 1 << 1;
    }
    out.push(flags);

    let count = u32::try_from(state.chat_wallpapers.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for entry in &state.chat_wallpapers {
        write_chat_id(&mut out, entry.chat_id);
        write_opt_str(&mut out, entry.local_backdrop.as_deref());
        match entry.accent_override {
            Some(accent) => {
                out.push(1);
                out.push(accent.to_u8());
            }
            None => out.push(0),
        }
        write_opt_str(&mut out, entry.theme_emoticon.as_deref());
        let mut entry_flags = 0_u8;
        if entry.for_both {
            entry_flags |= 1 << 0;
        }
        if entry.overridden {
            entry_flags |= 1 << 1;
        }
        if entry.telegram_wallpaper.is_some() {
            entry_flags |= 1 << 2;
        }
        out.push(entry_flags);
        if let Some(wp) = &entry.telegram_wallpaper {
            write_wallpaper(&mut out, wp);
        }
    }
    out
}

fn decode_prefs(bytes: &[u8]) -> Result<AppearancePrefsState, ClientError> {
    if bytes.len() < 13 || &bytes[0..4] != MAGIC || bytes[4] != VERSION {
        return Err(ClientError::InvalidState("invalid appearance prefs header"));
    }
    let mut pos = 5;
    let accent_theme = AppearanceAccent::from_u8(read_u8(bytes, &mut pos)?).unwrap_or_default();
    let text_scale_percent = clamp_text_scale(read_u16(bytes, &mut pos)?);
    let flags = read_u8(bytes, &mut pos)?;
    let reduce_motion = (flags & (1 << 0)) != 0;
    let reduce_transparency = (flags & (1 << 1)) != 0;
    let count = read_u32(bytes, &mut pos)? as usize;
    let mut chat_wallpapers = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        let chat_id = read_chat_id(bytes, &mut pos)?;
        let local_backdrop = read_opt_str(bytes, &mut pos)?;
        let accent_override = match read_u8(bytes, &mut pos)? {
            0 => None,
            1 => AppearanceAccent::from_u8(read_u8(bytes, &mut pos)?),
            _ => return Err(ClientError::InvalidState("invalid chat accent tag")),
        };
        let theme_emoticon = read_opt_str(bytes, &mut pos)?;
        let entry_flags = read_u8(bytes, &mut pos)?;
        let for_both = (entry_flags & (1 << 0)) != 0;
        let overridden = (entry_flags & (1 << 1)) != 0;
        let telegram_wallpaper = if (entry_flags & (1 << 2)) != 0 {
            Some(read_wallpaper(bytes, &mut pos)?)
        } else {
            None
        };
        chat_wallpapers.push(ChatWallpaperOverride {
            chat_id,
            local_backdrop,
            accent_override,
            telegram_wallpaper,
            theme_emoticon,
            for_both,
            overridden,
        });
    }
    Ok(AppearancePrefsState {
        accent_theme,
        text_scale_percent,
        reduce_motion,
        reduce_transparency,
        chat_wallpapers,
        ..AppearancePrefsState::default()
    })
}

fn write_chat_id(out: &mut Vec<u8>, chat: ChatId) {
    match chat {
        ChatId::User(id) => {
            out.push(0);
            out.extend_from_slice(&id.to_le_bytes());
        }
        ChatId::Group(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_le_bytes());
        }
        ChatId::Channel(id) => {
            out.push(2);
            out.extend_from_slice(&id.to_le_bytes());
        }
        ChatId::Secret(id) => {
            out.push(3);
            out.extend_from_slice(&i64::from(id).to_le_bytes());
        }
    }
}

fn read_chat_id(bytes: &[u8], pos: &mut usize) -> Result<ChatId, ClientError> {
    let tag = read_u8(bytes, pos)?;
    let raw = read_i64(bytes, pos)?;
    match tag {
        0 => Ok(ChatId::User(raw)),
        1 => Ok(ChatId::Group(raw)),
        2 => Ok(ChatId::Channel(raw)),
        3 => i32::try_from(raw)
            .map(ChatId::Secret)
            .map_err(|_| ClientError::InvalidState("secret chat id out of range")),
        _ => Err(ClientError::InvalidState("invalid chat id tag")),
    }
}

fn write_wallpaper(out: &mut Vec<u8>, wp: &TelegramWallpaperEntry) {
    out.extend_from_slice(&wp.id.to_le_bytes());
    write_opt_i64(out, wp.access_hash);
    write_opt_str(out, wp.slug.as_deref());
    let mut flags = 0_u8;
    if wp.dark {
        flags |= 1 << 0;
    }
    if wp.pattern {
        flags |= 1 << 1;
    }
    out.push(flags);
    write_opt_u32(out, wp.background_color);
    write_opt_u32(out, wp.second_background_color);
    write_opt_u32(out, wp.third_background_color);
    write_opt_u32(out, wp.fourth_background_color);
    write_opt_i32(out, wp.intensity);
    write_opt_i32(out, wp.rotation);
    write_opt_str(out, wp.emoticon.as_deref());
}

fn read_wallpaper(bytes: &[u8], pos: &mut usize) -> Result<TelegramWallpaperEntry, ClientError> {
    let id = read_i64(bytes, pos)?;
    let access_hash = read_opt_i64(bytes, pos)?;
    let slug = read_opt_str(bytes, pos)?;
    let flags = read_u8(bytes, pos)?;
    let background_color = read_opt_u32(bytes, pos)?;
    let second_background_color = read_opt_u32(bytes, pos)?;
    let third_background_color = read_opt_u32(bytes, pos)?;
    let fourth_background_color = read_opt_u32(bytes, pos)?;
    let intensity = read_opt_i32(bytes, pos)?;
    let rotation = read_opt_i32(bytes, pos)?;
    let emoticon = read_opt_str(bytes, pos)?;
    Ok(TelegramWallpaperEntry {
        id,
        access_hash,
        slug,
        dark: (flags & (1 << 0)) != 0,
        pattern: (flags & (1 << 1)) != 0,
        background_color,
        second_background_color,
        third_background_color,
        fourth_background_color,
        intensity,
        rotation,
        emoticon,
    })
}

fn write_opt_str(out: &mut Vec<u8>, value: Option<&str>) {
    match value {
        Some(text) => {
            out.push(1);
            let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        None => out.push(0),
    }
}

fn read_opt_str(bytes: &[u8], pos: &mut usize) -> Result<Option<String>, ClientError> {
    match read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => {
            let len = read_u32(bytes, pos)? as usize;
            let end = pos.checked_add(len).ok_or(ClientError::InvalidState(
                "appearance string length overflow",
            ))?;
            let slice = bytes
                .get(*pos..end)
                .ok_or(ClientError::InvalidState("truncated appearance string"))?;
            *pos = end;
            let text = std::str::from_utf8(slice)
                .map_err(|_| ClientError::InvalidState("invalid utf-8 in appearance prefs"))?;
            Ok(Some(text.to_owned()))
        }
        _ => Err(ClientError::InvalidState("invalid option string tag")),
    }
}

fn write_opt_i64(out: &mut Vec<u8>, value: Option<i64>) {
    match value {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn read_opt_i64(bytes: &[u8], pos: &mut usize) -> Result<Option<i64>, ClientError> {
    match read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => read_i64(bytes, pos).map(Some),
        _ => Err(ClientError::InvalidState("invalid opt i64 tag")),
    }
}

fn write_opt_u32(out: &mut Vec<u8>, value: Option<u32>) {
    match value {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn read_opt_u32(bytes: &[u8], pos: &mut usize) -> Result<Option<u32>, ClientError> {
    match read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => read_u32(bytes, pos).map(Some),
        _ => Err(ClientError::InvalidState("invalid opt u32 tag")),
    }
}

fn write_opt_i32(out: &mut Vec<u8>, value: Option<i32>) {
    match value {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn read_opt_i32(bytes: &[u8], pos: &mut usize) -> Result<Option<i32>, ClientError> {
    match read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => read_i32(bytes, pos).map(Some),
        _ => Err(ClientError::InvalidState("invalid opt i32 tag")),
    }
}

fn read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, ClientError> {
    let val = *bytes
        .get(*pos)
        .ok_or(ClientError::InvalidState("truncated appearance u8"))?;
    *pos += 1;
    Ok(val)
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, ClientError> {
    let end = *pos + 2;
    let slice = bytes
        .get(*pos..end)
        .ok_or(ClientError::InvalidState("truncated appearance u16"))?;
    *pos = end;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, ClientError> {
    let end = *pos + 4;
    let slice = bytes
        .get(*pos..end)
        .ok_or(ClientError::InvalidState("truncated appearance u32"))?;
    *pos = end;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32(bytes: &[u8], pos: &mut usize) -> Result<i32, ClientError> {
    read_u32(bytes, pos).map(u32::cast_signed)
}

fn read_i64(bytes: &[u8], pos: &mut usize) -> Result<i64, ClientError> {
    let end = *pos + 8;
    let slice = bytes
        .get(*pos..end)
        .ok_or(ClientError::InvalidState("truncated appearance i64"))?;
    *pos = end;
    Ok(i64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

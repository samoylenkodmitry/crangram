//! Application localization, Telegram LangPack synchronization, CLDR plural rules,
//! locale-aware date/time formatting, bidirectional text helpers, and glyph fallback (`X01`).

use std::collections::BTreeMap;

use cranpose_services::blob_store;

use crate::ClientError;

const NAMESPACE: &str = "crangram";
const STORAGE_KEY: &str = "localization";
const MAGIC: &[u8; 4] = b"CGLP";
const VERSION: u8 = 1;

/// Default Telegram langpack identifier requested from `langpack.*` RPCs.
pub const DEFAULT_LANG_PACK: &str = "tdesktop";

/// Preferred clock display format for localized timestamps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClockFormat {
    /// 24-hour clock (e.g. `14:05`).
    #[default]
    Hour24,
    /// 12-hour AM/PM clock (e.g. `2:05 PM`).
    Hour12,
}

impl ClockFormat {
    /// Encodes clock format as a stable storage byte.
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Hour24 => 0,
            Self::Hour12 => 1,
        }
    }

    /// Decodes a storage byte into a clock format.
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Hour24),
            1 => Some(Self::Hour12),
            _ => None,
        }
    }
}

/// Primary reading direction for layouts and bidirectional text spans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextDirection {
    /// Left-to-right scripts (Latin, Cyrillic, Greek, CJK, etc.).
    #[default]
    Ltr,
    /// Right-to-left scripts (Arabic, Hebrew, Persian, Urdu, etc.).
    Rtl,
}

/// CLDR cardinal plural category used by Telegram's `langPackStringPluralized`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PluralCategory {
    /// Exact zero form (used by Arabic and similar languages).
    Zero,
    /// Singular form (`1`, or numbers ending in `1` except `11` in Slavic languages).
    One,
    /// Dual form (`2` in Arabic and Hebrew).
    Two,
    /// Paucal form (`2..=4` in Slavic languages, `3..=10` in Arabic).
    Few,
    /// Many form (`5..=20`, `0`, etc. in Slavic languages; `11..=99` in Arabic).
    Many,
    /// Default fallback form.
    Other,
}

/// Summary of an available Telegram interface language (`LangPackLanguage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LangPackLanguageEntry {
    /// BCP-47 / Telegram language code (e.g. `"en"`, `"ru"`, `"ar"`, `"zh-hans"`).
    pub lang_code: String,
    /// Optional fallback base language code.
    pub base_lang_code: Option<String>,
    /// CLDR plural rule code (e.g. `"en"`, `"ru"`, `"ar"`).
    pub plural_code: String,
    /// English display name (e.g. `"Arabic"`).
    pub name: String,
    /// Native display name (e.g. `"العربية"`).
    pub native_name: String,
    /// Whether this language uses right-to-left layout.
    pub rtl: bool,
    /// Whether Telegram marks this pack as official.
    pub official: bool,
    /// Whether Telegram marks this pack as beta.
    pub beta: bool,
    /// Total translatable strings in the pack.
    pub strings_count: i32,
    /// Number of translated strings in the pack.
    pub translated_count: i32,
}

/// Pluralized translation template matching Telegram's `langPackStringPluralized`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralizedString {
    /// Optional `zero` variant.
    pub zero: Option<String>,
    /// Optional `one` variant.
    pub one: Option<String>,
    /// Optional `two` variant.
    pub two: Option<String>,
    /// Optional `few` variant.
    pub few: Option<String>,
    /// Optional `many` variant.
    pub many: Option<String>,
    /// Required fallback `other` variant.
    pub other: String,
}

impl PluralizedString {
    /// Formats this pluralized entry for `count` under the CLDR rules of `plural_code`.
    #[must_use]
    pub fn format(&self, plural_code: &str, count: u64) -> String {
        let template = match cldr_plural_category(plural_code, count) {
            PluralCategory::Zero => self.zero.as_deref(),
            PluralCategory::One => self.one.as_deref(),
            PluralCategory::Two => self.two.as_deref(),
            PluralCategory::Few => self.few.as_deref(),
            PluralCategory::Many => self.many.as_deref(),
            PluralCategory::Other => None,
        }
        .unwrap_or(&self.other);
        substitute_count(template, count)
    }
}

/// Single localized string entry in a Telegram language pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LangPackEntry {
    /// Simple unpluralized string.
    Plain(String),
    /// CLDR pluralized string.
    Pluralized(PluralizedString),
}

/// Public snapshot slice for application localization, langpacks, and bidirectional layout (`X01`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizationState {
    /// Active Telegram language code (default `"en"`).
    pub active_lang_code: String,
    /// Active CLDR plural rule code (default `"en"`).
    pub plural_code: String,
    /// Active native language display name (default `"English"`).
    pub active_native_name: String,
    /// Whether the active language uses right-to-left layout.
    pub rtl: bool,
    /// Preferred 24-hour or 12-hour clock format.
    pub clock_format: ClockFormat,
    /// Active Telegram langpack version (`0` before downloading remote strings).
    pub lang_pack_version: i32,
    /// Downloaded Telegram language pack string table (key -> entry).
    pub strings: BTreeMap<String, LangPackEntry>,
    /// Available languages (built-in starter catalog merged with `langpack.getLanguages`).
    pub available_languages: Vec<LangPackLanguageEntry>,
    /// Whether `langpack.getLanguages` is currently in flight.
    pub loading_languages: bool,
    /// Language code currently downloading via `langpack.getLangPack` / `getDifference`.
    pub loading_pack_code: Option<String>,
    /// Transient confirmation banner inside the language picker dialog.
    pub status_message: Option<String>,
    /// Last localization RPC error, if any.
    pub error: Option<String>,
}

impl Default for LocalizationState {
    fn default() -> Self {
        Self {
            active_lang_code: "en".to_owned(),
            plural_code: "en".to_owned(),
            active_native_name: "English".to_owned(),
            rtl: false,
            clock_format: ClockFormat::Hour24,
            lang_pack_version: 0,
            strings: BTreeMap::new(),
            available_languages: builtin_languages(),
            loading_languages: false,
            loading_pack_code: None,
            status_message: None,
            error: None,
        }
    }
}

impl LocalizationState {
    /// Resolves a plain translation key from the downloaded langpack, falling back to `fallback`.
    #[must_use]
    pub fn resolve_text<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        match self.strings.get(key) {
            Some(LangPackEntry::Plain(value)) if !value.is_empty() => value.as_str(),
            _ => fallback,
        }
    }

    /// Formats a pluralized message count using the downloaded langpack or built-in CLDR templates.
    #[must_use]
    pub fn format_plural_messages(&self, count: u64) -> String {
        if let Some(LangPackEntry::Pluralized(entry)) = self.strings.get("lng_messages_count") {
            return entry.format(&self.plural_code, count);
        }
        builtin_messages_plural(&self.active_lang_code, &self.plural_code, count)
    }

    /// Formats a UTC date divider (`Today`, `Yesterday`, or localized month/day/year).
    #[must_use]
    pub fn format_date_divider(&self, msg_unix: i32, now_unix: i64) -> String {
        format_localized_date_divider(&self.active_lang_code, &self.strings, msg_unix, now_unix)
    }

    /// Formats a time-of-day string using `clock_format` and `active_lang_code`.
    #[must_use]
    pub fn format_time_of_day(&self, unix_secs: i64) -> String {
        format_localized_time(unix_secs, self.clock_format)
    }

    /// Formats the full calendar date and time of a deadline in the device time zone.
    #[must_use]
    pub fn format_local_date_time(&self, unix_ms: u64) -> String {
        let local = cranpose_services::utc_to_local_secs(unix_ms.div_ceil(1000) as i64);
        let (year, month, day) = civil_from_days(local.div_euclid(86_400));
        let clock = clock_label(local, self.clock_format, true);
        format!("{year:04}-{month:02}-{day:02} {clock}")
    }

    /// Formats a Unix deadline in the device time zone. Round up to the first permitted second.
    #[must_use]
    pub fn format_local_deadline(&self, unix_ms: u64) -> String {
        let local = cranpose_services::utc_to_local_secs(unix_ms.div_ceil(1000) as i64);
        clock_label(local, self.clock_format, true)
    }
}

/// Evaluates CLDR cardinal plural category for `count` under `plural_code`.
#[must_use]
pub fn cldr_plural_category(plural_code: &str, count: u64) -> PluralCategory {
    let base = primary_subtag(plural_code);
    let mod10 = count % 10;
    let mod100 = count % 100;
    match base {
        "ar" => match count {
            0 => PluralCategory::Zero,
            1 => PluralCategory::One,
            2 => PluralCategory::Two,
            _ if (3..=10).contains(&mod100) => PluralCategory::Few,
            _ if (11..=99).contains(&mod100) => PluralCategory::Many,
            _ => PluralCategory::Other,
        },
        "ru" | "uk" | "sr" | "hr" | "bs" | "be" => {
            if mod10 == 1 && mod100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        "pl" => {
            if count == 1 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        "cs" | "sk" => match count {
            1 => PluralCategory::One,
            2..=4 => PluralCategory::Few,
            _ => PluralCategory::Other,
        },
        "fr" | "pt" | "hi" | "fa" => {
            if count <= 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        "he" | "iw" => match count {
            1 => PluralCategory::One,
            2 => PluralCategory::Two,
            _ => PluralCategory::Other,
        },
        "zh" | "ja" | "ko" | "vi" | "th" | "id" | "tr" => PluralCategory::Other,
        _ => {
            if count == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

/// Returns whether a BCP-47 language code is right-to-left.
#[must_use]
pub fn is_rtl_language(lang_code: &str) -> bool {
    matches!(
        primary_subtag(lang_code),
        "ar" | "he" | "iw" | "fa" | "ur" | "ps" | "yi" | "sd" | "ckb" | "dv"
    )
}

/// Detects the base reading direction of `text` from its first strong Unicode directional character.
#[must_use]
pub fn detect_text_direction(text: &str) -> TextDirection {
    for ch in text.chars() {
        let cp = ch as u32;
        if is_strong_rtl(cp) {
            return TextDirection::Rtl;
        }
        if is_strong_ltr(ch, cp) {
            return TextDirection::Ltr;
        }
    }
    TextDirection::Ltr
}

/// Wraps `text` in Unicode directional isolate markers (`LRI`/`RLI` ... `PDI`) so embedded spans
/// such as filenames, handles, or numbers do not reorder surrounding bidirectional text.
#[must_use]
pub fn isolate_bidi_span(text: &str, direction: TextDirection) -> String {
    let open = match direction {
        TextDirection::Ltr => '\u{2066}',
        TextDirection::Rtl => '\u{2067}',
    };
    let mut out = String::with_capacity(text.len() + 6);
    out.push(open);
    out.push_str(text);
    out.push('\u{2069}');
    out
}

/// Sanitizes display text so unsupported Private Use Area glyphs, non-characters, and dangerous
/// BiDi override controls (`U+202A..=U+202E`) degrade cleanly to readable fallback output without
/// corrupting emojis, ZWJ sequences, variation selectors, or safe BiDi isolates.
#[must_use]
pub fn sanitize_display_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let cp = ch as u32;
        // Strip dangerous legacy BiDi override/embedding characters (RLO spoofing) and C0/C1 controls.
        if (0x202A..=0x202E).contains(&cp)
            || (cp < 0x20 && ch != '\n' && ch != '\r' && ch != '\t')
            || (0x7F..=0x9F).contains(&cp)
        {
            continue;
        }
        // Replace Private Use Area glyphs and Unicode non-characters with explicit replacement glyph.
        if (0xE000..=0xF8FF).contains(&cp)
            || (0xF0000..=0xFFFFD).contains(&cp)
            || (0x100000..=0x10FFFD).contains(&cp)
            || (0xFDD0..=0xFDEF).contains(&cp)
            || (cp & 0xFFFF) == 0xFFFE
            || (cp & 0xFFFF) == 0xFFFF
        {
            out.push('\u{FFFD}');
            continue;
        }
        out.push(ch);
    }
    out
}

/// Formats a UTC date divider (`Today`, `Yesterday`, or localized date) for `lang_code`.
#[must_use]
pub fn format_localized_date_divider(
    lang_code: &str,
    strings: &BTreeMap<String, LangPackEntry>,
    msg_unix: i32,
    now_unix: i64,
) -> String {
    let msg_day = i64::from(msg_unix).div_euclid(86_400);
    let today = now_unix.div_euclid(86_400);
    let base = primary_subtag(lang_code);

    if msg_day == today {
        if let Some(LangPackEntry::Plain(v)) = strings.get("lng_mediaview_today")
            && !v.is_empty()
        {
            return v.clone();
        }
        return builtin_today(base).to_owned();
    }
    if msg_day == today - 1 {
        if let Some(LangPackEntry::Plain(v)) = strings.get("lng_mediaview_yesterday")
            && !v.is_empty()
        {
            return v.clone();
        }
        return builtin_yesterday(base).to_owned();
    }

    let (year, month, day) = civil_from_days(msg_day);
    let (now_year, _, _) = civil_from_days(today);
    let month_idx = (month.saturating_sub(1) as usize) % 12;
    let month_name = localized_month(base, month_idx);

    match base {
        "zh" | "ja" => {
            if year == now_year {
                format!("{month}月{day}日")
            } else {
                format!("{year}年{month}月{day}日")
            }
        }
        "ko" => {
            if year == now_year {
                format!("{month}월 {day}일")
            } else {
                format!("{year}년 {month}월 {day}일")
            }
        }
        "en" => {
            if year == now_year {
                format!("{month_name} {day}")
            } else {
                format!("{month_name} {day}, {year}")
            }
        }
        _ => {
            if year == now_year {
                format!("{day} {month_name}")
            } else {
                format!("{day} {month_name} {year}")
            }
        }
    }
}

/// Formats a UTC time-of-day string according to `clock_format`.
#[must_use]
pub fn format_localized_time(unix_secs: i64, clock_format: ClockFormat) -> String {
    clock_label(unix_secs, clock_format, false)
}

fn clock_label(unix_secs: i64, clock_format: ClockFormat, seconds: bool) -> String {
    use std::fmt::Write;
    let sod = unix_secs.rem_euclid(86_400);
    let hour24 = (sod / 3_600) as u32;
    let minute = ((sod % 3_600) / 60) as u32;
    let mut label = String::with_capacity(11);
    match clock_format {
        ClockFormat::Hour24 => {
            let _ = write!(label, "{hour24:02}:{minute:02}");
        }
        ClockFormat::Hour12 => {
            let hour12 = match hour24 % 12 {
                0 => 12,
                h => h,
            };
            let _ = write!(label, "{hour12}:{minute:02}");
        }
    }
    if seconds {
        let _ = write!(label, ":{:02}", sod % 60);
    }
    if clock_format == ClockFormat::Hour12 {
        label.push_str(if hour24 < 12 { " AM" } else { " PM" });
    }
    label
}

/// Built-in starter language catalog available offline before `langpack.getLanguages` loads.
#[must_use]
pub fn builtin_languages() -> Vec<LangPackLanguageEntry> {
    const BUILTINS: [(&str, &str, &str, &str, bool); 12] = [
        ("en", "en", "English", "English", false),
        ("ru", "ru", "Russian", "Русский", false),
        ("uk", "uk", "Ukrainian", "Українська", false),
        ("sr", "sr", "Serbian", "Српски", false),
        ("de", "de", "German", "Deutsch", false),
        ("es", "es", "Spanish", "Español", false),
        ("fr", "fr", "French", "Français", false),
        ("ar", "ar", "Arabic", "العربية", true),
        ("he", "he", "Hebrew", "עברית", true),
        ("zh-hans", "zh", "Chinese (Simplified)", "简体中文", false),
        ("ja", "ja", "Japanese", "日本語", false),
        ("ko", "ko", "Korean", "한국어", false),
    ];
    BUILTINS
        .into_iter()
        .map(|(code, plural, name, native, rtl)| LangPackLanguageEntry {
            lang_code: code.to_owned(),
            base_lang_code: None,
            plural_code: plural.to_owned(),
            name: name.to_owned(),
            native_name: native.to_owned(),
            rtl,
            official: true,
            beta: false,
            strings_count: 0,
            translated_count: 0,
        })
        .collect()
}

pub(crate) fn load_localization_prefs() -> Result<Option<LocalizationState>, ClientError> {
    let Some(bytes) = blob_store().read(NAMESPACE, STORAGE_KEY)? else {
        return Ok(None);
    };
    decode_state(&bytes).map(Some)
}

pub(crate) fn save_localization_prefs(state: &LocalizationState) -> Result<(), ClientError> {
    let bytes = encode_state(state);
    blob_store().write(NAMESPACE, STORAGE_KEY, &bytes)?;
    blob_store().flush()?;
    Ok(())
}

fn primary_subtag(code: &str) -> &str {
    code.split(['-', '_']).next().unwrap_or("en")
}

fn substitute_count(template: &str, count: u64) -> String {
    let num = count.to_string();
    template
        .replace("{count}", &num)
        .replace("%d", &num)
        .replace("%1$d", &num)
}

fn builtin_messages_plural(lang_code: &str, plural_code: &str, count: u64) -> String {
    let cat = cldr_plural_category(plural_code, count);
    match primary_subtag(lang_code) {
        "ru" => match cat {
            PluralCategory::One => format!("{count} сообщение"),
            PluralCategory::Few => format!("{count} сообщения"),
            _ => format!("{count} сообщений"),
        },
        "uk" => match cat {
            PluralCategory::One => format!("{count} повідомлення"),
            PluralCategory::Few => format!("{count} повідомлення"),
            _ => format!("{count} повідомлень"),
        },
        "sr" => match cat {
            PluralCategory::One => format!("{count} порука"),
            PluralCategory::Few => format!("{count} поруке"),
            _ => format!("{count} порука"),
        },
        "de" => match cat {
            PluralCategory::One => format!("{count} Nachricht"),
            _ => format!("{count} Nachrichten"),
        },
        "es" => match cat {
            PluralCategory::One => format!("{count} mensaje"),
            _ => format!("{count} mensajes"),
        },
        "fr" => match cat {
            PluralCategory::One => format!("{count} message"),
            _ => format!("{count} messages"),
        },
        "ar" => match cat {
            PluralCategory::Zero => "لا توجد رسائل".to_owned(),
            PluralCategory::One => "رسالة واحدة".to_owned(),
            PluralCategory::Two => "رسالتان".to_owned(),
            PluralCategory::Few => format!("{count} رسائل"),
            _ => format!("{count} رسالة"),
        },
        "he" => match cat {
            PluralCategory::One => "הודעה אחת".to_owned(),
            PluralCategory::Two => "שתי הודעות".to_owned(),
            _ => format!("{count} הודעות"),
        },
        "zh" => format!("{count} 条消息"),
        "ja" => format!("{count} 件のメッセージ"),
        "ko" => format!("메시지 {count}개"),
        _ => match cat {
            PluralCategory::One => format!("{count} message"),
            _ => format!("{count} messages"),
        },
    }
}

fn builtin_today(base: &str) -> &'static str {
    match base {
        "ru" => "Сегодня",
        "uk" => "Сьогодні",
        "sr" => "Данас",
        "de" => "Heute",
        "es" => "Hoy",
        "fr" => "Aujourd'hui",
        "ar" => "اليوم",
        "he" => "היום",
        "zh" => "今天",
        "ja" => "今日",
        "ko" => "오늘",
        _ => "Today",
    }
}

fn builtin_yesterday(base: &str) -> &'static str {
    match base {
        "ru" => "Вчера",
        "uk" => "Вчора",
        "sr" => "Јуче",
        "de" => "Gestern",
        "es" => "Ayer",
        "fr" => "Hier",
        "ar" => "أمس",
        "he" => "אתמול",
        "zh" => "昨天",
        "ja" => "昨日",
        "ko" => "어제",
        _ => "Yesterday",
    }
}

fn localized_month(base: &str, idx: usize) -> &'static str {
    const EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const RU: [&str; 12] = [
        "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    const DE: [&str; 12] = [
        "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ];
    const ES: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
    ];
    const FR: [&str; 12] = [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ];
    const AR: [&str; 12] = [
        "يناير",
        "فبراير",
        "مارس",
        "أبريل",
        "مايو",
        "يونيو",
        "يوليو",
        "أغسطس",
        "سبتمبر",
        "أكتوبر",
        "نوفمبر",
        "ديسمبر",
    ];
    const HE: [&str; 12] = [
        "בינו׳",
        "בפבר׳",
        "במרץ",
        "באפר׳",
        "במאי",
        "ביוני",
        "ביולי",
        "באוג׳",
        "בספט׳",
        "באוק׳",
        "בנוב׳",
        "בדצמ׳",
    ];
    let table = match base {
        "ru" | "uk" | "sr" => &RU,
        "de" => &DE,
        "es" => &ES,
        "fr" => &FR,
        "ar" => &AR,
        "he" | "iw" => &HE,
        _ => &EN,
    };
    table[idx % 12]
}

fn is_strong_rtl(cp: u32) -> bool {
    (0x0590..=0x08FF).contains(&cp)
        || (0xFB1D..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
        || (0x10800..=0x10FFF).contains(&cp)
        || (0x1E800..=0x1EFFF).contains(&cp)
}

fn is_strong_ltr(ch: char, cp: u32) -> bool {
    ch.is_ascii_alphabetic()
        || (0x00C0..=0x02AF).contains(&cp)
        || (0x0370..=0x052F).contains(&cp)
        || (0x0900..=0x1FFF).contains(&cp)
        || (0x3040..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

fn encode_state(state: &LocalizationState) -> Vec<u8> {
    let mut out = Vec::with_capacity(128 + state.strings.len() * 32);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    write_str(&mut out, &state.active_lang_code);
    write_str(&mut out, &state.plural_code);
    write_str(&mut out, &state.active_native_name);
    let mut flags = 0_u8;
    if state.rtl {
        flags |= 1 << 0;
    }
    out.push(flags);
    out.push(state.clock_format.to_u8());
    out.extend_from_slice(&state.lang_pack_version.to_le_bytes());

    let count = u32::try_from(state.strings.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for (k, v) in &state.strings {
        write_str(&mut out, k);
        match v {
            LangPackEntry::Plain(s) => {
                out.push(0);
                write_str(&mut out, s);
            }
            LangPackEntry::Pluralized(p) => {
                out.push(1);
                write_opt_str(&mut out, p.zero.as_deref());
                write_opt_str(&mut out, p.one.as_deref());
                write_opt_str(&mut out, p.two.as_deref());
                write_opt_str(&mut out, p.few.as_deref());
                write_opt_str(&mut out, p.many.as_deref());
                write_str(&mut out, &p.other);
            }
        }
    }
    out
}

fn decode_state(bytes: &[u8]) -> Result<LocalizationState, ClientError> {
    if bytes.len() < 12 || &bytes[0..4] != MAGIC || bytes[4] != VERSION {
        return Err(ClientError::InvalidState("invalid localization header"));
    }
    let mut pos = 5;
    let active_lang_code = read_str(bytes, &mut pos)?;
    let plural_code = read_str(bytes, &mut pos)?;
    let active_native_name = read_str(bytes, &mut pos)?;
    let flags = read_u8(bytes, &mut pos)?;
    let rtl = (flags & (1 << 0)) != 0;
    let clock_format = ClockFormat::from_u8(read_u8(bytes, &mut pos)?).unwrap_or_default();
    let lang_pack_version = read_i32(bytes, &mut pos)?;
    let count = read_u32(bytes, &mut pos)? as usize;
    let mut strings = BTreeMap::new();
    for _ in 0..count {
        let key = read_str(bytes, &mut pos)?;
        let entry = match read_u8(bytes, &mut pos)? {
            0 => LangPackEntry::Plain(read_str(bytes, &mut pos)?),
            1 => LangPackEntry::Pluralized(PluralizedString {
                zero: read_opt_str(bytes, &mut pos)?,
                one: read_opt_str(bytes, &mut pos)?,
                two: read_opt_str(bytes, &mut pos)?,
                few: read_opt_str(bytes, &mut pos)?,
                many: read_opt_str(bytes, &mut pos)?,
                other: read_str(bytes, &mut pos)?,
            }),
            _ => return Err(ClientError::InvalidState("invalid langpack entry tag")),
        };
        strings.insert(key, entry);
    }
    Ok(LocalizationState {
        active_lang_code,
        plural_code,
        active_native_name,
        rtl,
        clock_format,
        lang_pack_version,
        strings,
        ..LocalizationState::default()
    })
}

fn write_str(out: &mut Vec<u8>, text: &str) {
    let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Result<String, ClientError> {
    let len = read_u32(bytes, pos)? as usize;
    let end = pos
        .checked_add(len)
        .ok_or(ClientError::InvalidState("localization string overflow"))?;
    let slice = bytes
        .get(*pos..end)
        .ok_or(ClientError::InvalidState("truncated localization string"))?;
    *pos = end;
    let text = std::str::from_utf8(slice)
        .map_err(|_| ClientError::InvalidState("invalid utf-8 in localization"))?;
    Ok(text.to_owned())
}

fn write_opt_str(out: &mut Vec<u8>, text: Option<&str>) {
    match text {
        Some(value) => {
            out.push(1);
            write_str(out, value);
        }
        None => out.push(0),
    }
}

fn read_opt_str(bytes: &[u8], pos: &mut usize) -> Result<Option<String>, ClientError> {
    match read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => read_str(bytes, pos).map(Some),
        _ => Err(ClientError::InvalidState("invalid localization opt tag")),
    }
}

fn read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, ClientError> {
    let val = *bytes
        .get(*pos)
        .ok_or(ClientError::InvalidState("truncated localization u8"))?;
    *pos += 1;
    Ok(val)
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, ClientError> {
    let end = *pos + 4;
    let slice = bytes
        .get(*pos..end)
        .ok_or(ClientError::InvalidState("truncated localization u32"))?;
    *pos = end;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32(bytes: &[u8], pos: &mut usize) -> Result<i32, ClientError> {
    read_u32(bytes, pos).map(u32::cast_signed)
}

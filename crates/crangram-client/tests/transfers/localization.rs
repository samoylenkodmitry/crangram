//! Public client integration tests for Telegram LangPack switching, incremental updates,
//! CLDR plural rules, locale-aware dates, bidirectional helpers, and glyph fallback (`X01`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, ClockFormat, PluralCategory, TelegramClient, TextDirection,
    cldr_plural_category, detect_text_direction, is_rtl_language, isolate_bidi_span,
    sanitize_display_text,
};
use crangram_tl::api::{enums, functions, types};
use crangram_tl::wire::{TlDeserialize, TlReader, TlSerialize, TlWriter};

use super::support::{Reply, SignedIn};

fn serialize_boxed<T: TlSerialize>(value: &T) -> Vec<u8> {
    let mut w = TlWriter::new();
    value.serialize_boxed(&mut w);
    w.into_bytes()
}

fn serialize_vector<T: TlSerialize>(items: &[T]) -> Vec<u8> {
    let mut w = TlWriter::new();
    w.write_vector(items);
    w.into_bytes()
}

#[test]
fn langpack_rpc_switching_incremental_diff_and_persistence() {
    let diff_versions = Arc::new(Mutex::new(Vec::<i32>::new()));
    let diff_log = Arc::clone(&diff_versions);

    let mut s = SignedIn::new(move |query| {
        let mut r = TlReader::new(query);
        let ctor = r.read_u32().unwrap_or(0);
        if ctor == functions::langpack::GetLanguages::CONSTRUCTOR_ID {
            let langs = vec![
                types::LangPackLanguage {
                    official: true,
                    rtl: false,
                    beta: false,
                    name: "English".into(),
                    native_name: "English".into(),
                    lang_code: "en".into(),
                    base_lang_code: None,
                    plural_code: "en".into(),
                    strings_count: 5000,
                    translated_count: 5000,
                    translations_url: "https://translations.telegram.org/en".into(),
                },
                types::LangPackLanguage {
                    official: true,
                    rtl: true,
                    beta: false,
                    name: "Arabic".into(),
                    native_name: "العربية".into(),
                    lang_code: "ar".into(),
                    base_lang_code: None,
                    plural_code: "ar".into(),
                    strings_count: 5000,
                    translated_count: 4950,
                    translations_url: "https://translations.telegram.org/ar".into(),
                },
            ];
            return Reply::Result(serialize_vector(&langs));
        }
        if ctor == functions::langpack::GetLangPack::CONSTRUCTOR_ID {
            let diff = types::LangPackDifference {
                lang_code: "ar".into(),
                from_version: 0,
                version: 12,
                strings: vec![
                    enums::LangPackString::LangPackString(types::LangPackString {
                        key: "lng_mediaview_today".into(),
                        value: "اليوم (محدث)".into(),
                    }),
                    enums::LangPackString::Pluralized(Box::new(types::LangPackStringPluralized {
                        key: "lng_messages_count".into(),
                        zero_value: Some("لا رسائل".into()),
                        one_value: Some("رسالة {count}".into()),
                        two_value: Some("رسالتان ({count})".into()),
                        few_value: Some("{count} رسائل".into()),
                        many_value: Some("{count} رسالة".into()),
                        other_value: "{count} رسائل".into(),
                    })),
                ],
            };
            return Reply::Result(serialize_boxed(&diff));
        }
        if ctor == functions::langpack::GetDifference::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::langpack::GetDifference::deserialize_boxed(&mut r)
                .expect("decode GetDifference");
            diff_log.lock().expect("lock diff").push(req.from_version);
            let diff = types::LangPackDifference {
                lang_code: "ar".into(),
                from_version: req.from_version,
                version: 13,
                strings: vec![
                    enums::LangPackString::Deleted(types::LangPackStringDeleted {
                        key: "lng_mediaview_today".into(),
                    }),
                    enums::LangPackString::LangPackString(types::LangPackString {
                        key: "lng_settings_language".into(),
                        value: "اللغة".into(),
                    }),
                ],
            };
            return Reply::Result(serialize_boxed(&diff));
        }
        Reply::Silence
    });

    // 1. Load available languages via langpack.getLanguages.
    s.client.dispatch(ClientCommand::LoadLanguages);
    s.client.tick();
    assert!(s.tick_until(|c| !c.snapshot_ref().localization.loading_languages));
    assert_eq!(
        s.client.snapshot().localization.available_languages.len(),
        2
    );

    // 2. Switch to Arabic (RTL) -> triggers langpack.getLangPack and populates strings.
    s.client.dispatch(ClientCommand::SelectLanguage {
        lang_code: "ar".into(),
    });
    assert!(s.tick_until(|c| c.snapshot_ref().localization.lang_pack_version == 12));
    let loc = s.client.snapshot().localization;
    assert_eq!(loc.active_lang_code, "ar");
    assert!(loc.rtl);
    assert_eq!(loc.format_plural_messages(0), "لا رسائل");
    assert_eq!(loc.format_plural_messages(2), "رسالتان (2)");
    assert_eq!(loc.format_plural_messages(5), "5 رسائل");
    assert_eq!(loc.format_plural_messages(15), "15 رسالة");
    assert_eq!(
        loc.format_date_divider(1_735_000_000, 1_735_000_100),
        "اليوم (محدث)"
    );

    // 3. Incremental refresh sends from_version = 12, removes deleted key, inserts new key.
    s.client.dispatch(ClientCommand::RefreshLangPack);
    assert!(s.tick_until(|c| c.snapshot_ref().localization.lang_pack_version == 13));
    assert_eq!(*diff_versions.lock().expect("lock diff"), vec![12]);
    let loc = s.client.snapshot().localization;
    assert_eq!(
        loc.resolve_text("lng_settings_language", "Language"),
        "اللغة"
    );
    // Deleted key falls back to built-in Arabic "Today".
    assert_eq!(
        loc.format_date_divider(1_735_000_000, 1_735_000_100),
        "اليوم"
    );

    // 4. Switch clock format to 12h and verify persistence across restart.
    s.client
        .dispatch(ClientCommand::SetClockFormat(ClockFormat::Hour12));
    s.client.tick();
    let restored = TelegramClient::new().snapshot().localization;
    assert_eq!(restored.active_lang_code, "ar");
    assert!(restored.rtl);
    assert_eq!(restored.clock_format, ClockFormat::Hour12);
    assert_eq!(restored.lang_pack_version, 13);
    assert_eq!(
        restored.resolve_text("lng_settings_language", "Language"),
        "اللغة"
    );
    assert_eq!(restored.format_time_of_day(14 * 3_600 + 5 * 60), "2:05 PM");
}

#[test]
fn cldr_plurals_locale_dates_bidi_and_glyph_fallback() {
    // Slavic plural rules (ru): 1 -> One, 2..4 -> Few, 5/11/12/20 -> Many, 21 -> One, 22 -> Few.
    assert_eq!(cldr_plural_category("ru", 1), PluralCategory::One);
    assert_eq!(cldr_plural_category("ru", 2), PluralCategory::Few);
    assert_eq!(cldr_plural_category("ru", 4), PluralCategory::Few);
    assert_eq!(cldr_plural_category("ru", 5), PluralCategory::Many);
    assert_eq!(cldr_plural_category("ru", 11), PluralCategory::Many);
    assert_eq!(cldr_plural_category("ru", 12), PluralCategory::Many);
    assert_eq!(cldr_plural_category("ru", 21), PluralCategory::One);
    assert_eq!(cldr_plural_category("ru", 22), PluralCategory::Few);

    // Arabic plural rules: 0 Zero, 1 One, 2 Two, 3..10 Few, 11..99 Many, 100 Other.
    assert_eq!(cldr_plural_category("ar", 0), PluralCategory::Zero);
    assert_eq!(cldr_plural_category("ar", 1), PluralCategory::One);
    assert_eq!(cldr_plural_category("ar", 2), PluralCategory::Two);
    assert_eq!(cldr_plural_category("ar", 7), PluralCategory::Few);
    assert_eq!(cldr_plural_category("ar", 42), PluralCategory::Many);
    assert_eq!(cldr_plural_category("ar", 100), PluralCategory::Other);

    // RTL language & script detection + BiDi isolation.
    assert!(is_rtl_language("ar"));
    assert!(is_rtl_language("he-IL"));
    assert!(!is_rtl_language("ru"));
    assert_eq!(detect_text_direction("مرحبا world"), TextDirection::Rtl);
    assert_eq!(detect_text_direction("123 שלום"), TextDirection::Rtl);
    assert_eq!(detect_text_direction("Hello مرحبا"), TextDirection::Ltr);
    let isolated = isolate_bidi_span("@notmyname2", TextDirection::Ltr);
    assert!(isolated.starts_with('\u{2066}') && isolated.ends_with('\u{2069}'));

    // Unsupported-glyph fallback: strips RLO spoofing & C0 controls, replaces PUA with U+FFFD,
    // preserves normal Unicode, Arabic, CJK, and emojis.
    let nasty = "Hi \u{202E}gpj.exe\u{0007} \u{E001} 🚀 مرحبا 你好";
    let clean = sanitize_display_text(nasty);
    assert!(!clean.contains('\u{202E}'));
    assert!(!clean.contains('\u{0007}'));
    assert!(clean.contains('\u{FFFD}'));
    assert!(clean.contains("🚀"));
    assert!(clean.contains("مرحبا"));
    assert!(clean.contains("你好"));
}

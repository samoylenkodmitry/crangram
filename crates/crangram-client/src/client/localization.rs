// Telegram LangPack RPCs, incremental updates, and persisted language switching (X01).

use crangram_tl::{
    api::{enums, functions, types},
    wire::{TlDeserialize, TlReader},
};

use super::{PendingRpc, TelegramClient};
use crate::{
    localization::{
        ClockFormat, DEFAULT_LANG_PACK, LangPackEntry, LangPackLanguageEntry, PluralizedString,
        is_rtl_language, save_localization_prefs,
    },
    model::DirtySlices,
};

pub(super) fn load_languages(c: &mut TelegramClient) {
    c.localization.loading_languages = true;
    c.localization.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::langpack::GetLanguages {
        lang_pack: DEFAULT_LANG_PACK.to_owned(),
    };
    c.send_rpc_tracked(&req, PendingRpc::GetLangPackLanguages);
}

pub(super) fn select_language(c: &mut TelegramClient, lang_code: String) {
    let normalized = lang_code.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return;
    }
    let meta = c
        .localization
        .available_languages
        .iter()
        .find(|entry| entry.lang_code.eq_ignore_ascii_case(&normalized))
        .cloned();
    let (plural_code, native_name, rtl) = match meta {
        Some(entry) => (entry.plural_code, entry.native_name, entry.rtl),
        None => (
            normalized.clone(),
            normalized.to_uppercase(),
            is_rtl_language(&normalized),
        ),
    };
    let changed = !c
        .localization
        .active_lang_code
        .eq_ignore_ascii_case(&normalized);
    c.localization.active_lang_code.clone_from(&normalized);
    c.localization.plural_code = plural_code;
    c.localization.active_native_name = native_name;
    c.localization.rtl = rtl;
    if changed {
        c.localization.lang_pack_version = 0;
        c.localization.strings.clear();
    }
    c.localization.loading_pack_code = Some(normalized.clone());
    c.localization.error = None;
    c.localization.status_message = Some(format!(
        "Switched language to {}",
        c.localization.active_native_name
    ));
    persist(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);

    let req = functions::langpack::GetLangPack {
        lang_pack: DEFAULT_LANG_PACK.to_owned(),
        lang_code: normalized.clone(),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetLangPack {
            lang_code: normalized,
        },
    );
}

pub(super) fn refresh_lang_pack(c: &mut TelegramClient) {
    let lang_code = c.localization.active_lang_code.clone();
    c.localization.loading_pack_code = Some(lang_code.clone());
    c.localization.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);

    if c.localization.lang_pack_version > 0 {
        let req = functions::langpack::GetDifference {
            lang_pack: DEFAULT_LANG_PACK.to_owned(),
            lang_code: lang_code.clone(),
            from_version: c.localization.lang_pack_version,
        };
        c.send_rpc_tracked(&req, PendingRpc::GetLangPackDifference { lang_code });
    } else {
        let req = functions::langpack::GetLangPack {
            lang_pack: DEFAULT_LANG_PACK.to_owned(),
            lang_code: lang_code.clone(),
        };
        c.send_rpc_tracked(&req, PendingRpc::GetLangPack { lang_code });
    }
}

pub(super) fn set_clock_format(c: &mut TelegramClient, format: ClockFormat) {
    c.localization.clock_format = format;
    c.localization.error = None;
    c.localization.status_message = Some(match format {
        ClockFormat::Hour24 => "Clock format set to 24-hour".into(),
        ClockFormat::Hour12 => "Clock format set to 12-hour".into(),
    });
    persist(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_languages_loaded(c: &mut TelegramClient, body: &[u8]) {
    c.localization.loading_languages = false;
    let mut r = TlReader::new(body);
    match r.read_vector::<types::LangPackLanguage>() {
        Ok(list) => {
            if !list.is_empty() {
                c.localization.available_languages = list
                    .into_iter()
                    .map(|lang| LangPackLanguageEntry {
                        lang_code: lang.lang_code,
                        base_lang_code: lang.base_lang_code,
                        plural_code: lang.plural_code,
                        name: lang.name,
                        native_name: lang.native_name,
                        rtl: lang.rtl,
                        official: lang.official,
                        beta: lang.beta,
                        strings_count: lang.strings_count,
                        translated_count: lang.translated_count,
                    })
                    .collect();
                if let Some(active) = c
                    .localization
                    .available_languages
                    .iter()
                    .find(|l| {
                        l.lang_code
                            .eq_ignore_ascii_case(&c.localization.active_lang_code)
                    })
                    .cloned()
                {
                    c.localization.plural_code = active.plural_code;
                    c.localization.active_native_name = active.native_name;
                    c.localization.rtl = active.rtl;
                    persist(c);
                }
            }
            c.localization.status_message = Some(format!(
                "Loaded {} Telegram languages",
                c.localization.available_languages.len()
            ));
        }
        Err(err) => {
            c.localization.error = Some(format!("Failed to decode languages: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_lang_pack_loaded(c: &mut TelegramClient, lang_code: &str, body: &[u8]) {
    if c.localization.loading_pack_code.as_deref() == Some(lang_code) {
        c.localization.loading_pack_code = None;
    }
    if !c
        .localization
        .active_lang_code
        .eq_ignore_ascii_case(lang_code)
    {
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let mut r = TlReader::new(body);
    match types::LangPackDifference::deserialize_boxed(&mut r) {
        Ok(diff) => {
            apply_difference(c, &diff);
            c.localization.status_message = Some(format!(
                "Synced {} strings (v{})",
                c.localization.strings.len(),
                c.localization.lang_pack_version
            ));
            persist(c);
        }
        Err(err) => {
            c.localization.error = Some(format!("Failed to decode language pack: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_lang_pack_update(c: &mut TelegramClient, upd: &types::UpdateLangPack) {
    if !c
        .localization
        .active_lang_code
        .eq_ignore_ascii_case(&upd.difference.lang_code)
    {
        return;
    }
    apply_difference(c, &upd.difference);
    persist(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_lang_pack_too_long(c: &mut TelegramClient, upd: &types::UpdateLangPackTooLong) {
    if !c
        .localization
        .active_lang_code
        .eq_ignore_ascii_case(&upd.lang_code)
    {
        return;
    }
    c.localization.lang_pack_version = 0;
    refresh_lang_pack(c);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, message: &str) {
    c.localization.loading_languages = false;
    c.localization.loading_pack_code = None;
    c.localization.error = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn clear_on_disconnect(c: &mut TelegramClient) {
    if c.localization.loading_languages || c.localization.loading_pack_code.is_some() {
        c.localization.loading_languages = false;
        c.localization.loading_pack_code = None;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

fn apply_difference(c: &mut TelegramClient, diff: &types::LangPackDifference) {
    c.localization.lang_pack_version = diff.version;
    for item in &diff.strings {
        match item {
            enums::LangPackString::LangPackString(s) => {
                c.localization
                    .strings
                    .insert(s.key.clone(), LangPackEntry::Plain(s.value.clone()));
            }
            enums::LangPackString::Pluralized(p) => {
                c.localization.strings.insert(
                    p.key.clone(),
                    LangPackEntry::Pluralized(PluralizedString {
                        zero: p.zero_value.clone(),
                        one: p.one_value.clone(),
                        two: p.two_value.clone(),
                        few: p.few_value.clone(),
                        many: p.many_value.clone(),
                        other: p.other_value.clone(),
                    }),
                );
            }
            enums::LangPackString::Deleted(d) => {
                c.localization.strings.remove(&d.key);
            }
        }
    }
}

fn persist(c: &TelegramClient) {
    if let Err(err) = save_localization_prefs(&c.localization) {
        log::warn!("failed to persist localization prefs: {err}");
    }
}

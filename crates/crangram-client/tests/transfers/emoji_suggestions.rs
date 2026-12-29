//! Offline integration tests for extended emoji and sticker suggestions by keyword,
//! language, and category (`B08`).

use std::sync::{Arc, Mutex};

use crangram_client::{ClientCommand, EmojiSuggestionCategoryKind};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{
            GetEmojiGroups, GetEmojiKeywords, GetEmojiKeywordsDifference,
            GetEmojiKeywordsLanguages, GetEmojiStickerGroups, GetStickers,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_sticker_doc(id: i64, emoji: &str) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 10,
        file_reference: vec![1, 2, 3],
        date: 1_770_000_000,
        mime_type: "image/webp".into(),
        size: 1024,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![enums::DocumentAttribute::Sticker(
            types::DocumentAttributeSticker {
                mask: false,
                alt: emoji.into(),
                stickerset: enums::InputStickerSet::Empty(types::InputStickerSetEmpty),
                mask_coords: None,
            },
        )],
    }))
}

#[test]
fn emoji_keyword_search_language_switching_and_incremental_diff_work() {
    let seen_emoticons = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_emoticons_c = Arc::clone(&seen_emoticons);

    let mut s = SignedIn::new(move |query| {
        if GetEmojiKeywordsLanguages::from_bytes(query).is_ok() {
            let langs = vec![
                types::EmojiLanguage {
                    lang_code: "en".into(),
                },
                types::EmojiLanguage {
                    lang_code: "ru".into(),
                },
            ];
            return Reply::Result(langs.to_bytes());
        }
        if let Ok(req) = GetEmojiKeywords::from_bytes(query) {
            let diff = match req.lang_code.as_str() {
                "ru" => types::EmojiKeywordsDifference {
                    lang_code: "ru".into(),
                    from_version: 0,
                    version: 7,
                    keywords: vec![enums::EmojiKeyword::EmojiKeyword(types::EmojiKeyword {
                        keyword: "огонь".into(),
                        emoticons: vec!["🔥".into(), "🧨".into()],
                    })],
                },
                _ => types::EmojiKeywordsDifference {
                    lang_code: "en".into(),
                    from_version: 0,
                    version: 3,
                    keywords: vec![
                        enums::EmojiKeyword::EmojiKeyword(types::EmojiKeyword {
                            keyword: "celebrate".into(),
                            emoticons: vec!["🥳".into(), "🎉".into()],
                        }),
                        enums::EmojiKeyword::EmojiKeyword(types::EmojiKeyword {
                            keyword: "crab".into(),
                            emoticons: vec!["🦀".into()],
                        }),
                    ],
                },
            };
            return Reply::Result(diff.to_bytes());
        }
        if let Ok(req) = GetEmojiKeywordsDifference::from_bytes(query) {
            assert_eq!(req.lang_code, "en");
            assert_eq!(req.from_version, 3);
            let diff = types::EmojiKeywordsDifference {
                lang_code: "en".into(),
                from_version: 3,
                version: 4,
                keywords: vec![
                    enums::EmojiKeyword::Deleted(types::EmojiKeywordDeleted {
                        keyword: "celebrate".into(),
                        emoticons: vec!["🎉".into()],
                    }),
                    enums::EmojiKeyword::EmojiKeyword(types::EmojiKeyword {
                        keyword: "celebrate".into(),
                        emoticons: vec!["🍾".into()],
                    }),
                ],
            };
            return Reply::Result(diff.to_bytes());
        }
        if GetEmojiGroups::from_bytes(query).is_ok() {
            let groups = enums::messages::EmojiGroups::EmojiGroups(types::messages::EmojiGroups {
                hash: 101,
                groups: vec![
                    enums::EmojiGroup::Greeting(types::EmojiGroupGreeting {
                        title: "Greetings".into(),
                        icon_emoji_id: 1,
                        emoticons: vec!["👋".into(), "🙌".into()],
                    }),
                    enums::EmojiGroup::Premium(types::EmojiGroupPremium {
                        title: "Premium Only".into(),
                        icon_emoji_id: 2,
                    }),
                ],
            });
            return Reply::Result(groups.to_bytes());
        }
        if GetEmojiStickerGroups::from_bytes(query).is_ok() {
            let groups = enums::messages::EmojiGroups::EmojiGroups(types::messages::EmojiGroups {
                hash: 202,
                groups: vec![enums::EmojiGroup::EmojiGroup(types::EmojiGroup {
                    title: "Animals".into(),
                    icon_emoji_id: 3,
                    emoticons: vec!["🐱".into(), "🦊".into()],
                })],
            });
            return Reply::Result(groups.to_bytes());
        }
        if let Ok(req) = GetStickers::from_bytes(query) {
            lock(&seen_emoticons_c).push(req.emoticon.clone());
            let found = enums::messages::Stickers::Stickers(types::messages::Stickers {
                hash: 99,
                stickers: vec![sample_sticker_doc(5501, &req.emoticon)],
            });
            return Reply::Result(found.to_bytes());
        }
        Reply::Silence
    });

    // 1. Load catalog -> languages, free emoji & sticker groups (Premium filtered out), and English dictionary.
    s.client
        .dispatch(ClientCommand::LoadEmojiSuggestionsCatalog {
            lang_codes: vec!["en".into(), "ru".into()],
        });
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().emoji_suggestions;
        st.dictionary_version == 3
            && st.available_languages.len() == 2
            && st.emoji_categories.len() == 1
            && st.sticker_categories.len() == 1
    }));
    let snap = s.client.snapshot();
    assert_eq!(
        snap.emoji_suggestions.emoji_categories[0].title,
        "Greetings"
    );
    assert!(snap.emoji_suggestions.emoji_categories[0].is_greeting);
    assert_eq!(
        snap.emoji_suggestions.sticker_categories[0].title,
        "Animals"
    );

    // 2. Search by English keyword -> matches server dictionary and fetches matching stickers.
    s.client.dispatch(ClientCommand::SearchEmojiAndStickers {
        query: "celeb".into(),
    });
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().emoji_suggestions;
        !st.loading_stickers && st.suggested_stickers.len() == 1
    }));
    let snap = s.client.snapshot();
    assert_eq!(snap.emoji_suggestions.suggested_emojis, vec!["🥳", "🎉"]);
    assert_eq!(snap.emoji_suggestions.suggested_stickers[0].doc_id, 5501);

    // 3. Switch language to Russian and search Cyrillic keyword.
    s.client
        .dispatch(ClientCommand::SelectEmojiSuggestionLanguage {
            lang_code: "ru".into(),
        });
    assert!(s.tick_until(|c| c.snapshot_ref().emoji_suggestions.dictionary_version == 7));
    s.client.dispatch(ClientCommand::SearchEmojiAndStickers {
        query: "огон".into(),
    });
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().emoji_suggestions;
        st.suggested_emojis == vec!["🔥", "🧨"]
            && st.active_sticker_emoticon.as_deref() == Some("🔥")
            && !st.loading_stickers
    }));

    // 4. Switch back to English -> uses GetEmojiKeywordsDifference (from_version=3 -> 4) deleting 🎉 and adding 🍾.
    s.client.dispatch(ClientCommand::SearchEmojiAndStickers {
        query: "celebrate".into(),
    });
    s.client
        .dispatch(ClientCommand::SelectEmojiSuggestionLanguage {
            lang_code: "en".into(),
        });
    assert!(s.tick_until(|c| c.snapshot_ref().emoji_suggestions.dictionary_version == 4));
    assert_eq!(
        s.client.snapshot().emoji_suggestions.suggested_emojis,
        vec!["🥳", "🍾"]
    );
    assert!(lock(&seen_emoticons).contains(&"🔥".to_owned()));
}

#[test]
fn emoji_category_selection_fetches_matching_stickers_and_clears_cleanly() {
    let mut s = SignedIn::new(move |query| {
        if GetEmojiKeywordsLanguages::from_bytes(query).is_ok() {
            return Reply::Result(
                vec![types::EmojiLanguage {
                    lang_code: "en".into(),
                }]
                .to_bytes(),
            );
        }
        if GetEmojiKeywords::from_bytes(query).is_ok() {
            let diff = types::EmojiKeywordsDifference {
                lang_code: "en".into(),
                from_version: 0,
                version: 1,
                keywords: Vec::new(),
            };
            return Reply::Result(diff.to_bytes());
        }
        if GetEmojiGroups::from_bytes(query).is_ok() {
            let groups = enums::messages::EmojiGroups::EmojiGroups(types::messages::EmojiGroups {
                hash: 1,
                groups: vec![enums::EmojiGroup::EmojiGroup(types::EmojiGroup {
                    title: "Love".into(),
                    icon_emoji_id: 10,
                    emoticons: vec!["❤️".into(), "🥰".into()],
                })],
            });
            return Reply::Result(groups.to_bytes());
        }
        if GetEmojiStickerGroups::from_bytes(query).is_ok() {
            let groups = enums::messages::EmojiGroups::EmojiGroups(types::messages::EmojiGroups {
                hash: 2,
                groups: vec![enums::EmojiGroup::EmojiGroup(types::EmojiGroup {
                    title: "Cats".into(),
                    icon_emoji_id: 20,
                    emoticons: vec!["🐱".into(), "😺".into()],
                })],
            });
            return Reply::Result(groups.to_bytes());
        }
        if let Ok(req) = GetStickers::from_bytes(query) {
            let found = enums::messages::Stickers::Stickers(types::messages::Stickers {
                hash: 5,
                stickers: vec![
                    sample_sticker_doc(7701, &req.emoticon),
                    sample_sticker_doc(7702, &req.emoticon),
                ],
            });
            return Reply::Result(found.to_bytes());
        }
        Reply::Silence
    });

    s.client
        .dispatch(ClientCommand::LoadEmojiSuggestionsCatalog {
            lang_codes: vec!["en".into()],
        });
    assert!(s.tick_until(|c| {
        !c.snapshot_ref()
            .emoji_suggestions
            .sticker_categories
            .is_empty()
    }));

    s.client.dispatch(ClientCommand::SelectEmojiCategory {
        kind: EmojiSuggestionCategoryKind::Stickers,
        title: "Cats".into(),
    });
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().emoji_suggestions;
        !st.loading_stickers && st.suggested_stickers.len() == 2
    }));
    let snap = s.client.snapshot();
    assert_eq!(snap.emoji_suggestions.suggested_emojis, vec!["🐱", "😺"]);
    assert_eq!(snap.emoji_suggestions.suggested_stickers[0].doc_id, 7701);

    s.client
        .dispatch(ClientCommand::ClearEmojiSuggestionsFilter);
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().emoji_suggestions;
        st.selected_category.is_none()
            && st.suggested_emojis.is_empty()
            && st.suggested_stickers.is_empty()
    }));
}

//! Headless UI tests for extended emoji and sticker suggestions by keyword,
//! language, and category (`B08`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ClientCommand, EmojiCategoryGroup, EmojiSuggestionCategoryKind, EmojiSuggestionsState,
    StickerItem,
};
use support::{CHAT, conversation, render};

#[test]
fn emoji_suggestions_search_language_category_and_sticker_send_dispatch_commands() {
    let mut snap = conversation();
    snap.emoji_suggestions = EmojiSuggestionsState {
        available_languages: vec!["en".into(), "ru".into()],
        active_language: "en".into(),
        dictionary_version: 3,
        query: "crab".into(),
        selected_category: None,
        emoji_categories: vec![EmojiCategoryGroup {
            title: "Greetings".into(),
            icon_emoji_id: 1,
            emoticons: vec!["👋".into(), "🙌".into()],
            is_greeting: true,
        }],
        sticker_categories: vec![EmojiCategoryGroup {
            title: "Animals".into(),
            icon_emoji_id: 2,
            emoticons: vec!["🦀".into(), "🐱".into()],
            is_greeting: false,
        }],
        suggested_emojis: vec!["🦀".into(), "🔥".into()],
        suggested_stickers: vec![StickerItem {
            doc_id: 8801,
            access_hash: 88,
            file_reference: vec![5, 6],
            emoji: "🦀".into(),
            mime_type: "image/webp".into(),
            thumb_bytes: None,
        }],
        active_sticker_emoticon: Some("🦀".into()),
        loading_catalog: false,
        loading_keywords: false,
        loading_stickers: false,
        error: None,
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Open expression picker -> triggers emoji suggestion controls inside Emoji tab.
    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("emoji-suggestions-controls")
        .assert_exists();

    // Search by keyword.
    assert!(robot.find_by_tag("emoji-suggest-query").click());
    robot.shell_mut().on_paste("party");
    robot.wait_for_motion();
    assert!(robot.find_by_tag("emoji-suggest-search-btn").click());
    robot.wait_for_motion();

    // Switch language to Russian.
    assert!(robot.find_by_tag("emoji-lang-ru").click());
    robot.wait_for_motion();

    // Select emoji category.
    assert!(robot.find_by_tag("emoji-cat-emoji-0").click());
    robot.wait_for_motion();

    // Tap suggested sticker -> dispatches SendExistingDocument.
    assert!(robot.find_by_tag("emoji-suggest-sticker-8801").click());
    robot.wait_for_motion();

    // Clear filter.
    assert!(robot.find_by_tag("emoji-suggest-clear-btn").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SearchEmojiAndStickers { query } if query == "party"
        )),
        "expected SearchEmojiAndStickers(party), got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SelectEmojiSuggestionLanguage { lang_code } if lang_code == "ru"
        )),
        "expected SelectEmojiSuggestionLanguage(ru), got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SelectEmojiCategory {
                kind: EmojiSuggestionCategoryKind::Emoji,
                title,
            } if title == "Greetings"
        )),
        "expected SelectEmojiCategory(Emoji, Greetings), got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SendExistingDocument {
                chat,
                doc_id: 8801,
                ..
            } if *chat == CHAT
        )),
        "expected SendExistingDocument(8801), got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearEmojiSuggestionsFilter)),
        "expected ClearEmojiSuggestionsFilter, got {cmds:?}"
    );
}

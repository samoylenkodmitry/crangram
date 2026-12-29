//! Headless UI tests for extended sticker pack discovery, installation, removal,
//! ordering, favorites, recents, pack creation, and inline GIF search/save (`C07`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, ClientCommand, DiscoveredStickerSet, ExpressionPickerState, GifSaveAction,
    GifSearchResultItem, SavedGifItem, StickerFavoriteAction, StickerGifCatalogState, StickerItem,
    StickerSetMove, StickerSetSummary,
};
use crangram_ui::PreviewCommands;
use support::{CHAT, conversation, render, render_commands};

fn populated_snapshot() -> AppSnapshot {
    let mut snap = conversation();
    snap.expression_picker = ExpressionPickerState {
        sticker_sets: vec![
            StickerSetSummary {
                id: 501,
                access_hash: 11,
                title: "Cranberry".into(),
                short_name: "cranberry".into(),
                count: 10,
            },
            StickerSetSummary {
                id: 502,
                access_hash: 22,
                title: "Rust Crabs".into(),
                short_name: "rust_crabs".into(),
                count: 8,
            },
        ],
        selected_set_id: Some(501),
        stickers: vec![StickerItem {
            doc_id: 9001,
            access_hash: 77,
            file_reference: vec![1, 2],
            emoji: "🦀".into(),
            mime_type: "image/webp".into(),
            thumb_bytes: None,
        }],
        saved_gifs: vec![SavedGifItem {
            doc_id: 9002,
            access_hash: 88,
            file_reference: vec![4, 5],
            width: 320,
            height: 240,
            mime_type: "video/mp4".into(),
            thumb_bytes: None,
        }],
        loading_stickers: false,
        loading_gifs: false,
    };
    snap.sticker_gif_catalog = StickerGifCatalogState {
        faved_stickers: vec![StickerItem {
            doc_id: 9100,
            access_hash: 91,
            file_reference: vec![9],
            emoji: "🔥".into(),
            mime_type: "image/webp".into(),
            thumb_bytes: None,
        }],
        recent_stickers: vec![StickerItem {
            doc_id: 9200,
            access_hash: 92,
            file_reference: vec![8],
            emoji: "🎉".into(),
            mime_type: "image/webp".into(),
            thumb_bytes: None,
        }],
        featured_sets: vec![DiscoveredStickerSet {
            id: 601,
            access_hash: 61,
            title: "Space Cats".into(),
            short_name: "space_cats".into(),
            count: 12,
            installed: false,
            unread: true,
            cover_emoji: "🐱".into(),
            cover_thumb: None,
        }],
        search_sets: vec![],
        sticker_search_query: String::new(),
        loading_discovery: false,
        mutating_packs: false,
        gif_search_query: String::new(),
        gif_query_id: None,
        gif_next_offset: None,
        gif_search_results: vec![],
        loading_gif_search: false,
        status_message: None,
        error: None,
    };
    snap
}

#[test]
fn stickers_favorites_recents_and_pack_manager_reorder_discover_install_create_validation() {
    let snap = populated_snapshot();
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Open picker -> Stickers -> toggle favorite on 9001 -> switch to Favorites & Recents -> Clear Recents.
    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("expr-tab-stickers").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("sticker-fave-toggle-9001").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::FaveSticker {
            doc_id: 9001,
            action: StickerFavoriteAction::Add,
            ..
        }
    )));

    assert!(robot.find_by_tag("sticker-tab-favorites").click());
    robot.wait_for_motion();
    robot.find_by_tag("sticker-tile-9100").assert_exists();
    assert!(robot.find_by_tag("sticker-fave-toggle-9100").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::FaveSticker {
            doc_id: 9100,
            action: StickerFavoriteAction::Remove,
            ..
        }
    )));

    assert!(robot.find_by_tag("sticker-tab-recents").click());
    robot.wait_for_motion();
    robot.find_by_tag("sticker-tile-9200").assert_exists();
    assert!(robot.find_by_tag("sticker-clear-recents-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearRecentStickers))
    );

    // Open Sticker Packs Manager dialog -> reorder 502 up -> uninstall 501.
    assert!(robot.find_by_tag("sticker-manage-packs-btn").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("sticker-pack-manager-dialog")
        .assert_exists();
    assert!(robot.find_by_tag("sticker-pack-up-502").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::MoveStickerSet {
            set_id: 502,
            direction: StickerSetMove::Up,
        }
    )));
    assert!(robot.find_by_tag("sticker-pack-remove-501").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UninstallStickerSet {
            set_id: 501,
            access_hash: 11,
        }
    )));

    // Switch to Discover tab -> install featured pack 601 & search for "dogs".
    assert!(robot.find_by_tag("pack-tab-discover").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("sticker-pack-install-601").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::InstallStickerSet {
            set_id: 601,
            access_hash: 61,
            ..
        }
    )));
    assert!(robot.find_by_tag("sticker-pack-search-input").click());
    assert!(robot.shell_mut().on_paste("dogs"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("sticker-pack-search-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SearchStickerSets(q) if q == "dogs"))
    );

    // Switch to Create tab -> submitting without title/image shows validation error and sends no command.
    assert!(robot.find_by_tag("pack-tab-create").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("sticker-create-submit-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("sticker-create-error").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CreateStickerPack(_)))
    );
}

#[test]
fn gif_tab_supports_unsave_inline_search_save_pagination_and_send() {
    let snap = populated_snapshot();
    let server = MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render_commands(
        snap,
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
            .with_snapshots(server.as_state_flow()),
        None,
    );

    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("expr-tab-gifs").click());
    robot.wait_for_motion();

    // Remove saved GIF 9002.
    assert!(robot.find_by_tag("gif-unsave-9002").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SaveGif {
            doc_id: 9002,
            action: GifSaveAction::Remove,
            ..
        }
    )));

    // Search @gif for "cat".
    assert!(robot.find_by_tag("gif-search-input").click());
    assert!(robot.shell_mut().on_paste("cat"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gif-search-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SearchGifs {
            chat,
            query,
            offset,
        } if *chat == CHAT && query == "cat" && offset.is_empty()
    )));

    // Deliver synthetic @gif results -> save GIF 7001, send inline gif_1, and paginate Load More.
    let mut with_results = server.value();
    with_results.sticker_gif_catalog.gif_search_query = "cat".into();
    with_results.sticker_gif_catalog.gif_query_id = Some(555_111);
    with_results.sticker_gif_catalog.gif_next_offset = Some("page2".into());
    with_results.sticker_gif_catalog.gif_search_results = vec![GifSearchResultItem {
        id: "gif_1".into(),
        title: "Cat Dance".into(),
        width: 320,
        height: 240,
        thumb_bytes: None,
        doc: Some(SavedGifItem {
            doc_id: 7001,
            access_hash: 70010,
            file_reference: vec![3, 4],
            width: 320,
            height: 240,
            mime_type: "video/mp4".into(),
            thumb_bytes: None,
        }),
    }];
    server.set(with_results);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("gif-save-toggle-7001").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SaveGif {
            doc_id: 7001,
            action: GifSaveAction::Save,
            ..
        }
    )));

    assert!(robot.find_by_tag("gif-search-tile-gif_1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendInlineGif {
            chat,
            query_id: 555_111,
            result_id,
            ..
        } if *chat == CHAT && result_id == "gif_1"
    )));

    assert!(robot.find_by_tag("gif-search-more-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SearchGifs {
            chat,
            query,
            offset,
        } if *chat == CHAT && query == "cat" && offset == "page2"
    )));
}

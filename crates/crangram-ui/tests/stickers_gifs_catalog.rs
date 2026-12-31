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

#[test]
fn saved_gif_edits_keep_the_animation_without_a_thumbnail() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(populated_snapshot(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(360, 740);
    for tag in ["composer-emoji-btn", "expr-tab-gifs", "gif-edit-9002"] {
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tag).click(), "{tag}");
    }
    robot.wait_for_motion();
    robot
        .find_by_tag("media-editor-gif-no-preview")
        .assert_exists();
    for tag in [
        "media-editor-rotate-btn",
        "media-editor-delivery-toggle",
        "media-editor-mute-gif-toggle",
    ] {
        assert!(!robot.find_by_tag(tag).exists(), "{tag}");
    }
    for tag in [
        "media-editor-spoiler-toggle",
        "media-editor-caption-placement-toggle",
        "media-editor-caption-input",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert!(robot.shell_mut().on_paste("Jump"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-editor-dialog").exists());
    let commands = commands.borrow();
    let mut sends = commands.iter().filter_map(|cmd| match cmd {
        ClientCommand::SendEditedGif { target, request } => {
            assert_eq!(target.chat, CHAT);
            Some(request)
        }
        ClientCommand::SendEditedMedia { .. }
        | ClientCommand::SendExistingDocument { .. }
        | ClientCommand::SendInlineGif { .. } => panic!("unexpected send"),
        _ => None,
    });
    let request = sends.next().expect("GIF send");
    assert!(sends.next().is_none());
    assert_eq!(request.doc_id, 9002);
    assert_eq!(request.caption, "Jump");
    assert_eq!(request.spoiler, crangram_client::MediaSpoilerMode::Spoiler);
    assert_eq!(request.placement, crangram_client::CaptionPlacement::Above);
}

#[test]
fn search_offers_edits_only_for_original_documents() {
    let mut snap = populated_snapshot();
    let mut gif = snap.expression_picker.saved_gifs.pop().expect("GIF");
    gif.thumb_bytes = Some(crangram_client::SharedBytes::from(vec![1, 2, 3]));
    snap.sticker_gif_catalog.gif_query_id = Some(22);
    snap.sticker_gif_catalog.gif_search_results = [("cat", Some(gif)), ("link", None)]
        .into_iter()
        .map(|(id, doc)| GifSearchResultItem {
            id: id.into(),
            title: id.into(),
            width: 320,
            height: 240,
            thumb_bytes: None,
            doc,
        })
        .collect();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::SendEditedGif { request, .. } => sink.borrow_mut().push(request.doc_id),
        ClientCommand::SendEditedMedia { .. } | ClientCommand::SendInlineGif { .. } => {
            panic!("unexpected send")
        }
        _ => {}
    });
    for tag in ["composer-emoji-btn", "expr-tab-gifs"] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot.find_by_tag("gif-search-tile-link").assert_exists();
    assert!(!robot.find_by_tag("gif-search-edit-link").exists());
    assert!(robot.find_by_tag("gif-search-edit-cat").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();
    assert_eq!(*sent.borrow(), [9002]);
}

//! Headless UI tests for the Telegram private-invite & extended deep-link preview modal (`D09`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    BotStartScope, ChatId, ClientCommand, DeepLinkPreview, DeepLinkPreviewState, FolderInvitePeer,
    StickerPackKind,
};
use support::{CHAT, conversation, render};

#[test]
fn private_invite_modal_confirms_join_and_blocks_paid_subscriptions() {
    // 1. Free invite preview with request_needed dispatches ConfirmPrivateInviteJoin on click.
    {
        let mut snap = conversation();
        snap.deep_link_preview = DeepLinkPreviewState {
            loading: false,
            busy: false,
            raw_link: Some("https://t.me/+FreeHash".into()),
            preview: Some(DeepLinkPreview::PrivateInvite {
                hash: "FreeHash".into(),
                title: "Rust Guild".into(),
                about: Some("Weekly compiler talks".into()),
                participants_count: 142,
                sample_participants: vec!["Alice".into(), "Bob".into()],
                is_channel: true,
                is_broadcast: false,
                verified: true,
                scam_or_fake: false,
                request_needed: true,
                already_joined_chat: None,
                paid_subscription_required: false,
                photo_bytes: None,
            }),
            status_message: None,
            error: None,
        };
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

        robot.find_by_tag("deep-link-dialog").assert_exists();
        robot.find_by_tag("deep-link-invite").assert_exists();
        robot.find_by_text("Rust Guild ✓").assert_exists();
        robot.find_by_text("Request to Join").assert_exists();
        assert!(robot.find_by_tag("deep-link-invite-join").click());
        robot.wait_for_motion();
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ConfirmPrivateInviteJoin { hash } if hash == "FreeHash"
        )));
    }

    // 2. Paid subscription invite shows refusal notice and renders no join button.
    let mut snap = conversation();
    snap.deep_link_preview = DeepLinkPreviewState {
        loading: false,
        busy: false,
        raw_link: Some("https://t.me/+PaidHash".into()),
        preview: Some(DeepLinkPreview::PrivateInvite {
            hash: "PaidHash".into(),
            title: "Paid Lounge".into(),
            about: None,
            participants_count: 25,
            sample_participants: vec![],
            is_channel: true,
            is_broadcast: true,
            verified: false,
            scam_or_fake: false,
            request_needed: false,
            already_joined_chat: None,
            paid_subscription_required: true,
            photo_bytes: None,
        }),
        status_message: None,
        error: None,
    };
    let mut robot = render(snap, |_| {});
    robot
        .find_by_tag("deep-link-invite-paid-blocked")
        .assert_exists();
    assert!(!robot.find_by_tag("deep-link-invite-join").exists());
}

#[test]
fn extended_link_previews_handle_bot_sticker_folder_share_and_redacted_proxy() {
    // 1. Bot start direct confirmation.
    {
        let mut snap = conversation();
        snap.deep_link_preview = DeepLinkPreviewState {
            preview: Some(DeepLinkPreview::BotStart {
                username: "build_bot".into(),
                bot_id: 500,
                display_name: "Build Bot".into(),
                param: Some("job_42".into()),
                scope: BotStartScope::Direct,
            }),
            ..DeepLinkPreviewState::default()
        };
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        robot.find_by_tag("deep-link-bot-start").assert_exists();
        assert!(robot.find_by_tag("deep-link-bot-confirm").click());
        robot.wait_for_motion();
        assert!(
            commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::ConfirmBotStart { target_chat: None }))
        );
    }

    // 2. Sticker pack install button.
    {
        let mut snap = conversation();
        snap.deep_link_preview = DeepLinkPreviewState {
            preview: Some(DeepLinkPreview::StickerPack {
                short_name: "CuteCats".into(),
                kind: StickerPackKind::Stickers,
                title: "Cute Cats".into(),
                count: 24,
                installed: false,
                animated: true,
            }),
            ..DeepLinkPreviewState::default()
        };
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        robot.find_by_tag("deep-link-sticker-pack").assert_exists();
        assert!(robot.find_by_tag("deep-link-install-pack").click());
        robot.wait_for_motion();
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ConfirmInstallStickerPack { short_name } if short_name == "CuteCats"
        )));
    }

    // 3. Folder invite join button.
    {
        let mut snap = conversation();
        snap.deep_link_preview = DeepLinkPreviewState {
            preview: Some(DeepLinkPreview::FolderInvite {
                slug: "devSlug".into(),
                title: "Dev Channels".into(),
                peers: vec![FolderInvitePeer {
                    chat: ChatId::Channel(91),
                    title: "Rust News".into(),
                    username: Some("rust_news".into()),
                    already_member: false,
                }],
                already_added: false,
            }),
            ..DeepLinkPreviewState::default()
        };
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        robot.find_by_tag("deep-link-folder").assert_exists();
        assert!(robot.find_by_tag("deep-link-folder-join").click());
        robot.wait_for_motion();
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ConfirmJoinFolderInvite { slug } if slug == "devSlug"
        )));
    }

    // 4. Share intent drafts into chosen chat.
    {
        let mut snap = conversation();
        snap.deep_link_preview = DeepLinkPreviewState {
            preview: Some(DeepLinkPreview::ShareIntent {
                url: Some("https://cranpose.dev".into()),
                text: Some("Check out Cranpose".into()),
                composed: "Check out Cranpose\nhttps://cranpose.dev".into(),
            }),
            ..DeepLinkPreviewState::default()
        };
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        robot.find_by_tag("deep-link-share").assert_exists();
        let target_tag = format!("deep-link-share-target-{}", CHAT.stable_key());
        assert!(robot.find_by_tag(&target_tag).click());
        robot.wait_for_motion();
        assert!(
            commands.borrow().iter().any(
                |cmd| matches!(cmd, ClientCommand::ApplyShareIntent { chat } if *chat == CHAT)
            )
        );
    }

    // 5. Proxy inspection card displays redacted credential notice without auto-configuring.
    let mut snap = conversation();
    snap.deep_link_preview = DeepLinkPreviewState {
        preview: Some(DeepLinkPreview::Proxy {
            server: "10.0.0.1".into(),
            port: 443,
            protocol: "MTProto".into(),
            has_credentials: true,
        }),
        ..DeepLinkPreviewState::default()
    };
    let mut robot = render(snap, |_| {});
    robot.find_by_tag("deep-link-proxy").assert_exists();
    robot
        .find_by_text("Credentials provided in link (redacted for safety).")
        .assert_exists();
}

#[test]
fn gift_sheet_shows_recipient_and_redeemed_state_without_an_apply_action() {
    use crangram_client::deep_link_preview::GiftRecipient;
    for (recipient, used, recipient_text, status) in [
        (
            GiftRecipient::CurrentAccount,
            false,
            "For your account",
            "Unused · Preview only",
        ),
        (
            GiftRecipient::Other(None),
            true,
            "For another account",
            "Already redeemed",
        ),
        (
            GiftRecipient::Unspecified,
            false,
            "No recipient specified",
            "Unused · Preview only",
        ),
    ] {
        let mut snap = conversation();
        snap.deep_link_preview = DeepLinkPreviewState {
            preview: Some(DeepLinkPreview::GiftCode {
                days: 90,
                sender: Some("Reader Club".into()),
                recipient,
                used,
                giveaway: true,
            }),
            ..Default::default()
        };
        let mut robot = render(snap, |_| {});
        robot.find_by_tag("deep-link-gift-code").assert_exists();
        for expected in [
            "90 days of Premium",
            "From Reader Club",
            "Giveaway prize",
            recipient_text,
            status,
        ] {
            robot.find_by_text(expected).assert_exists();
        }
        assert!(!robot.find_by_text("Redeem").exists());
    }
}

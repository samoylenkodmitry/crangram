//! Headless UI tests for the Telegram private-invite & extended deep-link preview modal (`D09`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    BotStartScope, ChatId, ClientCommand, DeepLinkPreview, DeepLinkPreviewState, FolderInvitePeer,
    StickerPackKind,
    deep_link_preview::{GiftDecision, GiftOffer, GiftRecipient, GiftStage},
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

const OFFER: GiftOffer = GiftOffer {
    account: 8,
    sequence: 11,
};

fn gift_sheet(recipient: GiftRecipient, stage: GiftStage) -> DeepLinkPreviewState {
    DeepLinkPreviewState {
        preview: Some(DeepLinkPreview::GiftCode {
            days: 90,
            sender: Some("Reader Club".into()),
            recipient,
            account_name: Some("Alex".to_owned()),
            stage,
            giveaway: true,
        }),
        busy: stage == GiftStage::Redeeming,
        ..Default::default()
    }
}

#[test]
fn gift_sheet_shows_the_original_recipient_and_only_offers_review_for_unused_gifts() {
    for (recipient, stage, recipient_text, status) in [
        (
            GiftRecipient::CurrentAccount,
            GiftStage::Ready(OFFER),
            "For your account",
            "Review gift",
        ),
        (
            GiftRecipient::Other(None),
            GiftStage::Used,
            "Originally for another account",
            "Already redeemed",
        ),
        (
            GiftRecipient::Unspecified,
            GiftStage::Redeeming,
            "No recipient specified",
            "Redeeming gift…",
        ),
        (
            GiftRecipient::Other(Some("Sam".into())),
            GiftStage::Redeemed,
            "Originally for Sam",
            "Premium activated on this account",
        ),
    ] {
        let mut snap = conversation();
        snap.deep_link_preview = gift_sheet(recipient, stage);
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
        assert!(!robot.find_by_tag("deep-link-redeem-gift").exists());
        assert_eq!(
            robot.find_by_tag("deep-link-review-gift").exists(),
            matches!(stage, GiftStage::Ready(_))
        );
    }
}

#[test]
fn gift_review_cancel_and_redeem_dispatch_only_the_displayed_decision() {
    for (stage, button, decision) in [
        (GiftStage::Ready(OFFER), "Review gift", GiftDecision::Review),
        (GiftStage::Confirm(OFFER), "Cancel", GiftDecision::Cancel),
        (GiftStage::Confirm(OFFER), "Redeem", GiftDecision::Redeem),
    ] {
        let mut snap = conversation();
        snap.deep_link_preview = gift_sheet(GiftRecipient::Other(None), stage);
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| {
            if let ClientCommand::DecideGift { offer, decision } = cmd {
                sink.borrow_mut().push((offer, decision));
            }
        });
        if matches!(stage, GiftStage::Confirm(_)) {
            robot.find_by_text("Signed in as Alex").assert_exists();
            robot.find_by_text("The original recipient can no longer use this gift if you redeem it. Apply Premium to your signed-in account?").assert_exists();
        }
        assert!(commands.borrow().is_empty());
        assert!(robot.find_by_text(button).click());
        robot.wait_for_motion();
        assert_eq!(*commands.borrow(), [(OFFER, decision)]);
    }
}

#[test]
fn business_link_shows_the_recipient_and_opens_only_the_reviewed_draft() {
    let mut snap = conversation();
    snap.deep_link_preview = DeepLinkPreviewState {
        preview: Some(DeepLinkPreview::BusinessChat {
            preview_id: 134,
            chat: ChatId::User(702),
            name: "Florist".into(),
            message: "Reserve a bouquet".into(),
        }),
        ..Default::default()
    };
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::OpenBusinessDraft { preview_id } = cmd {
            sink.borrow_mut().push(preview_id);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    for line in ["Florist", "Reserve a bouquet", "Add to draft"] {
        robot.find_by_text(line).assert_exists();
    }
    assert!(actions.borrow().is_empty());
    assert!(robot.find_by_tag("business-open-draft").click());
    robot.wait_for_motion();
    assert_eq!(*actions.borrow(), [134]);
}

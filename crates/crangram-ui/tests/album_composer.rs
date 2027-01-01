//! Headless UI tests for the multi-photo/video album composer modal (`M01`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    AlbumCaptionPosition, AlbumComposerItem, AlbumComposerState, AlbumMediaKind,
    AlbumMoveDirection, AlbumSendSilence, AlbumSpoilerMode, ClientCommand,
};
use support::{CHAT, conversation, render};

fn album() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.album_composer = AlbumComposerState {
        chat: Some(CHAT),
        items: vec![
            AlbumComposerItem {
                id: 11,
                kind: AlbumMediaKind::Photo,
                file_name: "one.jpg".into(),
                mime_type: "image/jpeg".into(),
                size_bytes: 2048,
                preview_bytes: None,
                caption: "First".into(),
                spoiler: AlbumSpoilerMode::Visible,
            },
            AlbumComposerItem {
                id: 22,
                kind: AlbumMediaKind::Video,
                file_name: "two.mp4".into(),
                mime_type: "video/mp4".into(),
                size_bytes: 8192,
                preview_bytes: None,
                caption: "Second".into(),
                spoiler: AlbumSpoilerMode::Visible,
            },
        ],
        ..AlbumComposerState::default()
    };

    snap
}

#[test]
fn an_uncertain_album_keeps_the_warning_and_requires_an_explicit_retry() {
    let mut snap = album();
    let warning = "Delivery unconfirmed. Check this chat before retrying.";
    snap.album_composer.error = Some(warning.into());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| {
        if matches!(cmd, ClientCommand::SendAlbum) {
            sink.borrow_mut().push(cmd);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    robot.find_by_text(warning).assert_exists();
    let notice = robot
        .find_by_tag("album-composer-error")
        .bounds()
        .expect("warning");
    let send = robot
        .find_by_tag("album-composer-send")
        .bounds()
        .expect("send");
    assert!(notice.y >= 0. && notice.y + notice.height <= send.y);
    assert!(send.y + send.height <= robot.viewport_size().1 as f32);
    assert!(sent.borrow().is_empty());
    assert!(robot.find_by_tag("album-composer-send").click());
    robot.wait_for_motion();
    assert_eq!(sent.borrow().len(), 1);
}

#[test]
fn a_paused_album_can_be_kept_or_discarded_without_sending() {
    for (tag, keep) in [("album-keep", true), ("album-discard", false)] {
        let mut snap = album();
        snap.album_composer.paused = true;
        snap.album_composer.error =
            Some("Delivery unconfirmed. Check this chat before retrying.".into());
        let actions = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&actions);
        let mut robot = render(snap, move |cmd| match cmd {
            ClientCommand::SendAlbum => panic!("must not send the restored album"),
            ClientCommand::KeepAlbumForLater => sink.borrow_mut().push(true),
            ClientCommand::CloseAlbumComposer => sink.borrow_mut().push(false),
            _ => {}
        });
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        robot.find_by_text("Paused album (2)").assert_exists();
        assert!(actions.borrow().is_empty());
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
        assert_eq!(&*actions.borrow(), &[keep]);
    }
}

#[test]
fn album_composer_dialog_reorders_toggles_options_and_sends() {
    let snap = album();
    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("album-composer-dialog").assert_exists();
    assert!(robot.find_by_tag("album-item-down-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-item-spoiler-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-item-caption-apply-11").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-item-remove-22").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-caption-position").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-silence-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-composer-send").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::MoveAlbumItem {
            item_id: 11,
            direction: AlbumMoveDirection::Down
        }
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetAlbumItemSpoiler {
            item_id: 11,
            spoiler: AlbumSpoilerMode::Spoiler
        }
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::UpdateAlbumItemCaption {
            item_id: 11,
            caption
        } if caption == "First"
    )));
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::RemoveAlbumItem { item_id: 22 }))
    );
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetAlbumCaptionPosition(AlbumCaptionPosition::Above)
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::SetAlbumSendSilence(AlbumSendSilence::Silent)
    )));
    assert!(cmds.iter().any(|c| matches!(c, ClientCommand::SendAlbum)));
}

fn private_album() -> crangram_client::AppSnapshot {
    let mut snap = album();
    snap.effects_dice_emoji
        .available_effects
        .push(crangram_client::MessageEffectItem {
            id: 71,
            emoticon: "🍀".to_owned(),
            static_icon_id: None,
            effect_sticker_id: 41,
            effect_animation_id: None,
            premium_required: false,
        });
    snap.effects_dice_emoji.selected_effect_id = Some(71);
    snap
}

#[test]
fn holding_album_send_opens_a_separate_picker_without_sending() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = render(private_album(), move |cmd| record.borrow_mut().push(cmd));
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    assert!(robot.find_by_tag("album-composer-send").long_press());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendAlbum))
    );
    robot.find_by_tag("message-effect-grid").assert_exists();
    assert!(!robot.find_by_tag("c08-effect-clear").exists());
    assert!(robot.find_by_tag("c08-effect-71").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("message-effect-grid").exists());
    robot.find_by_tag("album-composer-dialog").assert_exists();
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectMessageEffect(_) | ClientCommand::SendAlbum
    )));
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|cmd| matches!(cmd, ClientCommand::LoadMessageEffects))
            .count(),
        1
    );
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetAlbumEffect {
            chat: CHAT,
            effect_id: Some(71)
        }
    )));
    assert!(robot.find_by_tag("album-composer-send").click());
    robot.wait_for_motion();
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|cmd| matches!(cmd, ClientCommand::SendAlbum))
            .count(),
        1
    );
}

#[test]
fn an_album_choice_can_be_removed_without_clearing_text_or_closing_the_album() {
    let mut snap = private_album();
    snap.album_composer.effect_id = Some(71);
    snap.effects_dice_emoji.selected_effect_id = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
    robot.find_by_text("🍀 Message effect").assert_exists();
    assert!(robot.find_by_tag("album-effect").click());
    robot.wait_for_motion();
    robot.find_by_text("Selected").assert_exists();
    assert!(robot.find_by_tag("c08-effect-clear").click());
    robot.wait_for_motion();
    robot.find_by_tag("album-composer-dialog").assert_exists();
    assert!(!robot.find_by_tag("media-effect-picker").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetAlbumEffect {
            chat: CHAT,
            effect_id: None
        }
    )));
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectMessageEffect(_) | ClientCommand::SendAlbum
    )));
}

#[test]
fn a_locked_album_effect_and_back_leave_the_photos_intact() {
    let mut snap = private_album();
    snap.effects_dice_emoji.available_effects[0].premium_required = true;
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::SetAlbumEffect { .. }
                | ClientCommand::SendAlbum
                | ClientCommand::CloseAlbumComposer
        ));
    });
    assert!(robot.find_by_tag("album-effect").click());
    robot.wait_for_motion();
    robot.find_by_tag("c08-effect-71").click();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-effect-back").click());
    robot.wait_for_motion();
    robot.find_by_tag("album-item-remove-22").assert_exists();
    robot.find_by_tag("album-item-remove-11").assert_exists();
}

#[test]
fn group_and_empty_albums_have_no_effect_actions() {
    for chat in [crangram_client::ChatId::Group(16), CHAT] {
        let mut snap = private_album();
        snap.album_composer.chat = Some(chat);
        if chat == CHAT {
            snap.album_composer.items.clear();
        }
        let mut robot = render(snap, |_| {});
        robot.find_by_tag("album-composer-dialog").assert_exists();
        assert!(!robot.find_by_tag("album-effect").exists());
    }
}

#[test]
fn the_upload_transition_removes_the_picker_action() {
    let mut snap = private_album();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.find_by_tag("album-effect").assert_exists();
    snap.album_composer.sending = true;
    snap.album_composer.total_count = snap.album_composer.items.len();
    updates.set(snap);
    // The indeterminate progress indicator stays animated throughout the upload.
    robot.wait_for_idle();
    robot.find_by_tag("album-composer-progress").assert_exists();
    assert!(!robot.find_by_tag("album-effect").exists());
}

#[test]
fn narrow_album_keeps_send_visible_and_gives_remove_a_full_touch_target() {
    let mut robot = render(private_album(), |_| {});
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    let panel = robot
        .find_by_tag("album-composer-dialog")
        .bounds()
        .expect("album");
    let send = robot
        .find_by_tag("album-composer-send")
        .bounds()
        .expect("send");
    let remove = robot
        .find_by_tag("album-item-remove-11")
        .bounds()
        .expect("remove");
    assert!(remove.width >= remove.height && remove.x + remove.width <= panel.x + panel.width);
    assert!(send.y + send.height <= panel.y + panel.height);
    assert!(robot.find_by_tag("album-composer-send").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-effect-back").click());
    robot.wait_for_motion();
    robot.find_by_tag("album-composer-send").assert_exists();
}

#[test]
fn an_album_date_uses_the_calendar_and_time_picker_without_implicitly_sending() {
    let mut paid = paid_chat();
    paid.album_composer = album().album_composer;
    for snap in [private_album(), paid] {
        choose_album_time(snap);
    }
}

fn choose_album_time(snap: crangram_client::AppSnapshot) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let calls = Rc::clone(&seen);
    let mut robot = render(snap, move |cmd| calls.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    for tag in [
        "album-schedule",
        "schedule-dismiss",
        "album-schedule",
        "schedule-next",
        "schedule-apply",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot.find_by_tag("album-composer-dialog").assert_exists();
    let commands = seen.borrow();
    assert!(
        !commands
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendAlbum))
    );
    let choices: Vec<_> = commands
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SetAlbumSchedule { chat: CHAT, date } => Some(*date),
            _ => None,
        })
        .collect();
    assert!(
        matches!(choices.as_slice(), [Some(crangram_client::ScheduleDate::At(at))] if i64::from(*at) > crangram_client::schedule_now())
    );
}

#[test]
fn album_presence_and_clear_only_change_the_album_delivery_choice() {
    use crangram_client::ScheduleDate;
    for (current, tag, expected) in [
        (
            None,
            "album-schedule-online",
            Some(ScheduleDate::WhenOnline),
        ),
        (Some(ScheduleDate::WhenOnline), "album-schedule-clear", None),
    ] {
        let mut snap = private_album();
        snap.can_send_when_online = true;
        snap.album_composer.schedule = current;
        let choices = Rc::new(RefCell::new(Vec::new()));
        let calls = Rc::clone(&choices);
        let mut robot = render(snap, move |cmd| match cmd {
            ClientCommand::SetAlbumSchedule { chat: CHAT, date } => calls.borrow_mut().push(date),
            ClientCommand::SendAlbum => panic!("unexpected send"),
            _ => {}
        });
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
        assert_eq!(choices.borrow().as_slice(), &[expected]);
    }
}

#[test]
fn the_attachment_tray_and_album_banner_keep_the_same_external_quote() {
    use crangram_client::{DraftReply, MessageQuote, SelectedQuote};
    let selection = SelectedQuote {
        source: crangram_client::ChatId::User(2),
        message_id: 1,
        excerpt: MessageQuote::selected("🦀 blue", &[], 5, 9).expect("selected"),
    };
    let mut snap = conversation();
    snap.active_draft_external = Some(selection.clone());
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let preview = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::ComposeAlbum { target, reply } => {
            assert_eq!(target.chat, CHAT);
            sink.borrow_mut().push(reply.expect("captured reply"));
        }
        ClientCommand::ClearAlbumReply { chat, reply } => {
            assert_eq!(chat, CHAT);
            sink.borrow_mut().push(reply);
        }
        ClientCommand::SetDraftReply { .. } => panic!("unexpected draft change"),
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, preview, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    for tag in ["composer-attach-btn", "composer-attach-album"] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    let mut state = album();
    state.active_draft_external = Some(selection.clone());
    let reply = DraftReply::External(selection);
    assert_eq!(sent.borrow().as_slice(), std::slice::from_ref(&reply));
    state.album_composer.reply = Some(reply.clone());
    updates.set(state);
    robot.wait_for_motion();
    robot.find_by_tag("album-reply").assert_exists();
    assert!(robot.find_by_tag("remove-media-reply").click());
    robot.wait_for_motion();
    assert_eq!(*sent.borrow(), [reply.clone(), reply]);
}

fn paid_chat() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_contact_policy = crangram_client::ContactPolicy::Stars(7);
    snap.private_text.quote = Some(crangram_client::PrivateTextQuote {
        sender: crangram_client::ChatId::User(5),
        recipient: CHAT,
        stars: std::num::NonZeroU64::new(7).expect("price"),
        revision: 19,
    });
    snap
}

#[test]
fn a_paid_chat_opens_the_photo_picker_sheet_without_spending_or_losing_text() {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(paid_chat(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(330, 660);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("private-media-attach").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c,ClientCommand::ComposeAlbum {target,..} if target.chat==CHAT))
    );
    assert!(!sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendAlbum | ClientCommand::ConfirmPrivateText { .. }
    )));
}

#[test]
fn a_scheduled_paid_album_names_the_delivery_and_amount_before_approval() {
    let mut snap = paid_chat();
    snap.album_composer = album().album_composer;
    snap.album_composer.schedule = Some(crangram_client::ScheduleDate::WhenOnline);
    snap.album_composer.payment = Some(crangram_client::AlbumPayment {
        id: 94,
        quote: snap.private_text.quote.expect("price"),
        recipient: "Chat".into(),
        count: 2,
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let calls = Rc::clone(&seen);
    let mut robot = render(snap, move |cmd| calls.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot
        .find_by_text("Schedule delivery to Chat for 14 Stars?")
        .assert_exists();
    robot
        .find_by_text("When online\n2 items at 7 Stars each\none.jpg\ntwo.mp4")
        .assert_exists();
    robot
        .find_by_text("Pay 14 Stars and schedule")
        .assert_exists();
    assert!(!robot.find_by_text("Pay 14 Stars and send").exists());
    assert!(!seen.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendAlbum | ClientCommand::ConfirmAlbumPayment(_)
    )));
    assert!(robot.find_by_tag("paid-text-confirm").click());
    robot.wait_for_motion();
    assert!(matches!(
        seen.borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::ConfirmAlbumPayment(id) => Some(*id),
                _ => None,
            })
            .collect::<Vec<_>>()
            .as_slice(),
        [94]
    ));
}

#[test]
fn a_paid_album_shows_the_total_and_names_before_any_confirmation() {
    let mut snap = paid_chat();
    snap.album_composer = album().album_composer;
    let quote = snap.private_text.quote.expect("price");
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("Review cost (2)").assert_exists();
    assert!(robot.find_by_tag("album-composer-send").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SendAlbum))
    );
    for id in [34, 35] {
        snap.album_composer.payment = Some(crangram_client::AlbumPayment {
            id,
            quote,
            recipient: "Chat".into(),
            count: 2,
        });
        updates.set(snap.clone());
        robot.wait_for_motion();
        robot
            .find_by_text("Send to Chat for 14 Stars?")
            .assert_exists();
        robot
            .find_by_text("2 items at 7 Stars each\none.jpg\ntwo.mp4")
            .assert_exists();
        assert!(!robot.find_by_tag("album-composer-send").exists());
        if id == 34 {
            assert!(robot.find_by_tag("paid-text-cancel").click());
            robot.wait_for_motion();
            assert!(
                sent.borrow()
                    .iter()
                    .any(|c| matches!(c, ClientCommand::CancelAlbumPayment(34)))
            );
            assert!(
                !sent
                    .borrow()
                    .iter()
                    .any(|c| matches!(c, ClientCommand::ConfirmAlbumPayment(_)))
            );
            snap.album_composer.payment = None;
            updates.set(snap.clone());
            robot.wait_for_motion();
            assert!(robot.find_by_tag("album-composer-send").click());
            robot.wait_for_motion();
        } else {
            assert!(robot.find_by_tag("paid-text-confirm").click());
            robot.wait_for_motion();
            assert!(
                sent.borrow()
                    .iter()
                    .any(|c| matches!(c, ClientCommand::ConfirmAlbumPayment(35)))
            );
        }
    }
}

#[test]
fn original_files_keep_captions_and_hide_visual_only_actions() {
    let mut snap = album();
    for item in &mut snap.album_composer.items {
        item.kind = AlbumMediaKind::Document;
    }
    let mut robot = render(snap, |_| {});
    robot.find_by_tag("album-add-file").assert_exists();
    robot.find_by_tag("album-item-caption-11").assert_exists();
    robot.find_by_tag("album-item-down-11").assert_exists();
    assert!(!robot.find_by_tag("album-composer-add").exists());
    assert!(!robot.find_by_tag("album-item-spoiler-11").exists());
    assert!(!robot.find_by_tag("album-caption-position").exists());
}

#[test]
fn a_large_type_review_can_reach_cancel_below_ten_original_filenames() {
    let mut snap = paid_chat();
    let mut group = album().album_composer;
    let template = group.items.remove(0);
    group.items = (1..=crangram_client::MAX_ALBUM_ITEMS)
        .map(|index| AlbumComposerItem {
            id: u64::try_from(index).expect("index"),
            kind: AlbumMediaKind::Document,
            file_name: format!("Project drawings and notes revision {index}.pdf"),
            ..template.clone()
        })
        .collect();
    group.payment = Some(crangram_client::AlbumPayment {
        id: 37,
        quote: snap.private_text.quote.expect("price"),
        recipient: "Chat".into(),
        count: group.items.len(),
    });
    snap.album_composer = group;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    robot
        .find_by_text("Send to Chat for 70 Stars?")
        .assert_exists();
    let dialog = robot
        .find_by_tag("paid-text-review")
        .bounds()
        .expect("payment sheet");
    let cancel = robot
        .find_by_tag("paid-text-cancel")
        .center()
        .expect("cancel");
    let y = dialog.y + dialog.height / 2.0;
    if cancel.y > dialog.y + dialog.height {
        robot.mouse_move(cancel.x, y);
        robot.shell_mut().pointer_scrolled(0.0, y - cancel.y);
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("paid-text-cancel").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CancelAlbumPayment(37)))
    );
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ConfirmAlbumPayment(_)))
    );
}

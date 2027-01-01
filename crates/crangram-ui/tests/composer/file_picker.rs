//! Exercise both routes through the shared picker with the same content.
use std::{cell::RefCell, rc::Rc};

use crangram_client::{AttachmentKind, ClientCommand};
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};

use super::{CHAT, DRAFT, conversation_screen, editor_text};

enum PickerResult {
    Jpeg,
    Cancel,
}

impl FilePicker for PickerResult {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        if matches!(self, Self::Cancel) {
            return Box::pin(async { Ok(None) });
        }
        Box::pin(async {
            let mut info = ContentMetadata::named("cover.jpg");
            info.mime_type = Some("image/jpeg".into());
            Ok(Some(
                BytesContent::new(info, b"original bytes".to_vec()).handle(),
            ))
        })
    }
    fn pick_folder(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

struct PickerScope;
impl Drop for PickerScope {
    fn drop(&mut self) {
        clear_platform_file_picker();
    }
}

#[test]
fn original_file_and_photo_actions_keep_the_same_bytes_but_request_distinct_presentations() {
    set_platform_file_picker(Rc::new(PickerResult::Jpeg));
    let _scope = PickerScope;
    for (label, expected) in [
        ("File", AttachmentKind::File),
        ("Photo", AttachmentKind::Media),
    ] {
        let choices = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&choices);
        let mut robot = conversation_screen(move |cmd| {
            if let ClientCommand::SendAttachment {
                target,
                options,
                file_name,
                mime_type,
                bytes,
                ..
            } = cmd
            {
                assert_eq!(target.chat, CHAT);
                assert_eq!(file_name, "cover.jpg");
                assert_eq!(mime_type, "image/jpeg");
                assert_eq!(bytes, b"original bytes");
                sink.borrow_mut().push(options.kind);
            }
        });
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        assert!(robot.find_by_tag("composer-attach-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_text(label).click());
        robot.wait_for_motion();
        assert_eq!(choices.borrow().as_slice(), &[expected]);
        assert_eq!(editor_text(&mut robot), DRAFT);
    }
}

#[test]
fn picking_a_file_keeps_the_selected_excerpt_separate_from_the_text_draft() {
    set_platform_file_picker(Rc::new(PickerResult::Jpeg));
    let _scope = PickerScope;
    let mut snap = super::conversation();
    snap.active_messages[0].text = "🦀 цитата конце".to_owned();
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&submitted);
    let mut robot = super::render(snap, move |cmd| {
        if let ClientCommand::SendAttachment {
            target, options, ..
        } = cmd
        {
            assert_eq!(target.chat, CHAT);
            assert_eq!(options.kind, AttachmentKind::File);
            sink.borrow_mut()
                .push(options.reply.expect("selected reply"));
        }
    });
    super::selection::hold_message(&mut robot, "🦀 цитата конце");
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("File").click());
    robot.wait_for_motion();
    let sends = submitted.borrow();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].message_id, 1);
    let quote = sends[0].quote.as_ref().expect("quoted selection");
    assert_eq!(quote.text(), "цитата");
    assert_eq!(quote.offset(), 3);
    assert_eq!(editor_text(&mut robot), DRAFT);
}

#[test]
fn opening_an_album_captures_the_selected_quote_and_leaves_the_text_draft_intact() {
    let mut snap = super::conversation();
    snap.active_messages[0].text = "🦀 цитата конце".to_owned();
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&submitted);
    let mut robot = super::render(snap, move |cmd| {
        if let ClientCommand::ComposeAlbum { target, reply } = cmd {
            assert_eq!(target.chat, CHAT);
            sink.borrow_mut().push(reply.expect("selected reply"));
        }
    });
    super::selection::hold_message(&mut robot, "🦀 цитата конце");
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-album").click());
    robot.wait_for_motion();
    let replies = submitted.borrow();
    assert_eq!(replies.len(), 1);
    let crangram_client::DraftReply::Local(reply) = &replies[0] else {
        panic!("expected a local reply")
    };
    assert_eq!(reply.message_id, 1);
    let quote = reply.quote.as_ref().expect("selected excerpt");
    assert_eq!(quote.text(), "цитата");
    assert_eq!(quote.offset(), 3);
    assert_eq!(editor_text(&mut robot), DRAFT);
}

#[test]
fn scheduled_pickers_show_the_delivery_choice_and_keep_the_text_draft() {
    set_platform_file_picker(Rc::new(PickerResult::Jpeg));
    let _scope = PickerScope;
    for (label, kind) in [
        ("Schedule photo", AttachmentKind::Media),
        ("Schedule file", AttachmentKind::File),
    ] {
        let choices = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&choices);
        let mut robot = conversation_screen(move |cmd| {
            if let ClientCommand::SendAttachment { options, .. } = cmd {
                sink.borrow_mut().push(options);
            }
        });
        for tag in [
            "composer-attach-btn",
            "composer-schedule-1h",
            "composer-attach-btn",
        ] {
            assert!(robot.find_by_tag(tag).click(), "{tag}");
            robot.wait_for_motion();
        }
        assert!(robot.find_by_text(label).click(), "{label}");
        robot.wait_for_motion();
        let sent = choices.borrow();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].kind, kind);
        assert!(
            matches!(sent[0].delivery, crangram_client::SendDeliveryMode::Scheduled(at) if i64::from(at) > crangram_client::schedule_now())
        );
        assert_eq!(editor_text(&mut robot), DRAFT);
    }
}

#[test]
fn the_attachment_tray_scrolls_above_the_input_on_a_short_screen() {
    let mut robot = conversation_screen(|_| {});
    robot.set_viewport(320, 480);
    robot.wait_for_motion();
    let field = robot.find_by_tag("composer").bounds().expect("input");
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    let viewport = robot
        .find_by_tag("composer-attachment-viewport")
        .bounds()
        .expect("attachment scroll area");
    let bottom = viewport.y + viewport.height;
    assert!(
        viewport.y > 0.0 && viewport.height > 0.0 && bottom <= field.y,
        "{viewport:?} {field:?}"
    );
    let last = "composer-attach-checklist";
    let end = robot.find_by_tag(last).bounds().expect("last action");
    assert!(end.y + end.height > bottom, "{end:?} {viewport:?}");
    let center = robot
        .find_by_tag("composer-attachment-viewport")
        .center()
        .expect("scroll center");
    robot.mouse_move(center.x, center.y);
    robot
        .shell_mut()
        .pointer_scrolled(0.0, -(end.y + end.height - viewport.y));
    robot.wait_for_motion();
    let item = robot.find_by_tag(last).center().expect("last action");
    assert!(
        item.y > viewport.y && item.y < bottom,
        "{item:?} {viewport:?}"
    );
    assert_eq!(robot.find_by_tag("composer").bounds(), Some(field));
    assert!(robot.find_by_tag(last).click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-attachment-viewport").exists());
}

#[test]
fn a_private_picker_never_submits_a_view_once_or_timed_photo_as_a_normal_file() {
    use crangram_client::EphemeralMediaMode;

    set_platform_file_picker(Rc::new(PickerResult::Jpeg));
    let _scope = PickerScope;
    for expected in [
        EphemeralMediaMode::ViewOnce,
        EphemeralMediaMode::TimedSecs(1),
        EphemeralMediaMode::TimedSecs(30),
    ] {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&sent);
        let mut snap = super::conversation();
        snap.active_messages[0].text = "🦀 цитата конце".to_owned();
        let mut robot = super::render(snap, move |cmd| match cmd {
            ClientCommand::SendEphemeralMedia(photo) => {
                assert_eq!(photo.chat, CHAT);
                assert_eq!(photo.bytes, b"original bytes");
                let reply = photo.reply.expect("photo reply");
                assert_eq!(reply.message_id, 1);
                let quote = reply.quote.expect("photo quote");
                assert_eq!(quote.text(), "цитата");
                assert_eq!(quote.offset(), 3);
                sink.borrow_mut().push(photo.mode);
            }
            ClientCommand::SendAttachment { .. } => {
                panic!("private photo escaped into the normal attachment route")
            }
            _ => {}
        });
        super::selection::hold_message(&mut robot, "🦀 цитата конце");
        assert!(robot.find_by_text("Quote").click());
        robot.wait_for_motion();
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        assert!(robot.find_by_tag("composer-attach-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("composer-ephemeral-toggle").click());
        robot.wait_for_motion();
        if let EphemeralMediaMode::TimedSecs(seconds) = expected {
            assert!(robot.find_by_tag("composer-photo-timer").click());
            robot.wait_for_motion();
            if seconds == 30 {
                let slider = robot
                    .find_by_tag("composer-photo-duration")
                    .bounds()
                    .expect("timer");
                let y = slider.y + slider.height / 2.0;
                robot.drag(
                    slider.x + slider.height / 2.0,
                    y,
                    slider.x + slider.width,
                    y,
                );
            }
            assert!(robot.find_by_text(&format!("Timer {seconds}s")).exists());
        }
        assert!(!robot.find_by_text("File").exists());
        assert!(!robot.find_by_tag("composer-attach-album").exists());
        assert!(!robot.find_by_tag("composer-attach-edit-media").exists());
        assert!(!robot.find_by_tag("composer-schedule-1h").exists());
        assert!(robot.find_by_text("Photo").click());
        robot.wait_for_idle();
        assert_eq!(*sent.borrow(), [expected]);
        assert_eq!(editor_text(&mut robot), DRAFT);
    }
}

#[test]
fn cancelling_a_private_picker_preserves_expiry_until_explicitly_cleared() {
    set_platform_file_picker(Rc::new(PickerResult::Cancel));
    let _scope = PickerScope;
    let mut robot = conversation_screen(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::SendAttachment { .. } | ClientCommand::SendEphemeralMedia(_)
        ));
    });
    for tag in ["composer-attach-btn", "composer-ephemeral-toggle"] {
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
    }
    assert!(robot.find_by_text("Photo").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("View once").exists());
    assert!(!robot.find_by_text("File").exists());
    assert!(robot.find_by_tag("composer-photo-expiry-off").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("File").exists());
    assert_eq!(editor_text(&mut robot), DRAFT);
}

#[test]
fn cross_chat_picker_preserves_the_source_and_leaves_the_text_draft_alone() {
    set_platform_file_picker(Rc::new(PickerResult::Jpeg));
    let _scope = PickerScope;
    let mut snap = super::conversation();
    let selection = crangram_client::SelectedQuote {
        source: crangram_client::ChatId::User(2),
        message_id: 1,
        excerpt: super::synced_excerpt().quote.expect("quote"),
    };
    snap.active_draft_external = Some(selection.clone());
    let choices = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&choices);
    let mut robot = super::render(snap, move |cmd| match cmd {
        ClientCommand::SendQuotedAttachment {
            target,
            selection: picked,
            kind,
            bytes,
            ..
        } => {
            assert_eq!(target.chat, CHAT);
            assert_eq!(picked, selection);
            assert_eq!(bytes, b"original bytes");
            sink.borrow_mut().push(kind);
        }
        ClientCommand::SendAttachment { .. } | ClientCommand::SendText { .. } => {
            panic!("lost the quoted source")
        }
        _ => {}
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    for action in ["File", "Photo"] {
        assert!(robot.find_by_tag("composer-attach-btn").click());
        robot.wait_for_motion();
        robot.find_by_tag("composer-attach-album").assert_exists();
        robot
            .find_by_tag("composer-attach-edit-media")
            .assert_exists();
        assert!(!robot.find_by_tag("composer-attach-round-video").exists());
        assert!(robot.find_by_text(action).click());
        robot.wait_for_motion();
        assert_eq!(editor_text(&mut robot), DRAFT);
    }
    assert_eq!(
        *choices.borrow(),
        [AttachmentKind::File, AttachmentKind::Media]
    );
}

#[test]
fn choosing_an_original_file_in_a_paid_album_adds_bytes_without_purchase() {
    use crangram_client::{ContactPolicy, PrivateTextQuote};
    let mut snap = super::conversation();
    snap.active_contact_policy = ContactPolicy::Stars(8);
    snap.private_text.quote = Some(PrivateTextQuote {
        sender: crangram_client::ChatId::User(5),
        recipient: CHAT,
        stars: std::num::NonZeroU64::new(8).expect("price"),
        revision: 4,
    });
    snap.album_composer.chat = Some(CHAT);
    set_platform_file_picker(Rc::new(PickerResult::Jpeg));
    let _scope = PickerScope;
    let choices = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&choices);
    let mut robot = super::render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("album-add-file").click());
    robot.wait_for_motion();
    assert!(choices.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::AddAlbumFile{chat:CHAT,file_name,mime_type,bytes,..}
        if file_name=="cover.jpg"&& mime_type=="image/jpeg" && bytes==b"original bytes"
    )));
    assert!(!choices.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ConfirmAlbumPayment(_)
            | ClientCommand::SendAlbum
            | ClientCommand::SendAttachment { .. }
    )));
}

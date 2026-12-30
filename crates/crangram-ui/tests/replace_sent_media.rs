//! Headless UI tests for replacing an attachment on a sent cloud message (`README.md:318`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    AttachmentKind, ChatMessage, ClientCommand, DeliveryState, MessageAttachment,
};
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};
use support::{CHAT, conversation, render};

struct FixedFilePicker {
    name: String,
    mime: String,
    bytes: Vec<u8>,
}

impl FilePicker for FixedFilePicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        let mut info = ContentMetadata::named(self.name.clone());
        info.mime_type = Some(self.mime.clone());
        let bytes = self.bytes.clone();
        Box::pin(async move { Ok(Some(BytesContent::new(info, bytes).handle())) })
    }

    fn pick_folder(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

struct PickerGuard;
impl Drop for PickerGuard {
    fn drop(&mut self) {
        clear_platform_file_picker();
    }
}

fn msg(id: i64, outgoing: bool, text: &str, attachment: Option<MessageAttachment>) -> ChatMessage {
    ChatMessage {
        id,
        sender_id: if outgoing { None } else { Some(CHAT) },
        sender_name: if outgoing { "You" } else { "Alice" }.into(),
        outgoing,
        text: text.into(),
        entities: vec![],
        date: 100 + id as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        protected: false,
        comments: None,
        fact_check: None,
    }
}

#[test]
fn sent_media_shows_replace_in_action_menu_and_edit_banner_while_poll_hides_it() {
    set_platform_file_picker(Rc::new(FixedFilePicker {
        name: "updated.png".into(),
        mime: "image/png".into(),
        bytes: vec![0x89, b'P', b'N', b'G', 7, 7, 7, 7],
    }));
    let _guard = PickerGuard;

    let mut snap = conversation();
    snap.active_messages = vec![
        msg(
            201,
            true,
            "My photo caption",
            Some(MessageAttachment::Photo {
                bytes: None,
                width: 640,
                height: 480,
                caption: "My photo caption".into(),
                downloading: false,
            }),
        ),
        msg(
            202,
            true,
            "",
            Some(MessageAttachment::Poll {
                poll_id: 99,
                question: "Favorite OS?".into(),
                question_entities: vec![],
                options: vec![],
                total_voters: 0,
                closed: false,
                public_voters: false,
                quiz: false,
                multiple_choice: false,
                creator: true,
                poll_hash: 0,
                solution: None,
                solution_entities: vec![],
            }),
        ),
    ];

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // 1. Outgoing sent photo offers Replace media directly in its action menu.
    assert!(robot.find_by_text("My photo caption").long_press());
    robot.wait_for_motion();
    robot
        .find_by_tag("msg-action-replace-media")
        .assert_exists();
    assert!(robot.find_by_tag("msg-action-replace-media").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReplaceMessageMedia(draft)
            if draft.chat == CHAT
                && draft.message_id == 201
                && draft.caption.is_none()
                && draft.kind == AttachmentKind::Media
                && draft.file_name == "updated.png"
                && draft.mime_type == "image/png"
                && draft.bytes == [0x89, b'P', b'N', b'G', 7, 7, 7, 7]
    )));

    // 2. Entering Edit mode on the same photo exposes Replace media in the edit banner and
    //    passes the current composer caption along with the replacement file.
    commands.borrow_mut().clear();
    assert!(robot.find_by_text("My photo caption").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Edit").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("edit-banner-replace-media")
        .assert_exists();
    assert!(robot.find_by_tag("edit-banner-replace-media").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReplaceMessageMedia(draft)
            if draft.chat == CHAT
                && draft.message_id == 201
                && draft.caption.as_deref() == Some("My photo caption")
                && draft.file_name == "updated.png"
    )));

    // 3. Non-replaceable poll attachment hides Replace media from its action menu.
    assert!(robot.find_by_text("Favorite OS?").long_press());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("msg-action-replace-media").exists());
}

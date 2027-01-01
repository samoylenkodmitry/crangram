//! A file must be reviewed before it can be saved under a shortcut.
use std::rc::Rc;

use crangram_client::QuickReplyAction as Action;
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};

struct MenuPicker(Option<&'static [u8]>);
impl FilePicker for MenuPicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        let picked = self.0;
        Box::pin(async move {
            Ok(picked.map(|data| {
                let mut meta = ContentMetadata::named("menu.pdf");
                meta.mime_type = Some("application/pdf".into());
                BytesContent::new(meta, data.to_vec()).handle()
            }))
        })
    }
    fn pick_folder(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        clear_platform_file_picker();
    }
}

#[test]
fn quick_reply_document_has_an_explicit_save_and_a_removable_preview() {
    let (mut robot, commands) = super::quick_editor();
    let _guard = Guard;
    set_platform_file_picker(Rc::new(MenuPicker(Some(b"menu"))));
    assert!(robot.find_by_tag("quick-file-pick").click());
    robot.wait_for_motion();
    robot.find_by_text("Add menu.pdf to /hours").assert_exists();
    assert!(robot.find_by_tag("quick-file-pick").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quick-file-name").exists());
    assert!(robot.find_by_tag("quick-file-pick").click());
    robot.wait_for_motion();
    assert_eq!(commands.borrow().as_slice(), &[Action::Load]);
    assert!(robot.find_by_tag("quick-reply-save").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().as_slice(),
        &[
            Action::Load,
            Action::SaveFile {
                name: "hours".into(),
                file_name: "menu.pdf".into(),
                mime_type: "application/pdf".into(),
                caption: String::new(),
                bytes: b"menu".to_vec()
            }
        ]
    );
}

#[test]
fn quick_reply_picker_cancellation_or_empty_content_never_saves() {
    let (mut robot, commands) = super::quick_editor();
    let _guard = Guard;
    set_platform_file_picker(Rc::new(MenuPicker(None)));
    assert!(robot.find_by_tag("quick-file-pick").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quick-file-name").exists());
    set_platform_file_picker(Rc::new(MenuPicker(Some(&[]))));
    assert!(robot.find_by_tag("quick-file-pick").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("quick-reply-save").click());
    robot.wait_for_motion();
    robot.find_by_tag("quick-file-error").assert_exists();
    assert_eq!(commands.borrow().as_slice(), &[Action::Load]);
}

#[test]
fn quick_reply_owner_can_cancel_then_remove_one_attachment() {
    use crangram_client::{ClientCommand, QuickReplyStatus, ReplyPart};
    let (mut snap, mut review) = super::shortcut_review();
    let mut parts = review.parts.to_vec();
    parts.push(ReplyPart {
        id: 12,
        text: "Menu".into(),
        media: Some("menu.pdf".into()),
    });
    review.parts = parts.into();
    review.shortcut.count = 2;
    let state = &mut snap.self_extended_profile.quick_replies;
    state.entries = vec![review.shortcut.clone()].into();
    state.status = QuickReplyStatus::Review(review.clone());
    let commands = Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = super::render(snap, move |cmd| {
        if let ClientCommand::QuickReply(action) = cmd {
            sink.borrow_mut().push(action);
        }
    });
    super::support::open_settings(&mut robot);
    super::tap_setting(&mut robot, "settings-quick-replies");
    for tag in [
        "quick-part-remove-12",
        "quick-part-cancel-12",
        "quick-part-remove-12",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert_eq!(commands.borrow().as_slice(), &[Action::Load]);
    assert!(robot.find_by_tag("quick-part-confirm-12").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().as_slice(),
        &[Action::Load, Action::RemovePart { review, id: 12 }]
    );
}

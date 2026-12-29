//! Exercise both routes through the shared picker with the same content.
use std::{cell::RefCell, rc::Rc};

use crangram_client::{AttachmentKind, ClientCommand};
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};

use super::{CHAT, DRAFT, conversation_screen, editor_text};

struct JpegPicker;

impl FilePicker for JpegPicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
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
    set_platform_file_picker(Rc::new(JpegPicker));
    let _scope = PickerScope;
    for (label, expected) in [
        ("File", AttachmentKind::File),
        ("Photo", AttachmentKind::Media),
    ] {
        let choices = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&choices);
        let mut robot = conversation_screen(move |cmd| {
            if let ClientCommand::SendAttachment {
                chat,
                kind,
                file_name,
                mime_type,
                bytes,
                ..
            } = cmd
            {
                assert_eq!(chat, CHAT);
                assert_eq!(file_name, "cover.jpg");
                assert_eq!(mime_type, "image/jpeg");
                assert_eq!(bytes, b"original bytes");
                sink.borrow_mut().push(kind);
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

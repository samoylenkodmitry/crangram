//! Headless UI test for cutting a sticker out of a photo with a white outline inside the
//! Sticker Pack Creator (`README.md:513`).

#![cfg(feature = "preview")]

mod support;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

static PICKER_LOCK: Mutex<()> = Mutex::new(());

use crangram_client::{ClientCommand, MAX_STICKER_DIMENSION, RgbaImage, decode_png, encode_png};
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};
use support::{conversation, render};

struct FixedPhotoPicker {
    name: String,
    mime: String,
    bytes: Vec<u8>,
}

impl FilePicker for FixedPhotoPicker {
    fn pick_file(
        &self,
        _options: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        let mut meta = ContentMetadata::named(self.name.clone());
        meta.mime_type = Some(self.mime.clone());
        let bytes = self.bytes.clone();
        Box::pin(async move { Ok(Some(BytesContent::new(meta, bytes).handle())) })
    }

    fn pick_folder(
        &self,
        _options: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

fn sample_photo_png() -> Vec<u8> {
    // Deliberately smaller than 512px to verify Telegram's exact max(width, height) == 512 rule.
    let w = 80u32;
    let h = 60u32;
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let dx = x as i32 - 40;
            let dy = y as i32 - 30;
            let rgba = if dx * dx + dy * dy <= 16 * 16 {
                [220, 40, 60, 255]
            } else {
                [235, 238, 242, 255]
            };
            let i = ((y * w + x) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&rgba);
        }
    }
    encode_png(
        &RgbaImage {
            width: w,
            height: h,
            pixels,
        },
        6,
    )
    .expect("encode sample photo")
}

fn wait_for_cutout_ready(robot: &mut support::Robot) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        robot.advance_time(16_666_667);
        robot.wait_for_idle();
        if robot.find_by_tag("sticker-cutout-preview").exists()
            && !robot.find_by_tag("sticker-cutout-processing").exists()
        {
            return;
        }
        thread::yield_now();
    }
}

#[test]
fn sticker_creator_cuts_subject_out_of_photo_with_outline_and_exports_512px_transparent_png() {
    let _guard = PICKER_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let raw_png = sample_photo_png();
    set_platform_file_picker(Rc::new(FixedPhotoPicker {
        name: "portrait.png".into(),
        mime: "image/png".into(),
        bytes: raw_png.clone(),
    }));

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));

    // Open sticker picker -> Manage -> Create tab.
    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("expr-tab-stickers").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("sticker-manage-packs-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("pack-tab-create").click());
    robot.wait_for_motion();

    // Fill pack metadata and pick a small PNG photo.
    assert!(robot.find_by_tag("sticker-create-title-input").click());
    assert!(robot.shell_mut().on_paste("Cutout Pack"));
    assert!(robot.find_by_tag("sticker-create-short-input").click());
    assert!(robot.shell_mut().on_paste("cutout_pack_by_bot"));
    assert!(robot.find_by_tag("sticker-create-pick-file-btn").click());
    robot.wait_for_motion();

    // Enable photo cutout + medium white outline -> async coroflow task supplies preview + upload.
    robot.find_by_tag("sticker-cutout-panel").assert_exists();
    assert!(robot.find_by_tag("sticker-cutout-toggle").click());
    wait_for_cutout_ready(&mut robot);
    robot.find_by_tag("sticker-cutout-preview").assert_exists();
    let body = robot
        .find_by_tag("sticker-pack-scroll-body")
        .bounds()
        .expect("scroll body bounds");
    let scroll_x = body.x + body.width * 0.5;
    let scroll_y = body.y + body.height * 0.5;
    for _ in 0..8 {
        robot.mouse_move(scroll_x, scroll_y);
        robot.shell_mut().pointer_scrolled(0.0, -80.0);
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("sticker-cutout-outline-12").click());
    wait_for_cutout_ready(&mut robot);

    // Submit reuses the async cutout task's exact 512px transparent PNG output.
    for _ in 0..6 {
        robot.mouse_move(scroll_x, scroll_y);
        robot.shell_mut().pointer_scrolled(0.0, -80.0);
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("sticker-create-submit-btn").click());
    robot.wait_for_motion();
    clear_platform_file_picker();

    let draft = commands
        .borrow()
        .iter()
        .find_map(|cmd| match cmd {
            ClientCommand::CreateStickerPack(d) => Some(d.clone()),
            _ => None,
        })
        .expect("CreateStickerPack dispatched");
    assert_eq!(draft.title, "Cutout Pack");
    assert_ne!(draft.bytes, raw_png);
    let out = decode_png(&draft.bytes).expect("valid exported cutout PNG");
    // Telegram requires one side of every static sticker to equal 512 px.
    assert_eq!(out.width.max(out.height), MAX_STICKER_DIMENSION);
    assert!(out.width <= MAX_STICKER_DIMENSION && out.height <= MAX_STICKER_DIMENSION);
    // Exterior corner is cut out to alpha = 0 while center subject remains opaque.
    assert_eq!(out.pixels[3], 0);
    let center_idx = (((out.height / 2) * out.width + (out.width / 2)) * 4) as usize;
    assert_eq!(out.pixels[center_idx + 3], 255);
}

#[test]
fn sticker_creator_cuts_out_jpeg_photo_via_cranpose_image_loader() {
    let _guard = PICKER_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let raw_jpg = include_bytes!("../../crangram-client/tests/fixtures/sticker_photo.jpg").to_vec();
    set_platform_file_picker(Rc::new(FixedPhotoPicker {
        name: "portrait.jpg".into(),
        mime: "image/jpeg".into(),
        bytes: raw_jpg,
    }));

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("expr-tab-stickers").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("sticker-manage-packs-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("pack-tab-create").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("sticker-create-title-input").click());
    assert!(robot.shell_mut().on_paste("JPEG Cutout"));
    assert!(robot.find_by_tag("sticker-create-short-input").click());
    assert!(robot.shell_mut().on_paste("jpeg_cutout_by_bot"));
    assert!(robot.find_by_tag("sticker-create-pick-file-btn").click());
    robot.wait_for_motion();

    robot.find_by_tag("sticker-cutout-panel").assert_exists();
    assert!(robot.find_by_tag("sticker-cutout-toggle").click());
    wait_for_cutout_ready(&mut robot);
    robot.find_by_tag("sticker-cutout-preview").assert_exists();

    let body = robot
        .find_by_tag("sticker-pack-scroll-body")
        .bounds()
        .expect("scroll body bounds");
    let scroll_x = body.x + body.width * 0.5;
    let scroll_y = body.y + body.height * 0.5;
    for _ in 0..14 {
        robot.mouse_move(scroll_x, scroll_y);
        robot.shell_mut().pointer_scrolled(0.0, -80.0);
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("sticker-create-submit-btn").click());
    robot.wait_for_motion();
    clear_platform_file_picker();

    let draft = commands
        .borrow()
        .iter()
        .find_map(|cmd| match cmd {
            ClientCommand::CreateStickerPack(d) => Some(d.clone()),
            _ => None,
        })
        .expect("CreateStickerPack dispatched for JPEG photo");
    assert_eq!(draft.file_name, "portrait.png");
    let out = decode_png(&draft.bytes).expect("valid exported cutout PNG from JPEG");
    assert_eq!(out.width.max(out.height), MAX_STICKER_DIMENSION);
    assert_eq!(out.pixels[3], 0, "JPEG exterior background must be cut out");
    let center_idx = (((out.height / 2) * out.width + (out.width / 2)) * 4) as usize;
    assert_eq!(
        out.pixels[center_idx + 3],
        255,
        "JPEG center subject must remain opaque"
    );
}

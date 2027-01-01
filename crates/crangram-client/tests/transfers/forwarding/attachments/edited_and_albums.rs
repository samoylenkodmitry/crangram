//! The same captured quote passes through both multi-step composers.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use crangram_client::{
    ClientCommand, DraftReply, MediaEditSpec, MediaRotation, MediaSpoilerMode,
    client::DispatchFeedback,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{SendMultiMedia, SetTyping, UploadMedia},
            upload::SaveFilePart,
        },
    },
};

use super::{
    DEST_A, Reply, SendMedia, SignedIn, assert_passage, delete_original, empty_updates,
    input_peer_user_id, quote_server, restore_external_quote, selected_passage,
};
use crate::{
    album_composer::{album_upload, submit_photos},
    media_editor::edited_photo,
    support::photo,
};

fn edited(app: &mut SignedIn) -> ClientCommand {
    let spec = MediaEditSpec {
        rotation: MediaRotation::Deg90,
        spoiler: MediaSpoilerMode::Spoiler,
        ..MediaEditSpec::default()
    };
    let ClientCommand::SendEditedMedia { mut request, .. } = edited_photo(spec, 80, 40) else {
        panic!("photo")
    };
    request.reply = Some(DraftReply::External(selected_passage()));
    ClientCommand::SendEditedMedia {
        target: restore_external_quote(app),
        request,
    }
}

#[test]
fn a_rotated_photo_keeps_the_quote_spoiler_caption_and_text_draft() {
    let sent = Arc::new(Mutex::new(None));
    let record = Arc::clone(&sent);
    let mut app = quote_server(move |query| {
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(media) = SendMedia::from_bytes(query) {
            *record.lock().expect("send") = Some(media);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });
    let command = edited(&mut app);
    app.client.dispatch(command);
    assert!(app.tick_until(|_| sent.lock().expect("send").is_some()));
    let request = sent.lock().expect("send").take().expect("photo");
    assert_passage(request.reply_to.as_ref());
    assert_eq!(input_peer_user_id(&request.peer), Some(88));
    assert!(matches!(request.media, enums::InputMedia::UploadedPhoto(photo) if photo.spoiler));
    assert_eq!(request.message, "Draft");
    assert!(!request.clear_draft);
    assert_eq!(
        app.client.snapshot_ref().active_draft_external,
        Some(selected_passage())
    );
}

#[test]
fn a_quote_deleted_in_the_editor_keeps_the_photo_for_correction() {
    let mut app = quote_server(|query| {
        assert!(SaveFilePart::from_bytes(query).is_err());
        assert!(SendMedia::from_bytes(query).is_err());
        Reply::Silence
    });
    let command = edited(&mut app);
    delete_original(&mut app);
    assert_eq!(
        app.client.dispatch_with_feedback(command),
        DispatchFeedback::KeepDraft
    );
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|text| text.contains("quote"))
    );
}

fn open_album(app: &mut SignedIn) {
    let target = restore_external_quote(app);
    app.client.dispatch(ClientCommand::ComposeAlbum {
        target,
        reply: Some(DraftReply::External(selected_passage())),
    });
}

#[test]
fn one_external_reply_header_addresses_every_photo_in_the_album() {
    let sent = Arc::new(Mutex::new(None));
    let record = Arc::clone(&sent);
    let mut id = 0;
    let mut app = quote_server(move |query| {
        if let Ok(request) = SendMultiMedia::from_bytes(query) {
            let result = crate::album_composer::receipt(&request.multi_media);
            *record.lock().expect("send") = Some(request);
            return result;
        }
        album_upload(query, &mut id)
    });
    open_album(&mut app);
    submit_photos(&mut app, DEST_A);
    assert!(app.tick_until(|_| sent.lock().expect("send").is_some()));
    let request = sent.lock().expect("send").take().expect("album");
    assert_eq!(request.multi_media.len(), 2);
    assert_eq!(input_peer_user_id(&request.peer), Some(88));
    assert!(!request.clear_draft);
    assert_passage(request.reply_to.as_ref());
    assert_eq!(
        app.client.snapshot_ref().active_draft_external,
        Some(selected_passage())
    );
}

#[test]
fn deletion_during_album_upload_retains_the_items_until_explicitly_detached() {
    let held = Arc::new(AtomicBool::new(false));
    let block = Arc::clone(&held);
    let sent = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&sent);
    let mut id = 0;
    let mut app = quote_server(move |data| {
        if UploadMedia::from_bytes(data).is_ok() && id == 0 {
            id += 1;
            block.store(true, Ordering::SeqCst);
            return Reply::Hold;
        }
        if SetTyping::from_bytes(data).is_ok() && block.swap(false, Ordering::SeqCst) {
            return Reply::FlushOldestHeldResult(photo(1, 4).to_bytes());
        }
        if let Ok(request) = SendMultiMedia::from_bytes(data) {
            assert!(request.reply_to.is_none());
            assert_eq!(request.multi_media.len(), 2);
            seen.store(true, Ordering::SeqCst);
            return crate::album_composer::receipt(&request.multi_media);
        }
        album_upload(data, &mut id)
    });
    open_album(&mut app);
    submit_photos(&mut app, DEST_A);
    assert!(app.tick_until(|_| held.load(Ordering::SeqCst)));
    let detach = || ClientCommand::ClearAlbumReply {
        chat: DEST_A,
        reply: DraftReply::External(selected_passage()),
    };
    app.client.dispatch(detach());
    delete_original(&mut app);
    app.client.dispatch(ClientCommand::SendTyping(DEST_A));
    assert!(app.tick_until(|c| c.snapshot_ref().album_composer.error.is_some()));
    let state = &app.client.snapshot_ref().album_composer;
    assert!(state.error.as_deref().is_some_and(|e| e.contains("quote")));
    assert!(state.reply.is_some());
    assert_eq!(state.items.len(), 2);
    assert!(!sent.load(Ordering::SeqCst));
    app.client.dispatch(ClientCommand::SendAlbum);
    app.client.tick();
    assert!(!app.client.snapshot_ref().album_composer.sending);
    app.client.dispatch(detach());
    app.client.dispatch(ClientCommand::SendAlbum);
    assert!(app.tick_until(|_| sent.load(Ordering::SeqCst)));
}

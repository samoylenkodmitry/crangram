//! The owner can append a document without sending anything to the open chat.
use std::sync::{Arc, Mutex};

use crangram_tl::api::functions::upload::SaveFilePart;

use super::{
    Action, Reply, SignedIn, Status, TlDeserialize, TlSerialize, enums, list, lock, messages,
    request, types, updates, wait_for,
};

fn document(name: &str) -> Action {
    Action::SaveFile {
        name: name.into(),
        file_name: "menu.pdf".into(),
        mime_type: "application/pdf".into(),
        bytes: b"menu".to_vec(),
        caption: "**Prices**".into(),
    }
}

#[test]
fn original_document_and_caption_are_bound_to_a_single_reviewed_shortcut() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&log);
    let mut app = SignedIn::new(move |query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return list();
        }
        if messages::CheckQuickReplyShortcut::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(part) = SaveFilePart::from_bytes(query) {
            assert_eq!(part.bytes.as_slice(), b"menu");
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = messages::SendMedia::from_bytes(query) {
            lock(&captured).push(req);
            return updates();
        }
        Reply::Silence
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::Ready);
    for name in ["hours", "menu"] {
        request(&mut app, Action::Prepare(name.into()));
        wait_for(&mut app, Status::Compose(name.into()));
        request(&mut app, document("different"));
        request(&mut app, document(name));
        request(&mut app, document(name));
        wait_for(&mut app, Status::Saved);
    }
    let log = lock(&log);
    assert_eq!(log.len(), 2);
    for req in &*log {
        assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
        assert!(req.reply_to.is_none() && req.send_as.is_none() && !req.clear_draft);
        assert_eq!(req.message, "Prices");
        assert!(matches!(
            req.entities.as_deref(),
            Some([enums::MessageEntity::Bold(_)])
        ));
        let enums::InputMedia::UploadedDocument(file) = &req.media else {
            panic!("original document")
        };
        assert_eq!(file.mime_type, "application/pdf");
        assert!(file.force_file);
        assert!(file.attributes.iter().any(
            |v| matches!(v,enums::DocumentAttribute::Filename(attr) if attr.file_name=="menu.pdf")
        ));
    }
    assert!(
        matches!(&log[0].quick_reply_shortcut,Some(enums::InputQuickReplyShortcut::Id(s)) if s.shortcut_id==9)
    );
    assert!(
        matches!(&log[1].quick_reply_shortcut,Some(enums::InputQuickReplyShortcut::InputQuickReplyShortcut(s)) if s.shortcut=="menu")
    );
}

#[test]
fn upload_failure_or_remote_deletion_cannot_fall_back_to_a_chat_send() {
    for deleted in [false, true] {
        let mut app = SignedIn::new(move |query| {
            if messages::GetQuickReplies::from_bytes(query).is_ok() {
                return list();
            }
            if messages::CheckQuickReplyShortcut::from_bytes(query).is_ok() {
                return Reply::Result(true.to_bytes());
            }
            if SaveFilePart::from_bytes(query).is_ok() {
                return Reply::Result(deleted.to_bytes());
            }
            assert!(messages::SendMedia::from_bytes(query).is_err());
            Reply::Silence
        });
        request(&mut app, Action::Load);
        wait_for(&mut app, Status::Ready);
        request(&mut app, Action::Prepare("hours".into()));
        wait_for(&mut app, Status::Compose("hours".into()));
        request(&mut app, document("hours"));
        wait_for(&mut app, Status::Uploading);
        if deleted {
            app.deliver(
                types::UpdateShort {
                    update: enums::Update::DeleteQuickReply(types::UpdateDeleteQuickReply {
                        shortcut_id: 9,
                    }),
                    date: 11,
                }
                .to_bytes(),
            );
        }
        wait_for(&mut app, Status::RefreshRequired);
        request(&mut app, Action::Load);
        wait_for(&mut app, Status::Ready);
    }
}

#[test]
fn only_the_chosen_part_of_a_current_review_can_be_removed() {
    use crangram_client::ShortcutId;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&sent);
    let mut app = SignedIn::new(move |query| {
        if messages::GetQuickReplies::from_bytes(query).is_ok() {
            return list();
        }
        if messages::GetQuickReplyMessages::from_bytes(query).is_ok() {
            return Reply::Result(super::parts().to_bytes());
        }
        if let Ok(req) = messages::DeleteQuickReplyMessages::from_bytes(query) {
            lock(&captured).push((req.shortcut_id, req.id));
            return updates();
        }
        assert!(messages::DeleteQuickReplyShortcut::from_bytes(query).is_err());
        Reply::Silence
    });
    request(&mut app, Action::Load);
    wait_for(&mut app, Status::Ready);
    request(&mut app, Action::Inspect(ShortcutId(9)));
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.quick_replies.status,
        Status::Review(_)
    )));
    let Status::Review(review) = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .quick_replies
        .status
        .clone()
    else {
        panic!("review")
    };
    let mut stale = review.clone();
    stale.shortcut.name = "old".into();
    request(
        &mut app,
        Action::RemovePart {
            review: stale,
            id: 24,
        },
    );
    request(
        &mut app,
        Action::RemovePart {
            review: review.clone(),
            id: 25,
        },
    );
    let remove = Action::RemovePart { review, id: 24 };
    request(&mut app, remove.clone());
    request(&mut app, remove);
    wait_for(&mut app, Status::Saved);
    assert_eq!(&*lock(&sent), &[(9, vec![24])]);
}

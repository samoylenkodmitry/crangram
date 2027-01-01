//! Real invoice messages and upload.getWebFile requests on the in-memory transport.

use crangram_client::{
    ClientCommand, InvoicePhotoState, MessageAttachment, TelegramClient, media::DOWNLOAD_PART_BYTES,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{help, messages, payments, upload::GetWebFile},
        types,
    },
};

use super::{
    checkout::offer,
    location_contact::config_with_venue_bot,
    paid_media::preview,
    support::{CHAT, Reply, SignedIn},
};

const URL: &str = "https://seller.invalid/picture?key=private%2Fproduct";

fn illustrated(size: i32) -> types::messages::Messages {
    let mut history = types::messages::Messages::from_bytes(&offer("USD")).expect("history");
    let enums::Message::Message(item) = &mut history.messages[0] else {
        panic!("message")
    };
    let Some(enums::MessageMedia::Invoice(invoice)) = &mut item.media else {
        panic!("invoice")
    };
    invoice.photo = Some(enums::WebDocument::WebDocument(Box::new(
        types::WebDocument {
            url: URL.into(),
            access_hash: 82361,
            size,
            mime_type: "image/png".into(),
            attributes: vec![],
        },
    )));
    invoice.extended_media = Some(Box::new(preview(Some(65), b"preview")));
    history
}

fn product(c: &TelegramClient) -> &InvoicePhotoState {
    let Some(MessageAttachment::IllustratedInvoice {
        photo: Some(photo),
        delivery: Some(crangram_client::InvoiceDelivery::Locked(locked)),
        subtitle,
        ..
    }) = &c.snapshot_ref().active_messages[0].attachment
    else {
        panic!("illustrated invoice")
    };
    assert!(subtitle.contains("1.25 USD"));
    assert_eq!(locked.description, "Video · 1:05 · 800 × 600");
    assert_eq!(
        &**locked.thumbnail.as_ref().expect("public preview"),
        b"preview"
    );
    assert!(photo.direct_url().is_none());
    assert!(!format!("{photo:?}").contains("private"));
    assert!(c.snapshot_ref().bot_chat.checkout.is_none());
    photo.state()
}

fn web_part(size: i32, bytes: Vec<u8>) -> Vec<u8> {
    types::upload::WebFile {
        size,
        mime_type: "image/png".into(),
        file_type: enums::storage::FileType::FilePng(types::storage::FilePng),
        mtime: 1,
        bytes,
    }
    .to_bytes()
}

fn server(size: i32, mut reply: impl FnMut(GetWebFile) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if help::GetConfig::from_bytes(query).is_ok() {
            return Reply::Result(config_with_venue_bot(None));
        }
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(illustrated(size).to_bytes());
        }
        if let Ok(req) = GetWebFile::from_bytes(query) {
            assert!(
                matches!(&req.location,enums::InputWebFileLocation::InputWebFileLocation(l) if l.url==URL && l.access_hash==82361)
            );
            return reply(req);
        }
        assert!(payments::GetPaymentForm::from_bytes(query).is_err());
        assert!(payments::SendPaymentForm::from_bytes(query).is_err());
        assert!(payments::SendStarsForm::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    assert_eq!(product(&app.client), &InvoicePhotoState::Available);
    app
}

fn load(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::LoadInvoicePhoto {
        chat: CHAT,
        source: 7,
    });
}

#[test]
fn invoice_photo_uses_the_telegram_proxy_and_keeps_the_locked_preview_and_price() {
    let size = DOWNLOAD_PART_BYTES + 1;
    let mut offsets = [0, DOWNLOAD_PART_BYTES].into_iter();
    let mut app = server(size, move |req| {
        assert_eq!(Some(req.offset), offsets.next());
        assert_eq!(req.limit, DOWNLOAD_PART_BYTES);
        let data = if req.offset == 0 {
            vec![8; DOWNLOAD_PART_BYTES as usize]
        } else {
            vec![9]
        };
        Reply::Result(web_part(size, data))
    });
    load(&mut app);
    load(&mut app);
    assert!(app.tick_until(|c|matches!(product(c),InvoicePhotoState::Loaded(bytes) if bytes.len()==size as usize && bytes.last()==Some(&9))));
}

#[test]
fn a_wrong_length_or_a_short_part_requires_a_fresh_request() {
    let mut parts = [
        web_part(2, vec![1, 2]),
        web_part(3, vec![1]),
        web_part(3, vec![1, 2, 3]),
    ]
    .into_iter();
    let mut app = server(3, move |req| {
        assert_eq!(req.offset, 0);
        Reply::Result(parts.next().expect("explicit attempts only"))
    });
    for _ in 0..2 {
        load(&mut app);
        app.client.tick();
        assert!(app.tick_until(|c| product(c) == &InvoicePhotoState::Retry));
    }
    load(&mut app);
    assert!(
        app.tick_until(
            |c| matches!(product(c),InvoicePhotoState::Loaded(bytes) if **bytes==[1,2,3])
        )
    );
}

#[test]
fn an_edited_invoice_rejects_the_previous_product_image() {
    let mut app = server(3, |_| {
        let mut replacement = illustrated(5).messages.remove(0);
        let enums::Message::Message(m) = &mut replacement else {
            panic!("message")
        };
        m.edit_date = Some(m.date + 1);
        let changed = types::UpdateShort {
            update: enums::Update::EditMessage(types::UpdateEditMessage {
                message: replacement,
                pts: 1,
                pts_count: 1,
            }),
            date: 10,
        };
        Reply::UpdateAndResult(changed.to_bytes(), web_part(3, vec![1, 2, 3]))
    });
    load(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages[0].edited));
    assert_eq!(product(&app.client), &InvoicePhotoState::Available);
}

#[test]
fn only_telegram_delivery_opens_the_original_and_stops_another_purchase() {
    use crangram_client::{InvoiceDelivery, PaidPhoto, PaidPhotoState};

    use super::{
        paid_media::full_item,
        support::{file, file_part},
    };
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(illustrated(3).to_bytes());
        }
        if let Some((id, _, _)) = file_part(query) {
            assert_eq!(id, 7);
            return file(vec![9; 128]);
        }
        assert!(payments::GetPaymentForm::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    let event = |update| types::UpdateShort { update, date: 10 }.to_bytes();
    app.deliver(event(full_item(78, 7)));
    assert_eq!(product(&app.client), &InvoicePhotoState::Available);
    app.deliver(event(full_item(77, 7)));
    let view = app.client.snapshot_ref();
    assert!(view.bot_inline_keyboards.is_empty());
    let row = &view.active_messages[0];
    assert!(row.protected && !row.can_save_attachment());
    let Some(MessageAttachment::IllustratedInvoice {
        title,
        delivery: Some(InvoiceDelivery::Received(album)),
        photo: Some(_),
        ..
    }) = &row.attachment
    else {
        panic!("missing original")
    };
    assert_eq!(title, "Guide");
    let photo = PaidPhoto::new(album.pages()[0].key);
    app.client.dispatch(ClientCommand::ReviewInvoice {
        chat: CHAT,
        source: 7,
    });
    app.client
        .dispatch(ClientCommand::OpenPaidPhoto(photo.clone()));
    assert!(app.tick_until(
        |_| matches!(photo.state().value(),PaidPhotoState::Ready(bytes) if *bytes==[9;128])
    ));
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
}

#[test]
fn only_explicit_https_no_proxy_photos_offer_a_direct_link() {
    use crangram_client::InvoicePhoto;
    let direct = |url: &str| {
        InvoicePhoto::from_document(&enums::WebDocument::NoProxy(Box::new(
            types::WebDocumentNoProxy {
                url: url.into(),
                size: 42,
                mime_type: "image/jpeg".into(),
                attributes: vec![],
            },
        )))
    };
    assert_eq!(direct(URL).expect("seller link").direct_url(), Some(URL));
    for url in [
        "file:///tmp/test",
        "http://example.invalid/image",
        "https://user@host.invalid/",
        "https://",
    ] {
        assert!(direct(url).is_none());
    }
}

#[test]
fn missing_web_file_routes_never_fall_back_to_the_home_dc_or_the_seller() {
    let mut app = SignedIn::new(|query| {
        if help::GetConfig::from_bytes(query).is_ok() {
            let mut cfg =
                types::Config::from_bytes(&config_with_venue_bot(None)).expect("server config");
            cfg.webfile_dc_id = 0;
            return Reply::Result(cfg.to_bytes());
        }
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(illustrated(3).to_bytes());
        }
        assert!(GetWebFile::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    load(&mut app);
    assert!(app.tick_until(|c| product(c) == &InvoicePhotoState::Retry));
}

#[test]
fn a_receipt_loaded_from_history_keeps_the_delivered_photo_and_receipt_action() {
    use crangram_client::{InlineButtonAction, InvoiceDelivery};

    use super::support::photo;
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            let mut history = illustrated(3);
            let enums::Message::Message(m) = &mut history.messages[0] else {
                panic!("message")
            };
            let Some(enums::MessageMedia::Invoice(i)) = &mut m.media else {
                panic!("invoice")
            };
            i.receipt_msg_id = Some(22);
            i.extended_media = Some(Box::new(enums::MessageExtendedMedia::MessageExtendedMedia(
                Box::new(types::MessageExtendedMedia {
                    media: Box::new(photo(81, 128)),
                }),
            )));
            return Reply::Result(history.to_bytes());
        }
        assert!(payments::GetPaymentForm::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    let view = app.client.snapshot_ref();
    assert_eq!(
        view.bot_inline_keyboards[0].1.rows[0][0].action,
        InlineButtonAction::Receipt(22)
    );
    assert!(matches!(&view.active_messages[0].attachment,
        Some(MessageAttachment::IllustratedInvoice{badge,delivery:Some(InvoiceDelivery::Received(files)),..}) if badge=="TEST RECEIPT" && files.pages().len()==1));
}

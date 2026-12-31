//! Integration tests for media MIME sniffing and voice playback speed normalization.

use std::collections::HashMap;

use crangram_client::{
    media::{DownloadTarget, normalize_voice_speed},
    model::{ChatId, ChatMessage, DeliveryState, MessageAttachment, TextStyleKind},
    storage::{message_media_cache_key, sniff_media_mime},
    updates::{extract_chat_message, message_preview},
};
use crangram_tl::api::{enums, types};

#[test]
fn sniff_media_mime_identifies_containers_from_magic_bytes() {
    assert_eq!(
        sniff_media_mime(b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00", "clip.bin"),
        "video/mp4"
    );
    assert_eq!(
        sniff_media_mime(b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00", "track.bin"),
        "audio/mp4"
    );
    assert_eq!(
        sniff_media_mime(&[0x1a, 0x45, 0xdf, 0xa3, 0x9f], "anim.bin"),
        "video/webm"
    );
    assert_eq!(sniff_media_mime(b"OggS\x00\x02", "note.bin"), "audio/ogg");
    assert_eq!(sniff_media_mime(b"fLaC\x00\x00", "lossless"), "audio/flac");
    assert_eq!(
        sniff_media_mime(b"RIFF\x24\x00\x00\x00WAVE", "clip"),
        "audio/wav"
    );
    assert_eq!(sniff_media_mime(b"ID3\x04\x00\x00", "song"), "audio/mpeg");
    assert_eq!(sniff_media_mime(b"GIF89a\x01\x00", "anim"), "image/gif");
    assert_eq!(sniff_media_mime(b"unknown", "podcast.mp3"), "audio/mpeg");
    assert_eq!(sniff_media_mime(b"unknown", "voice.opus"), "audio/ogg");
}

#[test]
fn voice_speed_normalizes_to_supported_steps() {
    assert_eq!(normalize_voice_speed(0.5), 1.0);
    assert_eq!(normalize_voice_speed(1.0), 1.0);
    assert_eq!(normalize_voice_speed(1.5), 1.5);
    assert_eq!(normalize_voice_speed(2.0), 2.0);
    assert_eq!(normalize_voice_speed(3.5), 2.0);
    assert_eq!(normalize_voice_speed(f32::NAN), 1.0);
}

#[test]
fn message_media_cache_keys_distinguish_cloud_and_secret_chats() {
    assert_eq!(message_media_cache_key(ChatId::Secret(7), 99), "sec_7_99");
    let cloud = message_media_cache_key(ChatId::Channel(12345), 99);
    assert!(cloud.starts_with("cloud_"));
    assert!(cloud.ends_with("_99"));
}

fn bare_channel_message(id: i32) -> types::Message {
    types::Message {
        out: false,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: true,
        from_scheduled: false,
        legacy: false,
        edit_hide: false,
        pinned: false,
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        id,
        from_id: None,
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::Channel(types::PeerChannel { channel_id: 777 }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        guestchat_via_from: None,
        reply_to: None,
        date: 1_750_000_000,
        message: String::new(),
        media: None,
        reply_markup: None,
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id: None,
        reactions: None,
        restriction_reason: None,
        ttl_period: None,
        quick_reply_shortcut_id: None,
        effect: None,
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        rich_message: None,
    }
}

fn photo_with_cached_size(cached_bytes: &[u8]) -> enums::MessageMedia {
    enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: 500,
            access_hash: 99,
            file_reference: vec![1],
            date: 1_750_000_000,
            sizes: vec![
                enums::PhotoSize::PhotoCachedSize(Box::new(types::PhotoCachedSize {
                    r#type: "s".to_owned(),
                    w: 90,
                    h: 90,
                    bytes: cached_bytes.to_vec(),
                })),
                enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                    r#type: "y".to_owned(),
                    w: 1280,
                    h: 960,
                    size: 95_000,
                })),
            ],
            video_sizes: None,
            dc_id: 2,
        }))),
        ttl_seconds: None,
        video: None,
    })
}

fn paid_post(
    media: Vec<enums::MessageExtendedMedia>,
) -> crangram_client::updates::ExtractedMessage {
    let mut post = bare_channel_message(71);
    post.message = "Caption".into();
    post.media = Some(enums::MessageMedia::PaidMedia(
        types::MessageMediaPaidMedia {
            stars_amount: 1,
            extended_media: media,
        },
    ));
    extract_chat_message(
        &enums::Message::Message(Box::new(post)),
        &HashMap::new(),
        &HashMap::new(),
        1_750_000_100,
    )
    .expect("paid post")
}

fn paid_photo() -> enums::MessageExtendedMedia {
    enums::MessageExtendedMedia::MessageExtendedMedia(Box::new(types::MessageExtendedMedia {
        media: Box::new(photo_with_cached_size(&[1, 2, 3])),
    }))
}

#[test]
fn a_locked_video_reveals_only_the_price_and_preview_metadata() {
    let preview =
        enums::MessageExtendedMedia::Preview(Box::new(types::MessageExtendedMediaPreview {
            w: Some(1280),
            h: Some(720),
            video_duration: Some(65),
            thumb: None,
        }));
    let post = paid_post(vec![preview.clone()]);
    assert!(post.auto_download.is_none() && post.deferred_download.is_none());
    let Some(MessageAttachment::PaidPreview { price, items }) = post.message.attachment else {
        panic!("paid preview")
    };
    assert_eq!(price, "1 Star");
    assert_eq!(items.len(), 1);
    assert!(items[0].thumbnail.is_none());
    assert_eq!(items[0].description, "Video · 1:05 · 1280 × 720");
    let mixed = paid_post(vec![paid_photo(), preview]);
    assert!(mixed.auto_download.is_none() && mixed.deferred_download.is_none());
    assert!(
        matches!(mixed.message.attachment, Some(MessageAttachment::InfoCard{badge,..}) if badge=="LOCKED")
    );
}

#[test]
fn stripped_album_thumbnails_do_not_request_original_files_or_reuse_a_neighbor() {
    let tile = |bytes| {
        enums::MessageExtendedMedia::Preview(Box::new(types::MessageExtendedMediaPreview {
            w: None,
            h: None,
            video_duration: None,
            thumb: Some(enums::PhotoSize::PhotoStrippedSize(
                types::PhotoStrippedSize {
                    r#type: "i".into(),
                    bytes,
                },
            )),
        }))
    };
    let post = paid_post(vec![tile(vec![1, 16, 16, 0, 0]), tile(vec![1, 16])]);
    assert!(post.auto_download.is_none() && post.deferred_download.is_none());
    assert!(post.message.protected);
    let Some(MessageAttachment::PaidPreview { items, .. }) = post.message.attachment else {
        panic!("album previews")
    };
    assert_eq!(items.len(), 2);
    let image = items[0].thumbnail.as_ref().expect("expanded preview");
    assert!(image.starts_with(&[0xff, 0xd8]) && image.ends_with(&[0xff, 0xd9]));
    assert!(items[1].thumbnail.is_none());
}

#[test]
fn a_timed_photo_in_a_paid_wrapper_cannot_create_a_persistent_download() {
    let mut media = photo_with_cached_size(&[1, 2, 3]);
    let enums::MessageMedia::Photo(ref mut photo) = media else {
        panic!("photo")
    };
    photo.ttl_seconds = Some(10);
    let post = paid_post(vec![enums::MessageExtendedMedia::MessageExtendedMedia(
        Box::new(types::MessageExtendedMedia {
            media: Box::new(media),
        }),
    )]);
    assert!(post.auto_download.is_none() && post.deferred_download.is_none());
    assert!(matches!(
        post.message.attachment,
        Some(MessageAttachment::InfoCard { .. })
    ));
}

#[test]
fn telegram_supplied_full_paid_photo_uses_the_viewer_and_retains_content_protection() {
    let post = paid_post(vec![paid_photo()]);
    assert!(post.message.protected && post.own_protected);
    assert!(matches!(
        post.message.attachment,
        Some(MessageAttachment::Photo {
            width: 1280,
            height: 960,
            ..
        })
    ));
    assert_eq!(post.message.text, "Caption");
    assert!(post.auto_download.is_some());
}

#[test]
fn photo_cached_size_populates_inline_photo_and_sticker_previews() {
    let cached_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x11, 0x22, 0x33];

    let mut photo_msg = bare_channel_message(10);
    photo_msg.media = Some(photo_with_cached_size(&cached_bytes));
    let extracted_photo = extract_chat_message(
        &enums::Message::Message(Box::new(photo_msg)),
        &HashMap::new(),
        &HashMap::new(),
        1_750_000_100,
    )
    .expect("photo extracted");
    match extracted_photo.message.attachment {
        Some(MessageAttachment::Photo {
            bytes: Some(bytes),
            width,
            height,
            ..
        }) => {
            assert_eq!(bytes.as_slice(), cached_bytes.as_slice());
            assert_eq!((width, height), (1280, 960));
        }
        other => panic!("expected Photo with cached preview, got {other:?}"),
    }

    let mut sticker_msg = bare_channel_message(11);
    sticker_msg.media = Some(enums::MessageMedia::Document(Box::new(
        types::MessageMediaDocument {
            nopremium: false,
            spoiler: false,
            video: false,
            round: false,
            voice: false,
            document: Some(enums::Document::Document(Box::new(types::Document {
                id: 600,
                access_hash: 42,
                file_reference: vec![2],
                date: 1_750_000_000,
                mime_type: "video/webm".to_owned(),
                size: 40_000,
                thumbs: Some(vec![enums::PhotoSize::PhotoCachedSize(Box::new(
                    types::PhotoCachedSize {
                        r#type: "m".to_owned(),
                        w: 128,
                        h: 128,
                        bytes: cached_bytes.clone(),
                    },
                ))]),
                video_thumbs: None,
                dc_id: 2,
                attributes: vec![enums::DocumentAttribute::Sticker(
                    types::DocumentAttributeSticker {
                        mask: false,
                        alt: "⛄".to_owned(),
                        stickerset: enums::InputStickerSet::Empty(types::InputStickerSetEmpty),
                        mask_coords: None,
                    },
                )],
            }))),
            alt_documents: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        },
    )));
    let extracted_sticker = extract_chat_message(
        &enums::Message::Message(Box::new(sticker_msg)),
        &HashMap::new(),
        &HashMap::new(),
        1_750_000_100,
    )
    .expect("sticker extracted");
    match extracted_sticker.message.attachment {
        Some(MessageAttachment::Sticker {
            alt,
            animated,
            bytes: Some(bytes),
        }) => {
            assert_eq!(alt, "⛄");
            assert!(animated, "video/webm sticker must be marked animated");
            assert_eq!(bytes.as_slice(), cached_bytes.as_slice());
        }
        other => panic!("expected animated Sticker with cached thumb, got {other:?}"),
    }
}

#[test]
fn video_cover_populates_video_thumbnail_and_download() {
    let cover_bytes = vec![0xFF, 0xD8, 0xFF, 0xD9];
    let mut video_msg = bare_channel_message(12);
    video_msg.media = Some(enums::MessageMedia::Document(Box::new(
        types::MessageMediaDocument {
            nopremium: false,
            spoiler: false,
            video: true,
            round: false,
            voice: false,
            document: Some(enums::Document::Document(Box::new(types::Document {
                id: 700,
                access_hash: 77,
                file_reference: vec![3],
                date: 1_750_000_000,
                mime_type: "video/mp4".to_owned(),
                size: 5_000_000,
                thumbs: None,
                video_thumbs: None,
                dc_id: 2,
                attributes: vec![enums::DocumentAttribute::Video(Box::new(
                    types::DocumentAttributeVideo {
                        round_message: false,
                        supports_streaming: true,
                        nosound: false,
                        duration: 14.0,
                        w: 1920,
                        h: 1080,
                        preload_prefix_size: None,
                        video_start_ts: None,
                        video_codec: None,
                    },
                ))],
            }))),
            alt_documents: None,
            video_cover: Some(enums::Photo::Photo(Box::new(types::Photo {
                has_stickers: false,
                id: 701,
                access_hash: 78,
                file_reference: vec![4],
                date: 1_750_000_000,
                sizes: vec![
                    enums::PhotoSize::PhotoCachedSize(Box::new(types::PhotoCachedSize {
                        r#type: "m".to_owned(),
                        w: 320,
                        h: 180,
                        bytes: cover_bytes.clone(),
                    })),
                    enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                        r#type: "x".to_owned(),
                        w: 1280,
                        h: 720,
                        size: 55_000,
                    })),
                ],
                video_sizes: None,
                dc_id: 2,
            }))),
            video_timestamp: None,
            ttl_seconds: None,
        },
    )));
    let paid = paid_post(vec![enums::MessageExtendedMedia::MessageExtendedMedia(
        Box::new(types::MessageExtendedMedia {
            media: Box::new(video_msg.media.clone().expect("full video")),
        }),
    )]);
    assert!(paid.message.protected);
    assert!(matches!(
        paid.message.attachment,
        Some(MessageAttachment::Video { .. })
    ));
    assert!(matches!(
        paid.deferred_download,
        Some(DownloadTarget::CloudDocument { .. })
    ));
    let extracted = extract_chat_message(
        &enums::Message::Message(Box::new(video_msg)),
        &HashMap::new(),
        &HashMap::new(),
        1_750_000_100,
    )
    .expect("video extracted");
    match extracted.message.attachment {
        Some(MessageAttachment::Video {
            thumb_bytes: Some(bytes),
            ..
        }) => assert_eq!(bytes.as_slice(), cover_bytes.as_slice()),
        other => panic!("expected Video with cover thumb bytes, got {other:?}"),
    }
    assert!(matches!(
        extracted.auto_download,
        Some(DownloadTarget::CloudPhoto { photo_id: 701, .. })
    ));
}

#[test]
fn rich_message_extracts_text_spans_and_embedded_photo_when_plain_text_empty() {
    let mut msg = bare_channel_message(13);
    msg.rich_message = Some(types::RichMessage {
        rtl: false,
        part: false,
        blocks: vec![
            enums::PageBlock::Title(types::PageBlockTitle {
                text: enums::RichText::TextPlain(types::TextPlain {
                    text: "Serbia Guide".to_owned(),
                }),
            }),
            enums::PageBlock::Paragraph(types::PageBlockParagraph {
                text: enums::RichText::TextUrl(Box::new(types::TextUrl {
                    text: Box::new(enums::RichText::TextPlain(types::TextPlain {
                        text: "Portal".to_owned(),
                    })),
                    url: "https://welcometoserbia.gov.rs".to_owned(),
                    webpage_id: 0,
                })),
            }),
        ],
        photos: vec![enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: 801,
            access_hash: 88,
            file_reference: vec![5],
            date: 1_750_000_000,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "x".to_owned(),
                w: 800,
                h: 600,
                size: 40_000,
            }))],
            video_sizes: None,
            dc_id: 2,
        }))],
        documents: Vec::new(),
    });
    let extracted = extract_chat_message(
        &enums::Message::Message(Box::new(msg)),
        &HashMap::new(),
        &HashMap::new(),
        1_750_000_100,
    )
    .expect("rich message extracted");
    assert_eq!(extracted.message.text, "Serbia Guide\nPortal");
    assert!(extracted.message.entities.iter().any(
        |s| matches!(&s.kind, TextStyleKind::Link(u) if u == "https://welcometoserbia.gov.rs")
    ));
    assert!(matches!(
        extracted.message.attachment,
        Some(MessageAttachment::Photo {
            width: 800,
            height: 600,
            ..
        })
    ));
}

#[test]
fn message_preview_skips_leading_blank_lines() {
    let msg = ChatMessage {
        id: 1,
        sender_id: None,
        sender_name: "Channel".into(),
        outgoing: false,
        text: "\n   \nBreaking headline\nSecond line".into(),
        entities: Vec::new(),
        date: 1_750_000_000,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        protected: false,
        comments: None,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    assert_eq!(message_preview(&msg), "Breaking headline");
}

fn invoice_preview(
    currency: &str,
    total_amount: i64,
    test: bool,
    receipt: Option<i32>,
) -> (String, String) {
    let mut item = bare_channel_message(42);
    item.media = Some(enums::MessageMedia::Invoice(Box::new(
        types::MessageMediaInvoice {
            title: "Notebook".into(),
            description: "Hardcover".into(),
            currency: currency.into(),
            total_amount,
            receipt_msg_id: receipt,
            shipping_address_requested: true,
            test,
            photo: None,
            start_param: String::new(),
            extended_media: None,
        },
    )));
    let extracted = extract_chat_message(
        &enums::Message::Message(Box::new(item)),
        &HashMap::new(),
        &HashMap::new(),
        1_750_000_100,
    )
    .expect("invoice preview");
    let Some(MessageAttachment::InfoCard {
        badge,
        title,
        subtitle,
    }) = extracted.message.attachment
    else {
        panic!("missing invoice");
    };
    assert_eq!(title, "Notebook");
    assert!(subtitle.contains("Hardcover"));
    (badge, subtitle)
}

#[test]
fn invoice_prices_use_the_currency_exponent_and_preserve_integer_precision() {
    for (currency, amount, expected) in [
        ("USD", 145, "1.45 USD"),
        ("JPY", 145, "145 JPY"),
        ("BHD", 145, "0.145 BHD"),
        ("EUR", i64::MAX, "92233720368547758.07 EUR"),
        ("XTR", 1, "1 Star"),
        ("XTR", 12, "12 Stars"),
    ] {
        let (badge, detail) = invoice_preview(currency, amount, false, None);
        assert_eq!(badge, "INVOICE");
        assert!(detail.starts_with(expected), "{detail}");
        assert!(detail.contains("Shipping address requested"));
    }
}

#[test]
fn invoice_preview_marks_test_mode_and_receipts_and_refuses_ambiguous_prices() {
    assert_eq!(invoice_preview("USD", 100, true, None).0, "TEST INVOICE");
    assert_eq!(invoice_preview("USD", 100, false, Some(25)).0, "RECEIPT");
    assert_eq!(
        invoice_preview("USD", 100, true, Some(25)).0,
        "TEST RECEIPT"
    );
    for (currency, amount) in [("ZZZ", 100), ("USD", -1), ("USD\nEUR", 100)] {
        let (_, detail) = invoice_preview(currency, amount, false, None);
        assert!(detail.starts_with("Price unavailable"), "{detail}");
    }
}

fn receipt_text(action: enums::MessageAction) -> String {
    let message = enums::Message::Service(Box::new(types::MessageService {
        out: false,
        mentioned: false,
        media_unread: false,
        reactions_are_possible: false,
        silent: false,
        post: false,
        legacy: false,
        id: 13,
        from_id: None,
        peer_id: bare_channel_message(13).peer_id,
        saved_peer_id: None,
        reply_to: None,
        date: 1,
        action,
        reactions: None,
        ttl_period: None,
    }));
    extract_chat_message(&message, &HashMap::new(), &HashMap::new(), 1)
        .expect("service receipt")
        .message
        .text
}

#[test]
fn invoice_receipts_show_the_amount_without_exposing_payload_or_charge_identifiers() {
    for (recurring_init, recurring_used, label) in [
        (false, false, "Payment sent"),
        (true, false, "Subscription started"),
        (false, true, "Subscription renewed"),
    ] {
        let payment =
            enums::MessageAction::PaymentSent(Box::new(types::MessageActionPaymentSent {
                recurring_init,
                recurring_used,
                currency: "XTR".into(),
                total_amount: 12,
                invoice_slug: Some("private".into()),
                subscription_until_date: None,
            }));
        assert_eq!(receipt_text(payment), format!("{label} · 12 Stars"));
    }
    let charge = types::PaymentCharge {
        id: "private".into(),
        provider_charge_id: "private".into(),
    };
    let refund =
        enums::MessageAction::PaymentRefunded(Box::new(types::MessageActionPaymentRefunded {
            currency: "USD".into(),
            total_amount: 145,
            peer: bare_channel_message(14).peer_id,
            payload: Some(b"private".to_vec()),
            charge,
        }));
    assert_eq!(receipt_text(refund), "Payment refunded · 1.45 USD");
}

#[test]
fn premium_and_star_gift_messages_omit_private_codes_and_payment_references() {
    let gift = enums::MessageAction::GiftCode(Box::new(types::MessageActionGiftCode {
        via_giveaway: true,
        unclaimed: false,
        boost_peer: None,
        days: 90,
        slug: "private-code".into(),
        currency: Some("USD".into()),
        amount: Some(1234),
        crypto_currency: None,
        crypto_amount: None,
        message: Some(types::TextWithEntities {
            text: "Congratulations".into(),
            entities: vec![],
        }),
    }));
    assert_eq!(
        receipt_text(gift),
        "Premium giveaway · 90 days\nCongratulations"
    );
    let stars = enums::MessageAction::GiftStars(Box::new(types::MessageActionGiftStars {
        currency: "USD".into(),
        amount: 143,
        stars: 37,
        crypto_currency: None,
        crypto_amount: None,
        transaction_id: Some("private".into()),
    }));
    assert_eq!(receipt_text(stars), "Gift · 37 Stars");
    let premium = enums::MessageAction::GiftPremium(Box::new(types::MessageActionGiftPremium {
        currency: "USD".into(),
        amount: 100,
        days: 1,
        crypto_currency: None,
        crypto_amount: None,
        message: Some(types::TextWithEntities {
            text: "private".into(),
            entities: vec![enums::MessageEntity::Spoiler(types::MessageEntitySpoiler {
                offset: 0,
                length: 7,
            })],
        }),
    }));
    assert_eq!(receipt_text(premium), "Premium gift · 1 day");
}

#[test]
fn giveaway_results_distinguish_unclaimed_prizes() {
    let results = enums::MessageAction::GiveawayResults(types::MessageActionGiveawayResults {
        stars: true,
        winners_count: 2,
        unclaimed_count: 1,
    });
    assert_eq!(
        receipt_text(results),
        "Stars giveaway · 2 winners · 1 unclaimed"
    );
    let prize = enums::MessageAction::PrizeStars(Box::new(types::MessageActionPrizeStars {
        unclaimed: true,
        stars: 84,
        transaction_id: "private".into(),
        boost_peer: bare_channel_message(123).peer_id,
        giveaway_msg_id: 123,
    }));
    assert_eq!(receipt_text(prize), "Unclaimed prize · 84 Stars");
}

fn collectible() -> enums::StarGift {
    enums::StarGift::Unique(Box::new(types::StarGiftUnique {
        require_premium: false,
        resale_ton_only: false,
        theme_available: false,
        burned: false,
        crafted: false,
        onchain_sale: false,
        fixed_sale: false,
        my_sale: false,
        offer_min_amount: None,
        fee_bps: None,
        id: 45,
        gift_id: 12,
        title: "Tulip".into(),
        slug: "private-slug".into(),
        num: 16,
        owner_id: None,
        owner_name: Some("private".into()),
        owner_address: Some("private-wallet".into()),
        attributes: vec![],
        availability_issued: 52,
        availability_total: 81,
        gift_address: Some("private-address".into()),
        resell_amount: None,
        released_by: None,
        value_amount: None,
        value_currency: None,
        value_usd_amount: None,
        theme_peer: None,
        peer_color: None,
        host_id: None,
        offer_min_stars: None,
        craft_chance_permille: None,
    }))
}

#[test]
fn collectible_receipts_show_the_number_and_prioritize_a_refund_over_a_transfer() {
    for (refunded, expected) in [
        (false, "Collectible transferred · Tulip #16"),
        (true, "Collectible refunded · Tulip #16"),
    ] {
        let action = types::MessageActionStarGiftUnique {
            upgrade: false,
            transferred: true,
            saved: false,
            refunded,
            prepaid_upgrade: false,
            assigned: false,
            from_offer: false,
            craft: false,
            name_hidden: true,
            gift: collectible(),
            can_export_at: None,
            transfer_stars: None,
            from_id: None,
            peer: None,
            saved_id: None,
            resale_amount: None,
            can_transfer_at: None,
            can_resell_at: None,
            drop_original_details_stars: None,
            can_craft_at: None,
            message: None,
        };
        assert_eq!(
            receipt_text(enums::MessageAction::StarGiftUnique(Box::new(action))),
            expected
        );
    }
    let offer = types::MessageActionStarGiftPurchaseOfferDeclined {
        expired: true,
        gift: collectible(),
        price: enums::StarsAmount::StarsAmount(types::StarsAmount {
            amount: 15,
            nanos: 0,
        }),
    };
    assert_eq!(
        receipt_text(enums::MessageAction::StarGiftPurchaseOfferDeclined(offer)),
        "Gift offer expired · Tulip #16"
    );
}

#[test]
fn service_messages_keep_combined_topic_changes_and_conference_state() {
    let action = types::MessageActionTopicEdit {
        title: Some("Events".into()),
        closed: Some(false),
        hidden: Some(true),
        icon_emoji_id: None,
    };
    assert_eq!(
        receipt_text(enums::MessageAction::TopicEdit(Box::new(action))),
        "Topic renamed to “Events” · Reopened · Hidden"
    );
    let call = types::MessageActionConferenceCall {
        missed: false,
        active: false,
        video: true,
        call_id: 789,
        duration: Some(85),
        other_participants: None,
    };
    assert_eq!(
        receipt_text(enums::MessageAction::ConferenceCall(call)),
        "Group video call ended (1:25)"
    );
}

#[test]
fn service_updates_show_the_refund_and_keep_app_and_wallet_data_private() {
    let refund = types::MessageActionPaidMessagesRefunded {
        count: 2,
        stars: 100,
    };
    assert_eq!(
        receipt_text(enums::MessageAction::PaidMessagesRefunded(refund)),
        "2 paid messages refunded · 100 Stars"
    );
    let request = types::MessageActionWebViewDataSentMe {
        text: "button".into(),
        data: "private".into(),
    };
    assert_eq!(
        receipt_text(enums::MessageAction::WebViewDataSentMe(request)),
        "Received Mini App data"
    );
    let wallet = types::MessageActionWalletTonConnectRequest {
        accepted: false,
        declined: true,
        session_id: 789,
        expires: 123,
        topic: Some("private".into()),
        trace_id: Some("private".into()),
        dapp_name: None,
    };
    assert_eq!(
        receipt_text(enums::MessageAction::WalletTonConnectRequest(Box::new(
            wallet
        ))),
        "Wallet connection declined"
    );
}

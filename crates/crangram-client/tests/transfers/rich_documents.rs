//! End-to-end client tests for inline rich documents (`messages.getRichMessage`),
//! rich Markdown sending & editing (`InputRichMessageMarkdown`), editable message
//! inline buttons (`replyInlineMarkup`), rich bot text fallbacks, and
//! `MessageEntity::FormattedDate` entities (`B07`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, EditableButtonKind, EditableButtonStyle, EditableMessageButton,
    FormattedDateFormat, LinkPreview, RichDocumentDraft, TextStyleKind, format_formatted_date,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{CHAT, Reply, SignedIn};

fn chat_peer() -> enums::Peer {
    match CHAT {
        crangram_client::ChatId::User(user_id) => enums::Peer::User(types::PeerUser { user_id }),
        crangram_client::ChatId::Group(chat_id) => enums::Peer::Chat(types::PeerChat { chat_id }),
        crangram_client::ChatId::Channel(channel_id) => {
            enums::Peer::Channel(types::PeerChannel { channel_id })
        }
        crangram_client::ChatId::Secret(id) => enums::Peer::User(types::PeerUser {
            user_id: i64::from(id),
        }),
    }
}

fn sample_rich_message(part: bool, body: &str) -> types::RichMessage {
    types::RichMessage {
        rtl: false,
        part,
        blocks: vec![
            enums::PageBlock::Heading1(types::PageBlockHeading1 {
                text: enums::RichText::TextPlain(types::TextPlain {
                    text: "Release Plan".into(),
                }),
            }),
            enums::PageBlock::Paragraph(types::PageBlockParagraph {
                text: enums::RichText::TextConcat(types::TextConcat {
                    texts: vec![
                        enums::RichText::TextPlain(types::TextPlain {
                            text: format!("{body} "),
                        }),
                        enums::RichText::TextDate(Box::new(types::TextDate {
                            relative: false,
                            short_time: true,
                            long_time: false,
                            short_date: false,
                            long_date: true,
                            day_of_week: false,
                            text: Box::new(enums::RichText::TextPlain(types::TextPlain {
                                text: "Oct 10".into(),
                            })),
                            date: 1_760_100_000,
                        })),
                        enums::RichText::TextPlain(types::TextPlain { text: " ".into() }),
                        enums::RichText::TextButton(Box::new(types::TextButton {
                            text: Box::new(enums::RichText::TextPlain(types::TextPlain {
                                text: "Docs".into(),
                            })),
                            r#type: enums::InlineButtonType::Url(types::InlineButtonTypeUrl {
                                url: "https://docs.example.org".into(),
                            }),
                            style: Some(types::RichButtonStyle {
                                bg_primary: true,
                                bg_danger: false,
                                bg_success: false,
                                link: false,
                            }),
                        })),
                    ],
                }),
            }),
        ],
        photos: vec![],
        documents: vec![],
    }
}

fn plain_message(
    id: i32,
    text: &str,
    entities: Option<Vec<enums::MessageEntity>>,
    rich_message: Option<types::RichMessage>,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: true,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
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
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 5 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: chat_peer(),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        guestchat_via_from: None,
        reply_to: None,
        date: 1_760_000_000,
        message: text.into(),
        media: None,
        reply_markup: None,
        entities,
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
        rich_message,
    }))
}

#[test]
fn formatted_date_entities_decode_encode_and_preserve_on_edit() {
    let edited_entities = Arc::new(Mutex::new(Vec::<enums::MessageEntity>::new()));
    let edit_slot = Arc::clone(&edited_entities);

    let mut app = SignedIn::new(move |data| {
        if functions::messages::GetHistory::from_bytes(data).is_ok() {
            let msg = plain_message(
                41,
                "Ship on Launch Day!",
                Some(vec![enums::MessageEntity::FormattedDate(
                    types::MessageEntityFormattedDate {
                        relative: false,
                        short_time: true,
                        long_time: false,
                        short_date: false,
                        long_date: true,
                        day_of_week: true,
                        offset: 8,
                        length: 10,
                        date: 1_760_100_000,
                    },
                )]),
                None,
            );
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![msg],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(data) {
            *edit_slot.lock().expect("lock") = req.entities.unwrap_or_default();
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_050,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot().active_messages.is_empty()));
    let msg = &app.client.snapshot().active_messages[0];
    let date_span = msg
        .entities
        .iter()
        .find(|s| matches!(s.kind, TextStyleKind::FormattedDate { .. }))
        .expect("FormattedDate entity decoded");
    assert_eq!(&msg.text[date_span.start..date_span.end], "Launch Day");
    if let TextStyleKind::FormattedDate { date, format } = date_span.kind {
        assert_eq!(date, 1_760_100_000);
        assert!(format.long_date && format.short_time && format.day_of_week);
        let formatted = format_formatted_date(date, format, 1_760_000_000);
        assert!(formatted.contains("2025") || formatted.contains("UTC"));
        let rel = format_formatted_date(
            1_760_007_200,
            FormattedDateFormat {
                relative: true,
                ..FormattedDateFormat::default()
            },
            1_760_000_000,
        );
        assert_eq!(rel, "in 2h");
    }

    // Editing surrounding text must preserve the untouched FormattedDate entity.
    app.client.dispatch(ClientCommand::EditMessage {
        chat: CHAT,
        message_id: 41,
        text: "Updated: Ship on Launch Day!".into(),
        preview: LinkPreview::default(),
    });
    app.client.tick();
    assert!(app.tick_until(|_| !edited_entities.lock().expect("lock").is_empty()));
    let sent_entities = edited_entities.lock().expect("lock");
    assert!(sent_entities.iter().any(|e| matches!(
        e,
        enums::MessageEntity::FormattedDate(fd) if fd.date == 1_760_100_000 && fd.long_date
    )));
}

#[test]
fn partial_inline_rich_document_fetches_full_body_and_rich_bot_inline_fallback() {
    let mut app = SignedIn::new(move |data| {
        if functions::messages::GetHistory::from_bytes(data).is_ok() {
            let msg = plain_message(
                55,
                "",
                None,
                Some(sample_rich_message(true, "Short preview")),
            );
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![msg],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::GetRichMessage::from_bytes(data) {
            assert_eq!(req.id, 55);
            let full = plain_message(
                55,
                "",
                None,
                Some(sample_rich_message(false, "Full inline document body")),
            );
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![full],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if functions::contacts::ResolveUsername::from_bytes(data).is_ok() {
            let mut bot_user = super::member_directory::user(88_001);
            if let enums::User::User(ref mut u) = bot_user {
                u.bot = true;
                u.bot_info_version = Some(1);
                u.username = Some("docsbot".into());
            }
            return Reply::Result(
                types::contacts::ResolvedPeer {
                    peer: enums::Peer::User(types::PeerUser { user_id: 88_001 }),
                    chats: vec![],
                    users: vec![bot_user],
                }
                .to_bytes(),
            );
        }
        if functions::messages::GetInlineBotResults::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::BotResults {
                    gallery: false,
                    query_id: 901,
                    next_offset: None,
                    switch_pm: None,
                    switch_webview: None,
                    results: vec![enums::BotInlineResult::BotInlineResult(Box::new(
                        types::BotInlineResult {
                            id: "rich-res-1".into(),
                            r#type: "article".into(),
                            title: Some("Rich Bot Card".into()),
                            description: None,
                            url: None,
                            thumb: None,
                            content: None,
                            send_message: enums::BotInlineMessage::RichMessage(
                                types::BotInlineMessageRichMessage {
                                    reply_markup: None,
                                    rich_message: sample_rich_message(false, "Bot rich excerpt"),
                                },
                            ),
                        },
                    ))],
                    cache_time: 60,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot().rich_documents.active_chat_summaries.is_empty()));
    let summary = &app.client.snapshot().rich_documents.active_chat_summaries[0];
    assert_eq!(summary.message_id, 55);
    assert!(summary.is_partial);
    assert_eq!(summary.inline_buttons.len(), 1);
    assert_eq!(summary.inline_buttons[0].label, "Docs");

    app.client.dispatch(ClientCommand::OpenRichDocument {
        chat: CHAT,
        message_id: 55,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot()
            .rich_documents
            .open_reader
            .as_ref()
            .is_some_and(|r| !r.loading && !r.is_partial)
    }));
    let reader = app
        .client
        .snapshot()
        .rich_documents
        .open_reader
        .expect("reader");
    assert!(reader.text.contains("Full inline document body"));
    assert!(reader.entities.iter().any(|s| matches!(
        s.kind,
        TextStyleKind::FormattedDate {
            date: 1_760_100_000,
            ..
        }
    )));

    // Rich bot inline result without description falls back to extracted rich text.
    app.client.dispatch(ClientCommand::QueryInlineBot {
        chat: CHAT,
        bot_username: "docsbot".into(),
        query: "release".into(),
        offset: String::new(),
    });
    app.client.tick();
    assert!(
        app.tick_until(|c| !c.snapshot().bot_chat.inline_query.loading),
        "inline query stuck loading: {:?}",
        app.client.snapshot().bot_chat.inline_query
    );
    assert!(
        !app.client
            .snapshot()
            .bot_chat
            .inline_query
            .results
            .is_empty(),
        "inline query returned empty: {:?}",
        app.client.snapshot().bot_chat.inline_query
    );
    let bot_item = &app.client.snapshot().bot_chat.inline_query.results[0];
    let desc = bot_item.description.as_deref().unwrap_or("");
    assert!(
        desc.contains("Bot rich excerpt"),
        "expected rich bot fallback text, got: {desc}"
    );
}

#[test]
fn send_and_edit_rich_document_with_editable_buttons() {
    let seen_send = Arc::new(Mutex::new(None::<(String, bool, usize, bool)>));
    let seen_edit = Arc::new(Mutex::new(None::<(i32, String, usize)>));
    let send_slot = Arc::clone(&seen_send);
    let edit_slot = Arc::clone(&seen_edit);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::SendMessage::from_bytes(data) {
            let has_rich = matches!(
                req.rich_message,
                Some(enums::InputRichMessage::Markdown(ref m))
                    if m.rtl && m.markdown.contains("**Agenda**")
            );
            let btn_count = match req.reply_markup {
                Some(enums::ReplyMarkup::ReplyInlineMarkup(m)) => m.rows.len(),
                _ => 0,
            };
            let has_date = req.entities.as_ref().is_some_and(|ents| {
                ents.iter()
                    .any(|e| matches!(e, enums::MessageEntity::FormattedDate(_)))
            });
            *send_slot.lock().expect("lock") = Some((req.message, has_rich, btn_count, has_date));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_060,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(data) {
            let md = match req.rich_message {
                Some(enums::InputRichMessage::Markdown(m)) => m.markdown,
                _ => String::new(),
            };
            let btn_count = match req.reply_markup {
                Some(enums::ReplyMarkup::ReplyInlineMarkup(m)) => m.rows.len(),
                _ => 0,
            };
            *edit_slot.lock().expect("lock") = Some((req.id, md, btn_count));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_070,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::OpenRichComposer {
        chat: CHAT,
        edit_message_id: None,
    });
    app.client.tick();
    assert!(app.client.snapshot().rich_documents.composer.is_some());

    app.client
        .dispatch(ClientCommand::SendRichDocument(RichDocumentDraft {
            chat: CHAT,
            markdown:
                "**Agenda** on [Friday](tg://date?unix=1760100000&flags=long_date,short_time)"
                    .into(),
            rtl: true,
            buttons: vec![
                EditableMessageButton {
                    label: "Open Notes".into(),
                    kind: EditableButtonKind::Url("https://notes.example.org".into()),
                    style: EditableButtonStyle::Primary,
                },
                EditableMessageButton {
                    label: "Copy Code".into(),
                    kind: EditableButtonKind::CopyText("CRAN-2026".into()),
                    style: EditableButtonStyle::Success,
                },
            ],
        }));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().rich_documents.composer.is_none()));
    let (fallback, has_rich, btn_count, has_date) = seen_send
        .lock()
        .expect("lock")
        .clone()
        .expect("send recorded");
    assert!(fallback.contains("Agenda on Friday"));
    assert!(has_rich);
    assert_eq!(btn_count, 2);
    assert!(has_date);

    app.client.dispatch(ClientCommand::EditRichDocument {
        chat: CHAT,
        message_id: 77,
        draft: RichDocumentDraft {
            chat: CHAT,
            markdown: "**Updated Agenda**".into(),
            rtl: false,
            buttons: vec![EditableMessageButton {
                label: "Release Notes".into(),
                kind: EditableButtonKind::Url("https://notes.example.org/v2".into()),
                style: EditableButtonStyle::Danger,
            }],
        },
    });
    app.client.tick();
    assert!(app.tick_until(|_| seen_edit.lock().expect("lock").is_some()));
    let (edited_id, edited_md, edited_btns) = seen_edit
        .lock()
        .expect("lock")
        .clone()
        .expect("edit recorded");
    assert_eq!(edited_id, 77);
    assert_eq!(edited_md, "**Updated Agenda**");
    assert_eq!(edited_btns, 1);
}

#[test]
fn media_spoilers_custom_emoji_and_private_outbox_read_date_round_trip() {
    use crangram_client::MessageAttachment;

    let read_date_hits = Arc::new(Mutex::new(Vec::<i32>::new()));
    let read_date_srv = Arc::clone(&read_date_hits);
    let edits = Arc::new(Mutex::new(Vec::new()));
    let sent_edits = Arc::clone(&edits);

    let mut app = SignedIn::new(move |data| {
        if functions::messages::GetHistory::from_bytes(data).is_ok() {
            let mut photo_msg = plain_message(
                81,
                "Surprise ⭐ photo",
                Some(vec![enums::MessageEntity::CustomEmoji(
                    types::MessageEntityCustomEmoji {
                        offset: 9,
                        length: 1,
                        document_id: 5_368_324_170_671_202_286,
                    },
                )]),
                None,
            );
            if let enums::Message::Message(ref mut m) = photo_msg {
                m.media = Some(enums::MessageMedia::Photo(types::MessageMediaPhoto {
                    spoiler: true,
                    live_photo: false,
                    photo: Some(enums::Photo::Photo(Box::new(types::Photo {
                        has_stickers: false,
                        id: 90_001,
                        access_hash: 111,
                        file_reference: vec![1, 2, 3],
                        date: 1_760_000_000,
                        sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                            r#type: "m".into(),
                            w: 640,
                            h: 480,
                            size: 1024,
                        }))],
                        video_sizes: None,
                        dc_id: 2,
                    }))),
                    video: None,
                    ttl_seconds: None,
                }));
            }
            let mut video_msg = plain_message(82, "Spoiler video", None, None);
            if let enums::Message::Message(ref mut m) = video_msg {
                m.media = Some(enums::MessageMedia::Document(Box::new(
                    types::MessageMediaDocument {
                        nopremium: false,
                        spoiler: true,
                        video: true,
                        round: false,
                        voice: false,
                        document: Some(enums::Document::Document(Box::new(types::Document {
                            id: 90_002,
                            access_hash: 222,
                            file_reference: vec![4, 5, 6],
                            date: 1_760_000_001,
                            mime_type: "video/mp4".into(),
                            size: 8_192,
                            thumbs: None,
                            video_thumbs: None,
                            dc_id: 2,
                            attributes: vec![
                                enums::DocumentAttribute::Video(Box::new(
                                    types::DocumentAttributeVideo {
                                        round_message: false,
                                        supports_streaming: true,
                                        nosound: false,
                                        duration: 9.0,
                                        w: 1280,
                                        h: 720,
                                        preload_prefix_size: None,
                                        video_start_ts: None,
                                        video_codec: None,
                                    },
                                )),
                                enums::DocumentAttribute::Filename(
                                    types::DocumentAttributeFilename {
                                        file_name: "clip.mp4".into(),
                                    },
                                ),
                            ],
                        }))),
                        alt_documents: None,
                        video_cover: None,
                        video_timestamp: None,
                        ttl_seconds: None,
                    },
                )));
            }
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![photo_msg, video_msg],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(data) {
            sent_edits.lock().expect("edits").push(req);
            return Reply::Silence;
        }
        if let Ok(req) = functions::messages::GetOutboxReadDate::from_bytes(data) {
            read_date_srv.lock().expect("lock").push(req.msg_id);
            return Reply::Result(
                types::OutboxReadDate {
                    date: 1_760_000_999,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() >= 2));
    let snap = app.client.snapshot();
    let photo = snap
        .active_messages
        .iter()
        .find(|m| m.id == 81)
        .expect("photo message");
    assert!(
        matches!(
            photo.attachment,
            Some(MessageAttachment::Photo { spoiler: true, .. })
        ),
        "MessageMediaPhoto.spoiler must decode to Photo {{ spoiler: true }}"
    );
    assert!(
        photo.entities.iter().any(|span| matches!(
            span.kind,
            TextStyleKind::CustomEmoji {
                document_id: 5_368_324_170_671_202_286
            }
        )),
        "MessageEntityCustomEmoji must decode to TextStyleKind::CustomEmoji"
    );

    let video = snap
        .active_messages
        .iter()
        .find(|m| m.id == 82)
        .expect("video message");
    assert!(
        matches!(
            video.attachment,
            Some(MessageAttachment::Video { spoiler: true, .. })
        ),
        "MessageMediaDocument.spoiler must decode to Video {{ spoiler: true }}"
    );

    // 1:1 private chat read-date query dispatches messages.getOutboxReadDate and populates readers.
    app.client.dispatch(ClientCommand::LoadMessageReadBy {
        chat: CHAT,
        message_id: 81,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .message_read_by
            .as_ref()
            .is_some_and(|r| !r.loading && !r.readers.is_empty())
    }));
    assert_eq!(read_date_hits.lock().expect("lock").as_slice(), &[81]);
    let read_by = app
        .client
        .snapshot()
        .message_read_by
        .expect("read_by state");
    assert_eq!(read_by.readers.len(), 1);
    assert_eq!(read_by.readers[0].user_id, 77);
    assert!(
        !read_by.readers[0].read_time_label.is_empty(),
        "1:1 outbox read timestamp must populate a formatted read time label"
    );

    app.client.dispatch(ClientCommand::EditMessage {
        chat: CHAT,
        message_id: 81,
        text: "🌙 Surprise ⭐ photo".into(),
        preview: LinkPreview::default(),
    });
    assert!(app.tick_until(|_| !edits.lock().expect("sent edits").is_empty()));
    let sent = edits.lock().expect("edited caption");
    assert!(matches!(sent[0].entities.as_deref(),
        Some([enums::MessageEntity::CustomEmoji(emoji)])
            if (emoji.offset, emoji.length, emoji.document_id) == (12, 1, 5_368_324_170_671_202_286)
    ));
}

//! Outgoing and incoming link cards against the in-memory data center.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand, LinkPreview, MessageAttachment, PreviewLayout, PreviewSize, SendDeliveryMode,
    parse_markdown, preview_links,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::support::{CHAT, Reply, SignedIn, history};

const URL: &str = "https://guide.example/plan";

fn selected() -> LinkPreview {
    LinkPreview::Selected {
        url: URL.into(),
        layout: PreviewLayout {
            above: true,
            size: PreviewSize::Small,
        },
    }
}

#[test]
fn targets_follow_the_visible_order_and_skip_code_spoilers_and_duplicates() {
    let parsed = parse_markdown(
        "🦀 [https://label.example](https://guide.example/plan) \u{00ab}https://guide.example/plan\u{00bb} \x60https://code.example\x60 ||https://hidden.example|| and (https://two.example/a_(b)). t.me/project",
    );
    let links = preview_links(&parsed.text, &parsed.entities);
    assert_eq!(links, [URL, "https://two.example/a_(b)", "t.me/project"]);
    assert_eq!(selected().for_links(&links[1..]), LinkPreview::Automatic);
    assert!(preview_links("tg://resolve?domain=sample mailto:name@example.org", &[]).is_empty());
}

#[test]
fn selected_cards_keep_reply_silent_and_entities_while_removed_cards_disable_preview() {
    let count = Arc::new(AtomicUsize::new(0));
    let sink = Arc::clone(&count);
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = messages::SendMedia::from_bytes(data) {
            let enums::InputMedia::WebPage(page) = req.media else {
                panic!("expected link card")
            };
            assert_eq!(page.url, URL);
            assert!(page.optional && page.force_small_media && !page.force_large_media);
            assert!(req.invert_media && req.silent && req.clear_draft);
            assert_eq!(req.message, "🦀 Guide");
            assert!(
                matches!(req.reply_to,Some(enums::InputReplyTo::Message(r)) if r.reply_to_msg_id==7)
            );
            assert!(
                matches!(req.entities.as_deref(),Some([enums::MessageEntity::TextUrl(e)]) if e.url==URL && e.offset==3)
            );
            sink.fetch_or(1, Ordering::SeqCst);
        }
        if let Ok(req) = messages::SendMessage::from_bytes(data) {
            assert!(!req.invert_media);
            if req.message == URL {
                assert!(req.no_webpage);
                sink.fetch_or(2, Ordering::SeqCst);
            } else {
                assert!(!req.no_webpage);
                assert_eq!(req.message, "https://other.example");
                sink.fetch_or(4, Ordering::SeqCst);
            }
        }
        if let Ok(req) = messages::EditMessage::from_bytes(data) {
            assert!(req.invert_media && !req.no_webpage);
            assert!(
                matches!(req.media,Some(enums::InputMedia::WebPage(p)) if p.url==URL && p.force_small_media)
            );
            sink.fetch_or(8, Ordering::SeqCst);
        }
        Reply::Silence
    });
    for (body, preview) in [
        ("🦀 [Guide](https://guide.example/plan)", selected()),
        (URL, LinkPreview::Hidden),
        ("https://other.example", selected()),
    ] {
        let parsed = parse_markdown(body);
        app.client.dispatch(ClientCommand::SendText {
            chat: CHAT,
            text: parsed.text,
            entities: parsed.entities,
            reply_to_id: Some(7),
            quote: None,
            delivery_mode: SendDeliveryMode::Silent,
            preview,
        });
    }
    app.client.dispatch(ClientCommand::EditMessage {
        chat: CHAT,
        message_id: 7,
        text: URL.into(),
        preview: selected(),
    });
    assert!(app.tick_until(|_| count.load(Ordering::SeqCst) == 15));
}

fn webpage(id: i64) -> enums::WebPage {
    enums::WebPage::WebPage(Box::new(types::WebPage {
        id,
        hash: 1,
        has_large_media: true,
        video_cover_photo: false,
        url: URL.into(),
        display_url: URL.into(),
        title: Some("Travel planner".into()),
        r#type: None,
        site_name: None,
        description: None,
        photo: None,
        embed_url: None,
        embed_type: None,
        embed_width: None,
        embed_height: None,
        duration: None,
        author: None,
        document: None,
        cached_page: None,
        attributes: None,
    }))
}

fn pending_history() -> Vec<u8> {
    let pending = enums::MessageMedia::WebPage(types::MessageMediaWebPage {
        force_large_media: false,
        force_small_media: true,
        manual: true,
        safe: true,
        webpage: enums::WebPage::Pending(types::WebPagePending {
            id: 70,
            url: Some(URL.into()),
            date: 1,
        }),
    });
    let none = enums::MessageMedia::Empty(types::MessageMediaEmpty {});
    let mut response = types::messages::Messages::from_bytes(&history(&[(7, pending), (8, none)]))
        .expect("history");
    for msg in &mut response.messages {
        if let enums::Message::Message(m) = msg {
            m.invert_media = m.id == 7;
            m.message = URL.into();
        }
    }
    response.to_bytes()
}

#[test]
fn resolving_a_card_keeps_its_layout_and_never_adds_it_to_other_messages_with_that_url() {
    let mut app = SignedIn::new(move |data| {
        if messages::GetHistory::from_bytes(data).is_ok() {
            return Reply::Result(pending_history());
        }
        if messages::ToggleDialogPin::from_bytes(data).is_ok() {
            return Reply::Update(
                types::Updates {
                    updates: vec![70, 71]
                        .into_iter()
                        .map(|id| {
                            enums::Update::WebPage(types::UpdateWebPage {
                                webpage: webpage(id),
                                pts: 0,
                                pts_count: 0,
                            })
                        })
                        .collect(),
                    users: vec![],
                    chats: vec![],
                    date: 1,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    assert!(app.tick_until(
        |c| c.snapshot_ref().active_messages.iter().any(|m| matches!(
            &m.attachment,
            Some(MessageAttachment::WebPage { title: Some(_), .. })
        ))
    ));
    for msg in &app.client.snapshot_ref().active_messages {
        if msg.id == 7 {
            assert!(
                matches!(&msg.attachment,Some(MessageAttachment::WebPage{page_id:70,layout:PreviewLayout{above:true,size:PreviewSize::Small},title:Some(t),..}) if t=="Travel planner")
            );
        } else {
            assert!(msg.attachment.is_none());
        }
    }
}

#[test]
fn scheduling_a_chosen_preview_stays_out_of_the_live_timeline() {
    use crangram_client::{ScheduledSend, schedule_now, scheduled_timestamp};
    let now = schedule_now();
    let date = scheduled_timestamp(now + 3600, now).expect("valid schedule");
    let observed = Arc::new(AtomicUsize::new(0));
    let sink = Arc::clone(&observed);
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = messages::SendMedia::from_bytes(data) {
            assert_eq!(req.schedule_date, Some(date));
            assert!(matches!(req.media,enums::InputMedia::WebPage(card) if card.url==URL));
            sink.fetch_add(1, Ordering::SeqCst);
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::SendText {
        chat: CHAT,
        text: URL.into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: selected(),
        delivery_mode: SendDeliveryMode::Scheduled(date),
    });
    assert!(app.tick_until(|_| observed.load(Ordering::SeqCst) > 0));
    let snap = app.client.snapshot_ref();
    assert_eq!(snap.scheduled_send, ScheduledSend::Pending);
    assert!(snap.active_messages.is_empty());
}

#[test]
fn link_edits_keep_only_unchanged_labels_and_offsets() {
    let source = parse_markdown("[Guide](https://guide.example/plan) today");
    let mut after = parse_markdown("🦀 Guide today");
    after.preserve_links(&source.text, &source.entities);
    assert_eq!(preview_links(&after.text, &after.entities), [URL]);
    let mut replaced = parse_markdown("New today");
    replaced.preserve_links(&source.text, &source.entities);
    assert!(preview_links(&replaced.text, &replaced.entities).is_empty());
}

#[test]
fn an_empty_channel_result_removes_only_the_pending_card_and_keeps_the_message() {
    let mut app = SignedIn::new(move |data| {
        if messages::GetHistory::from_bytes(data).is_ok() {
            return Reply::Result(pending_history());
        }
        if messages::ToggleDialogPin::from_bytes(data).is_ok() {
            return Reply::Update(
                types::UpdateShort {
                    update: enums::Update::ChannelWebPage(Box::new(types::UpdateChannelWebPage {
                        channel_id: 40,
                        webpage: enums::WebPage::Empty(types::WebPageEmpty { id: 70, url: None }),
                        pts: 1,
                        pts_count: 1,
                    })),
                    date: 1,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|msg| msg.id == 7 && msg.attachment.is_some())
    }));
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|msg| msg.id == 7 && msg.attachment.is_none() && msg.text == URL)
    }));
}

fn preview_command(url: Option<&str>) -> ClientCommand {
    ClientCommand::PreviewLink {
        target: crangram_client::PreviewTarget::Chat(crangram_client::client::DraftTarget {
            chat: CHAT,
            topic_id: None,
        }),
        url: url.map(str::to_owned),
    }
}

fn card_reply(webpage: enums::WebPage) -> Vec<u8> {
    types::messages::WebPagePreview {
        media: enums::MessageMedia::WebPage(types::MessageMediaWebPage {
            force_large_media: false,
            force_small_media: false,
            manual: false,
            safe: true,
            webpage,
        }),
        users: Vec::new(),
        chats: Vec::new(),
    }
    .to_bytes()
}

fn card_update(webpage: enums::WebPage) -> Vec<u8> {
    types::Updates {
        updates: vec![enums::Update::WebPage(types::UpdateWebPage {
            webpage,
            pts: 0,
            pts_count: 0,
        })],
        users: Vec::new(),
        chats: Vec::new(),
        date: 1,
        seq: 0,
    }
    .to_bytes()
}

#[test]
fn composer_requests_only_one_cloud_url_and_resolves_a_pending_page_by_id() {
    use crangram_client::{CardContent, ChatId, PreviewTarget, client::DraftTarget};
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let mut app = SignedIn::new(move |query| {
        let Ok(req) = messages::GetWebPagePreview::from_bytes(query) else {
            return Reply::Silence;
        };
        assert_eq!(req.message, URL);
        assert!(req.entities.is_none());
        seen.fetch_add(1, Ordering::SeqCst);
        Reply::Result(card_reply(enums::WebPage::Pending(types::WebPagePending {
            id: 71,
            date: 1,
            url: None,
        })))
    });
    for (chat, topic_id) in [
        (ChatId::Secret(1), None),
        (ChatId::User(9), None),
        (CHAT, Some(5)),
    ] {
        app.client.dispatch(ClientCommand::PreviewLink {
            target: PreviewTarget::Chat(DraftTarget { chat, topic_id }),
            url: Some(URL.into()),
        });
        app.client.tick();
        assert!(app.client.snapshot_ref().composer_card.is_none());
    }
    for input in [
        "tg://resolve?domain=a",
        "prose https://example.org",
        "https://one.org https://two.org",
    ] {
        app.client.dispatch(preview_command(Some(input)));
        app.client.tick();
        assert!(app.client.snapshot_ref().composer_card.is_none());
    }
    app.client.dispatch(preview_command(Some(URL)));
    app.client.dispatch(preview_command(Some(URL)));
    app.client.tick();
    assert!(app.client.snapshot_ref().composer_card.is_some());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .composer_card
            .as_ref()
            .is_some_and(|card| card.content == CardContent::Pending(71))
    }));
    app.deliver(card_update(webpage(72)));
    assert_eq!(
        app.client
            .snapshot_ref()
            .composer_card
            .as_ref()
            .expect("pending")
            .content,
        CardContent::Pending(71)
    );
    app.deliver(card_update(webpage(71)));
    let card = app
        .client
        .snapshot_ref()
        .composer_card
        .as_ref()
        .expect("card");
    assert!(
        matches!(&card.content,CardContent::Ready(summary) if summary.title.as_deref()==Some("Travel planner") && summary.large_media)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    app.client.dispatch(preview_command(None));
    app.client.tick();
    assert!(app.client.snapshot_ref().composer_card.is_none());
}

#[test]
fn a_late_preview_cannot_replace_a_newer_selection_or_follow_the_author_to_another_chat() {
    use crangram_client::CardContent;
    const OTHER: &str = "https://other.example/story";
    let mut app = SignedIn::new(|query| {
        if let Ok(r) = messages::GetWebPagePreview::from_bytes(query) {
            if r.message == URL {
                return Reply::Hold;
            }
            assert_eq!(r.message, OTHER);
            return Reply::Result(card_reply(webpage(24)));
        }
        if messages::ToggleDialogPin::from_bytes(query).is_ok() {
            return Reply::FlushOldestHeldError(400, "WEBPAGE_CURL_FAILED".into());
        }
        Reply::Silence
    });
    app.client.dispatch(preview_command(Some(URL)));
    app.client.tick();
    app.client.dispatch(preview_command(Some(OTHER)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .composer_card
            .as_ref()
            .is_some_and(|card| matches!(card.content, CardContent::Ready(_)))
    }));
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    app.client.tick();
    let latest = app
        .client
        .snapshot_ref()
        .composer_card
        .as_ref()
        .expect("second");
    assert_eq!(latest.url, OTHER);
    assert!(matches!(latest.content, CardContent::Ready(_)));
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    assert!(app.client.snapshot_ref().composer_card.is_none());
}

#[test]
fn an_unavailable_link_can_retry_without_overwriting_the_draft_or_showing_a_global_error() {
    use crangram_client::CardContent;
    let mut first = true;
    let mut app = SignedIn::new(move |query| {
        if messages::GetWebPagePreview::from_bytes(query).is_err() {
            return Reply::Silence;
        }
        if std::mem::take(&mut first) {
            Reply::Error(400, "WEBPAGE_CURL_FAILED".into())
        } else {
            Reply::Result(card_reply(webpage(42)))
        }
    });
    app.client.dispatch(preview_command(Some(URL)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .composer_card
            .as_ref()
            .is_some_and(|card| card.content == CardContent::Unavailable)
    }));
    assert!(app.client.snapshot_ref().status_banner.is_none());
    app.client.dispatch(preview_command(Some(URL)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .composer_card
            .as_ref()
            .is_some_and(|card| matches!(card.content, CardContent::Ready(_)))
    }));
}

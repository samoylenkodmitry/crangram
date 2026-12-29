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

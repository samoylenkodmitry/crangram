//! Offline integration tests for Telegram Instant View (`WebPage.cached_page`,
//! `messages.getWebPage`, `B09`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, InstantViewBlock, InstantViewLinkTarget, MessageAttachment,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{GetDialogs, GetHistory, GetWebPage},
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, access_hash: i64, first: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
        deleted: false,
        bot: false,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        first_name: Some(first.into()),
        last_name: None,
        username: None,
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn sample_dialog(peer: enums::Peer, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
        top_message,
        read_inbox_max_id: top_message,
        read_outbox_max_id: top_message,
        unread_count: 0,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: types::PeerNotifySettings {
            show_previews: None,
            silent: None,
            mute_until: None,
            ios_sound: None,
            android_sound: None,
            other_sound: None,
            stories_muted: None,
            stories_hide_sender: None,
            stories_ios_sound: None,
            stories_android_sound: None,
            stories_other_sound: None,
        },
        pts: None,
        draft: None,
        folder_id: None,
        ttl_period: None,
    }))
}

fn plain(text: &str) -> enums::RichText {
    enums::RichText::TextPlain(types::TextPlain {
        text: text.to_owned(),
    })
}

fn empty_rt() -> enums::RichText {
    enums::RichText::TextEmpty(types::TextEmpty)
}

fn make_webpage(
    id: i64,
    url: &str,
    site: &str,
    title: &str,
    cached_page: Option<types::Page>,
) -> types::WebPage {
    types::WebPage {
        has_large_media: false,
        video_cover_photo: false,
        id,
        url: url.to_owned(),
        display_url: url.trim_start_matches("https://").to_owned(),
        hash: 42,
        r#type: Some("article".into()),
        site_name: Some(site.to_owned()),
        title: Some(title.to_owned()),
        description: Some("Article summary".into()),
        photo: None,
        embed_url: None,
        embed_type: None,
        embed_width: None,
        embed_height: None,
        duration: None,
        author: Some("Editorial".into()),
        document: None,
        cached_page,
        attributes: None,
    }
}

fn sample_article_page(url: &str, partial: bool) -> types::Page {
    let mut blocks = vec![
        enums::PageBlock::Kicker(types::PageBlockKicker {
            text: plain("ENGINEERING"),
        }),
        enums::PageBlock::Title(types::PageBlockTitle {
            text: plain("Instant View Architecture"),
        }),
        enums::PageBlock::Paragraph(types::PageBlockParagraph {
            text: enums::RichText::TextConcat(types::TextConcat {
                texts: vec![
                    plain("Read "),
                    enums::RichText::TextUrl(Box::new(types::TextUrl {
                        text: Box::new(plain("Deep Dive")),
                        url: format!("{url}#details"),
                        webpage_id: 0,
                    })),
                    plain(" or "),
                    enums::RichText::TextUrl(Box::new(types::TextUrl {
                        text: Box::new(plain("Part Two")),
                        url: "https://example.org/part-two".into(),
                        webpage_id: 702,
                    })),
                ],
            }),
        }),
        enums::PageBlock::Anchor(types::PageBlockAnchor {
            name: "details".into(),
        }),
        enums::PageBlock::Details(types::PageBlockDetails {
            open: false,
            title: plain("Benchmark methodology"),
            blocks: vec![enums::PageBlock::Paragraph(types::PageBlockParagraph {
                text: plain("Measured offline in deterministic memory."),
            })],
        }),
        enums::PageBlock::OrderedList(types::PageBlockOrderedList {
            reversed: false,
            start: Some(1),
            r#type: None,
            items: vec![enums::PageListOrderedItem::Text(Box::new(
                types::PageListOrderedItemText {
                    checkbox: false,
                    checked: false,
                    num: None,
                    text: plain("Parse TL PageBlock tree"),
                    value: None,
                    r#type: None,
                },
            ))],
        }),
        enums::PageBlock::Table(types::PageBlockTable {
            bordered: true,
            striped: true,
            compact: false,
            title: plain("Timings"),
            rows: vec![types::PageTableRow {
                cells: vec![
                    types::PageTableCell {
                        header: true,
                        align_center: false,
                        align_right: false,
                        valign_middle: false,
                        valign_bottom: false,
                        text: Some(plain("Stage")),
                        colspan: None,
                        rowspan: None,
                    },
                    types::PageTableCell {
                        header: true,
                        align_center: false,
                        align_right: false,
                        valign_middle: false,
                        valign_bottom: false,
                        text: Some(plain("Cost")),
                        colspan: None,
                        rowspan: None,
                    },
                ],
            }],
        }),
        enums::PageBlock::RelatedArticles(types::PageBlockRelatedArticles {
            title: plain("Up Next"),
            articles: vec![types::PageRelatedArticle {
                url: "https://example.org/part-two".into(),
                webpage_id: 702,
                title: Some("Part Two: Zero-Copy UI".into()),
                description: Some("Follow-up article".into()),
                photo_id: None,
                author: Some("Alice".into()),
                published_date: Some(1_700_000_000),
            }],
        }),
    ];
    if !partial {
        blocks.push(enums::PageBlock::Paragraph(types::PageBlockParagraph {
            text: plain("Hydrated full body paragraph."),
        }));
        blocks.push(enums::PageBlock::Unsupported(types::PageBlockUnsupported));
    }
    types::Page {
        part: partial,
        rtl: false,
        v2: true,
        url: url.to_owned(),
        blocks,
        photos: vec![],
        documents: vec![],
        views: Some(1234),
    }
}

fn webpage_message(id: i32, peer: enums::Peer, wp: types::WebPage) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: false,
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
        from_id: Some(peer.clone()),
        guestchat_via_from: None,
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: wp.url.clone(),
        media: Some(enums::MessageMedia::WebPage(types::MessageMediaWebPage {
            force_large_media: false,
            force_small_media: false,
            manual: false,
            safe: true,
            webpage: enums::WebPage::WebPage(Box::new(wp)),
        })),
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
    }))
}

#[test]
fn instant_view_caches_from_history_hydrates_partial_navigates_related_and_handles_anchors() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 701 });
    let fetched_urls = Arc::new(Mutex::new(Vec::<String>::new()));
    let fetched_srv = Arc::clone(&fetched_urls);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(alice_peer.clone(), 10)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(701, 2001, "Alice")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let partial_wp = make_webpage(
                701,
                "https://example.org/part-one",
                "Example Blog",
                "Instant View Architecture",
                Some(sample_article_page("https://example.org/part-one", true)),
            );
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![webpage_message(10, alice_peer.clone(), partial_wp)],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(701, 2001, "Alice")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = GetWebPage::from_bytes(query) {
            lock(&fetched_srv).push(req.url.clone());
            let wp = if req.url == "https://example.org/part-one" {
                make_webpage(
                    701,
                    "https://example.org/part-one",
                    "Example Blog",
                    "Instant View Architecture",
                    Some(sample_article_page("https://example.org/part-one", false)),
                )
            } else {
                // Canonical URL redirects to /canonical-part-two to verify alias caching.
                let page = types::Page {
                    part: false,
                    rtl: false,
                    v2: true,
                    url: "https://example.org/canonical-part-two".into(),
                    blocks: vec![
                        enums::PageBlock::Title(types::PageBlockTitle {
                            text: plain("Part Two: Zero-Copy UI"),
                        }),
                        enums::PageBlock::Footer(types::PageBlockFooter {
                            text: plain("End of series"),
                        }),
                        enums::PageBlock::Photo(Box::new(types::PageBlockPhoto {
                            spoiler: false,
                            photo_id: 99,
                            caption: types::PageCaption {
                                text: plain("Diagram"),
                                credit: empty_rt(),
                            },
                            url: None,
                            webpage_id: None,
                        })),
                    ],
                    photos: vec![],
                    documents: vec![],
                    views: Some(55),
                };
                make_webpage(
                    702,
                    "https://example.org/canonical-part-two",
                    "Example Blog",
                    "Part Two: Zero-Copy UI",
                    Some(page),
                )
            };
            let resp = types::messages::WebPage {
                webpage: enums::WebPage::WebPage(Box::new(wp)),
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(701);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));
    app.client.dispatch(ClientCommand::OpenChat(Some(alice)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 1));

    // Message attachment advertises Instant View availability.
    assert!(matches!(
        app.client.snapshot_ref().active_messages[0].attachment,
        Some(MessageAttachment::WebPage {
            page_id: 701,
            has_instant_view: true,
            ..
        })
    ));

    // Opening cached partial article displays immediately AND hydrates full content via GetWebPage.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/part-one".into(),
        page_id: Some(701),
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| !p.partial && p.blocks.len() == 10)
    }));
    assert_eq!(lock(&fetched_urls).len(), 1);
    {
        let page = app.client.snapshot_ref().instant_view.page.clone().unwrap();
        assert_eq!(page.views, Some(1234));
        // Paragraph extracted both the in-page #details anchor link and the IV Part Two link.
        let InstantViewBlock::Paragraph(ref p) = page.blocks[2] else {
            panic!("expected paragraph");
        };
        assert_eq!(p.links.len(), 2);
        assert_eq!(
            p.links[0].target,
            InstantViewLinkTarget::Anchor("details".into())
        );
        assert_eq!(
            p.links[1].target,
            InstantViewLinkTarget::Url {
                url: "https://example.org/part-two".into(),
                webpage_id: 702,
            }
        );
        assert!(matches!(page.blocks[9], InstantViewBlock::Unsupported));
    }

    // Same-page anchor jump uses 0 RPCs and does not push history.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/part-one#details".into(),
        page_id: Some(701),
        anchor: None,
    });
    app.client.tick();
    assert_eq!(lock(&fetched_urls).len(), 1);
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .active_anchor
            .as_deref(),
        Some("details")
    );
    assert!(app.client.snapshot_ref().instant_view.history.is_empty());

    // Navigating to a related article pushes Part One onto history and fetches Part Two.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/part-two".into(),
        page_id: Some(702),
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| p.page_id == 702)
    }));
    assert_eq!(lock(&fetched_urls).len(), 2);
    assert_eq!(app.client.snapshot_ref().instant_view.history.len(), 1);

    // Back restores Part One from cache with 0 extra RPCs AND restores active anchor "details".
    app.client.dispatch(ClientCommand::InstantViewBack);
    app.client.tick();
    assert_eq!(lock(&fetched_urls).len(), 2);
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .map(|p| p.page_id),
        Some(701)
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .active_anchor
            .as_deref(),
        Some("details")
    );

    // Re-opening /part-two hits redirect alias cache with 0 extra RPCs.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/part-two".into(),
        page_id: None,
        anchor: None,
    });
    app.client.tick();
    assert_eq!(lock(&fetched_urls).len(), 2);
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .map(|p| p.page_id),
        Some(702)
    );

    // Close clears reader state cleanly.
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    assert!(!app.client.snapshot_ref().instant_view.is_open());
}

#[test]
fn instant_view_handles_unavailable_page_and_corrupt_reply_with_browser_fallback() {
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            let _ = req;
            let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![],
                messages: vec![],
                chats: vec![],
                users: vec![],
                topics: None,
            }));
            return Reply::Result(empty.to_bytes());
        }
        if let Ok(req) = GetWebPage::from_bytes(query) {
            if req.url.contains("corrupt") {
                return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
            }
            let wp = make_webpage(801, &req.url, "NoIV", "Regular Site", None);
            let resp = types::messages::WebPage {
                webpage: enums::WebPage::WebPage(Box::new(wp)),
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(
        |c| c.snapshot_ref().connection == crangram_client::ConnectionStatus::Connected
    ));

    // Page without cached_page reports an inline error AND retains external_url for Browser fallback.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/plain-site".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().instant_view.error.is_some()));
    {
        let iv = &app.client.snapshot_ref().instant_view;
        assert!(iv.page.is_none());
        assert_eq!(iv.external_url(), Some("https://example.org/plain-site"));
        assert!(
            iv.error
                .as_deref()
                .is_some_and(|e| e.contains("not available"))
        );
    }

    // Corrupt TL response surfaces clean error without crashing.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/corrupt".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Unexpected"))
    }));
}

#[test]
fn instant_view_bounds_aliases_drops_replaced_page_id_and_refetches_evicted_back_navigation() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 901 });
    let fetched_urls = Arc::new(Mutex::new(Vec::<String>::new()));
    let fetched_srv = Arc::clone(&fetched_urls);
    let article_a_version = Arc::new(Mutex::new(1i64));
    let article_a_ver_srv = Arc::clone(&article_a_version);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(alice_peer.clone(), 20)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(901, 3001, "Alice")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            // Return 18 distinct webpages so the 16-entry InstantViewStore cache evicts article A.
            let mut msgs = Vec::new();
            for idx in 1..=18i32 {
                let url = format!("https://example.org/evict-{idx}");
                let page = types::Page {
                    part: false,
                    rtl: false,
                    v2: true,
                    url: url.clone(),
                    blocks: vec![enums::PageBlock::Title(types::PageBlockTitle {
                        text: plain(&format!("Evict #{idx}")),
                    })],
                    photos: vec![],
                    documents: vec![],
                    views: Some(idx),
                };
                let wp = make_webpage(
                    9000 + i64::from(idx),
                    &url,
                    "Flood",
                    &format!("Evict #{idx}"),
                    Some(page),
                );
                msgs.push(webpage_message(idx, alice_peer.clone(), wp));
            }
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: msgs,
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(901, 3001, "Alice")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = GetWebPage::from_bytes(query) {
            lock(&fetched_srv).push(req.url.clone());
            // All /alias-* requests redirect to /canonical-target so alias table cap can be verified.
            if req.url.contains("/alias-") {
                let page = types::Page {
                    part: false,
                    rtl: false,
                    v2: true,
                    url: "https://example.org/canonical-target".into(),
                    blocks: vec![enums::PageBlock::Title(types::PageBlockTitle {
                        text: plain("Canonical Target"),
                    })],
                    photos: vec![],
                    documents: vec![],
                    views: Some(10),
                };
                let wp = make_webpage(
                    5000,
                    "https://example.org/canonical-target",
                    "Alias",
                    "Canonical Target",
                    Some(page),
                );
                let resp = types::messages::WebPage {
                    webpage: enums::WebPage::WebPage(Box::new(wp)),
                    chats: vec![],
                    users: vec![],
                };
                return Reply::Result(resp.to_bytes());
            }
            if req.url == "https://example.org/replaceable" {
                let ver = *lock(&article_a_ver_srv);
                let partial = ver == 10;
                let id = if partial { 3001 } else { 3002 };
                let page = types::Page {
                    part: partial,
                    rtl: false,
                    v2: true,
                    url: "https://example.org/replaceable".into(),
                    blocks: vec![enums::PageBlock::Title(types::PageBlockTitle {
                        text: plain(&format!("Replaceable id={id}")),
                    })],
                    photos: vec![],
                    documents: vec![],
                    views: Some(7),
                };
                let wp = make_webpage(
                    id,
                    "https://example.org/replaceable",
                    "Blog",
                    &format!("Replaceable id={id}"),
                    Some(page),
                );
                let resp = types::messages::WebPage {
                    webpage: enums::WebPage::WebPage(Box::new(wp)),
                    chats: vec![],
                    users: vec![],
                };
                return Reply::Result(resp.to_bytes());
            }
            if req.url == "https://example.org/article-a" {
                let ver = *lock(&article_a_ver_srv);
                let id = 1000 + ver;
                let page = types::Page {
                    part: false,
                    rtl: false,
                    v2: true,
                    url: "https://example.org/article-a".into(),
                    blocks: vec![enums::PageBlock::Title(types::PageBlockTitle {
                        text: plain(&format!("Article A v{ver}")),
                    })],
                    photos: vec![],
                    documents: vec![],
                    views: Some(ver as i32),
                };
                let wp = make_webpage(
                    id,
                    "https://example.org/article-a",
                    "Blog",
                    &format!("Article A v{ver}"),
                    Some(page),
                );
                let resp = types::messages::WebPage {
                    webpage: enums::WebPage::WebPage(Box::new(wp)),
                    chats: vec![],
                    users: vec![],
                };
                return Reply::Result(resp.to_bytes());
            }
            if req.url == "https://example.org/article-b" {
                let page = types::Page {
                    part: false,
                    rtl: false,
                    v2: true,
                    url: "https://example.org/article-b".into(),
                    blocks: vec![enums::PageBlock::Title(types::PageBlockTitle {
                        text: plain("Article B"),
                    })],
                    photos: vec![],
                    documents: vec![],
                    views: Some(2),
                };
                let wp = make_webpage(
                    2001,
                    "https://example.org/article-b",
                    "Blog",
                    "Article B",
                    Some(page),
                );
                let resp = types::messages::WebPage {
                    webpage: enums::WebPage::WebPage(Box::new(wp)),
                    chats: vec![],
                    users: vec![],
                };
                return Reply::Result(resp.to_bytes());
            }
            let wp = make_webpage(8999, &req.url, "Fallback", "Other", None);
            let resp = types::messages::WebPage {
                webpage: enums::WebPage::WebPage(Box::new(wp)),
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(901);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));

    // 1. Open Article A v1 (page_id 1001) at anchor #intro.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/article-a#intro".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| p.page_id == 1001)
    }));

    // 2. While Article A is open, flood the cache with 18 incoming WebPage previews via OpenChat.
    app.client.dispatch(ClientCommand::OpenChat(Some(alice)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 18));

    // Active open article remains visible even though incoming previews evicted it from the 16-entry cache.
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .map(|p| p.page_id),
        Some(1001)
    );

    // 3. Navigate from evicted Article A -> Article B: Article A MUST still be pushed onto history.
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/article-b".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| p.page_id == 2001)
    }));
    assert_eq!(app.client.snapshot_ref().instant_view.history.len(), 1);
    assert_eq!(
        app.client.snapshot_ref().instant_view.history[0].url,
        "https://example.org/article-a"
    );

    // Bump Article A version on the server to v2 (page_id 1002) and press Back.
    *lock(&article_a_version) = 2;
    let fetches_before_back = lock(&fetched_urls).len();
    app.client.dispatch(ClientCommand::InstantViewBack);
    // Because Article A was evicted by the 18 incoming previews, Back refetches it cleanly
    // AND restores anchor #intro AND updates page_id to 1002.
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| p.page_id == 1002)
    }));
    assert_eq!(lock(&fetched_urls).len(), fetches_before_back + 1);
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .active_anchor
            .as_deref(),
        Some("intro")
    );

    // 4. Verify replaced page_id (1001) was dropped from url_by_page_id:
    // Re-cache Article A under v3 (page_id 1003) by replacing same URL, then ask for stale page_id 1002
    // under a different uncached URL -> must NOT hit Article A via stale ID 1002!
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    *lock(&article_a_version) = 3;
    // Open an uncached URL that redirects to article-a? Or simpler: open article-a fresh after eviction?
    // First test bounded alias table: request 70 distinct /alias-N URLs all resolving to /canonical-target.
    // The 64-entry alias cap evicts /alias-0, so re-opening /alias-0 MUST perform a fresh GetWebPage RPC!
    for idx in 0..70usize {
        let url = format!("https://example.org/alias-{idx}");
        app.client.dispatch(ClientCommand::OpenInstantView {
            url: url.clone(),
            page_id: None,
            anchor: None,
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref().instant_view.loading_url.is_none()
                && c.snapshot_ref().instant_view.requested_url.as_deref() == Some(url.as_str())
                && c.snapshot_ref()
                    .instant_view
                    .page
                    .as_ref()
                    .is_some_and(|p| p.page_id == 5000)
        }));
    }
    // Opening /alias-69 hits the alias cache (0 RPCs).
    let fetches_before_recent_alias = lock(&fetched_urls).len();
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/alias-69".into(),
        page_id: None,
        anchor: None,
    });
    app.client.tick();
    assert_eq!(lock(&fetched_urls).len(), fetches_before_recent_alias);
    // Opening /alias-0 was evicted from the 64-entry alias table, so it triggers a fresh RPC.
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/alias-0".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().instant_view.loading_url.is_none()
            && c.snapshot_ref().instant_view.requested_url.as_deref()
                == Some("https://example.org/alias-0")
    }));
    assert_eq!(lock(&fetched_urls).len(), fetches_before_recent_alias + 1);

    // 5. Verify replacing a URL with a new page_id drops the previous page_id from url_by_page_id:
    // Fetch https://example.org/replaceable as partial (page_id 3001), then hydrate same URL as full (page_id 3002).
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    *lock(&article_a_version) = 10;
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/replaceable".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| p.page_id == 3001 && p.partial)
    }));
    // Close and re-open while partial -> triggers hydration RPC returning full page with new page_id 3002.
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    *lock(&article_a_version) = 11;
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/replaceable".into(),
        page_id: None,
        anchor: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .is_some_and(|p| p.page_id == 3002 && !p.partial)
    }));

    // Probing an unknown URL with the NEW page_id (3002) hits the cache with 0 RPCs.
    let fetches_before_id_probe = lock(&fetched_urls).len();
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/probe-new-id".into(),
        page_id: Some(3002),
        anchor: None,
    });
    app.client.tick();
    assert_eq!(lock(&fetched_urls).len(), fetches_before_id_probe);
    assert_eq!(
        app.client
            .snapshot_ref()
            .instant_view
            .page
            .as_ref()
            .map(|p| p.page_id),
        Some(3002)
    );

    // Probing an unknown URL with the REPLACED stale page_id (3001) MUST NOT hit the cache!
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.tick();
    app.client.dispatch(ClientCommand::OpenInstantView {
        url: "https://example.org/probe-stale-id".into(),
        page_id: Some(3001),
        anchor: None,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().instant_view.error.is_some()));
    assert_eq!(lock(&fetched_urls).len(), fetches_before_id_probe + 1);
    assert!(
        lock(&fetched_urls)
            .last()
            .is_some_and(|u| u == "https://example.org/probe-stale-id")
    );
}

#[test]
fn reader_navigation_and_message_tools_publish_independent_updates() {
    use crangram_client::model::DirtySlices;

    let mut app = SignedIn::new(|_| Reply::unknown());
    let _ = app.client.take_dirty_slices();
    let commands = [
        ClientCommand::CloseInstantView,
        ClientCommand::CloseDeepLinkPreview,
        ClientCommand::SetTranslationTargetLanguage("sr".to_owned()),
        ClientCommand::LoadReactionCatalog,
    ];
    let slices = [
        DirtySlices::INSTANT_VIEW,
        DirtySlices::DEEP_LINK,
        DirtySlices::TRANSCRIBE_TRANSLATE,
        DirtySlices::REACTIONS,
    ];
    for (index, command) in commands.into_iter().enumerate() {
        app.client.dispatch(command);
        let changed = app.client.take_dirty_slices();
        for (other, slice) in slices.iter().enumerate() {
            assert_eq!(
                changed.intersects(*slice),
                index == other,
                "command {index} published the wrong update for subscriber {other}",
            );
        }
    }
}

#[test]
fn retry_recovers_the_failed_article_without_a_second_history_entry() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&requests);
    let mut app = SignedIn::new(move |query| {
        let Ok(request) = GetWebPage::from_bytes(query) else {
            return Reply::Silence;
        };
        let mut seen = lock(&log);
        seen.push(request.url.clone());
        if seen.len() == 2 {
            return Reply::Error(500, "INTERNAL".into());
        }
        let page = sample_article_page(&request.url, false);
        let article = make_webpage(
            if seen.len() == 1 { 801 } else { 802 },
            &request.url,
            "News",
            "Article",
            Some(page),
        );
        Reply::Result(
            types::messages::WebPage {
                webpage: enums::WebPage::WebPage(Box::new(article)),
                chats: vec![],
                users: vec![],
            }
            .to_bytes(),
        )
    });
    let previous = "https://example.org/start";
    let next = "https://example.org/chapter";
    let open = |url: &str, anchor: &str| ClientCommand::OpenInstantView {
        url: url.to_owned(),
        page_id: None,
        anchor: Some(anchor.to_owned()),
    };
    let retry = |url: &str| ClientCommand::RetryInstantView {
        url: url.to_owned(),
    };
    app.client.dispatch(open(previous, "start"));
    assert!(app.tick_until(|client| client.snapshot_ref().instant_view.page.is_some()));
    app.client.dispatch(open(next, "details"));
    assert!(app.tick_until(|client| client.snapshot_ref().instant_view.error.is_some()));
    assert_eq!(
        app.client.snapshot_ref().instant_view.error.as_deref(),
        Some("Telegram could not load this article. Try again or open it in your browser.")
    );
    app.client.dispatch(retry(previous));
    app.client.tick();
    assert!(app.client.snapshot_ref().instant_view.error.is_some());
    app.client.dispatch(retry(next));
    app.client.dispatch(retry(next));
    assert!(app.tick_until(|client| {
        let reader = &client.snapshot_ref().instant_view;
        reader.page.as_ref().is_some_and(|page| page.url == next) && reader.loading_url.is_none()
    }));
    let reader = &app.client.snapshot_ref().instant_view;
    assert!(reader.error.is_none());
    assert_eq!(reader.active_anchor.as_deref(), Some("details"));
    assert_eq!(reader.history.len(), 1);
    assert_eq!(reader.history[0].url, previous);
    app.client.dispatch(ClientCommand::InstantViewBack);
    app.client.tick();
    let reader = &app.client.snapshot_ref().instant_view;
    assert_eq!(reader.external_url(), Some(previous));
    assert_eq!(reader.active_anchor.as_deref(), Some("start"));
    assert!(reader.history.is_empty());
    app.client.dispatch(ClientCommand::CloseInstantView);
    app.client.dispatch(retry(next));
    app.client.tick();
    assert!(!app.client.snapshot_ref().instant_view.is_open());
    assert_eq!(*lock(&requests), [previous, next, next]);
}

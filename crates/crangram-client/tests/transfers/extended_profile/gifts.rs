//! Index and pagination through the public client and simulated Telegram replies.
#[path = "../../support/gift.rs"]
mod fixture;

use crangram_client::{ProfileGifts, SearchPhase, StarsPage, TelegramClient};
use crangram_tl::api::functions::payments::{GetSavedStarGifts, GetStarGiftCollections};

use super::{
    ChatId, ClientCommand, GetDialogs, GetFullUser, Reply, SignedIn, TlDeserialize, TlSerialize,
    enums, sample_dialog, sample_user, sample_user_full, types,
};

const USER: i64 = 401;
const CHAT: ChatId = ChatId::User(USER);

fn regular() -> enums::StarGift {
    enums::StarGift::StarGift(Box::new(types::StarGift {
        limited: false,
        sold_out: false,
        birthday: false,
        require_premium: false,
        limited_per_user: false,
        peer_color_available: false,
        auction: false,
        new: false,
        id: 19,
        sticker: enums::Document::Empty(types::DocumentEmpty { id: 91 }),
        stars: 25,
        availability_remains: None,
        availability_total: None,
        availability_resale: None,
        convert_stars: 9,
        first_sale_date: None,
        last_sale_date: None,
        upgrade_stars: None,
        resell_min_stars: None,
        title: Some("Daisy".into()),
        released_by: None,
        per_user_total: None,
        per_user_remains: None,
        locked_until_date: None,
        auction_slug: None,
        gifts_per_round: None,
        auction_start_date: None,
        upgrade_variants: None,
        background: None,
    }))
}

fn saved(gift: enums::StarGift, id: i32) -> types::SavedStarGift {
    types::SavedStarGift {
        name_hidden: false,
        unsaved: false,
        refunded: false,
        can_upgrade: false,
        pinned_to_top: false,
        upgrade_separate: false,
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 402 })),
        date: 123,
        gift,
        message: Some(types::TextWithEntities {
            text: "private note".into(),
            entities: vec![],
        }),
        msg_id: Some(id),
        saved_id: None,
        convert_stars: None,
        upgrade_stars: None,
        can_export_at: None,
        transfer_stars: None,
        can_transfer_at: None,
        can_resell_at: None,
        collection_id: None,
        prepaid_upgrade_hash: Some("private hash".into()),
        drop_original_details_stars: None,
        gift_num: None,
        can_craft_at: None,
    }
}

fn reply(gifts: Vec<types::SavedStarGift>, next: Option<&str>) -> Vec<u8> {
    types::payments::SavedStarGifts {
        count: 3,
        chat_notifications_enabled: None,
        gifts,
        next_offset: next.map(str::to_owned),
        chats: vec![],
        users: vec![sample_user(402, 109, "Nora", false, None, None)],
    }
    .to_bytes()
}

fn tabs() -> Reply {
    Reply::Result(
        types::payments::StarGiftCollections {
            collections: vec![types::StarGiftCollection {
                collection_id: 72,
                title: "Flowers".into(),
                icon: None,
                gifts_count: 1,
                hash: 71,
            }],
        }
        .to_bytes(),
    )
}

fn profile(answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    profile_with(|_| {}, answer)
}

fn profile_with(
    edit: impl Fn(&mut types::UserFull) + Send + 'static,
    mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static,
) -> SignedIn {
    let mut app = SignedIn::new(move |q| {
        if GetDialogs::from_bytes(q).is_ok_and(|req| req.folder_id != Some(1)) {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(enums::Peer::User(types::PeerUser {
                        user_id: USER,
                    }))],
                    messages: vec![],
                    chats: vec![],
                    users: vec![sample_user(USER, 1001, "Alice", false, None, None)],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if GetFullUser::from_bytes(q).is_ok() {
            let mut full = sample_user_full(USER, None, None, None, None, 0);
            full.stargifts_count = Some(3);
            edit(&mut full);
            return Reply::Result(
                types::users::UserFull {
                    full_user: full,
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        answer(q)
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|info| info.chat == CHAT && !info.loading)
    }));
    app
}

fn gifts(c: &TelegramClient) -> Option<&ProfileGifts> {
    c.snapshot_ref()
        .chat_info
        .as_ref()?
        .extended
        .gifts
        .as_deref()
}

fn load(collection: Option<i32>, page: StarsPage) -> ClientCommand {
    ClientCommand::LoadProfileGifts {
        chat: CHAT,
        collection,
        page,
    }
}

#[test]
fn public_gifts_keep_private_details_hidden_and_page_only_the_selected_collection() {
    let mut pages = 0;
    let mut app = profile(move |q| {
        if let Ok(req) = GetStarGiftCollections::from_bytes(q) {
            assert!(
                matches!(req.peer,enums::InputPeer::User(p) if p.user_id==USER && p.access_hash==1001)
            );
            return tabs();
        }
        let Ok(req) = GetSavedStarGifts::from_bytes(q) else {
            return Reply::Silence;
        };
        assert!(
            matches!(req.peer,enums::InputPeer::User(p) if p.user_id==USER && p.access_hash==1001)
        );
        assert!(req.exclude_unsaved && !req.exclude_unique && !req.exclude_saved);
        pages += 1;
        match pages {
            1 => {
                assert_eq!((req.collection_id, req.offset.as_str()), (None, ""));
                let mut flower = saved(fixture::collectible(), 1);
                flower.name_hidden = true;
                flower.pinned_to_top = true;
                if let enums::StarGift::Unique(g) = &mut flower.gift {
                    g.attributes.push(enums::StarGiftAttribute::Model(
                        types::StarGiftAttributeModel {
                            crafted: false,
                            name: "Pearl".into(),
                            document: enums::Document::Empty(types::DocumentEmpty { id: 10 }),
                            rarity: enums::StarGiftAttributeRarity::Rare(
                                types::StarGiftAttributeRarityRare,
                            ),
                        },
                    ));
                }
                let mut hidden = saved(regular(), 2);
                hidden.unsaved = true;
                let mut refund = saved(regular(), 3);
                refund.refunded = true;
                Reply::Result(reply(vec![flower, hidden, refund], Some("next:abc")))
            }
            2 | 3 => {
                assert_eq!((req.collection_id, req.offset.as_str()), (None, "next:abc"));
                if pages == 2 {
                    return Reply::Result(reply(vec![], Some("next:abc")));
                }
                Reply::Result(reply(
                    vec![
                        saved(fixture::collectible(), 1),
                        saved(regular(), 4),
                        saved(regular(), 5),
                    ],
                    None,
                ))
            }
            4 => {
                assert_eq!((req.collection_id, req.offset.as_str()), (Some(72), ""));
                Reply::Result(reply(vec![], None))
            }
            _ => panic!("extra request"),
        }
    });
    app.client.dispatch(load(None, StarsPage::Older));
    app.client.dispatch(load(Some(72), StarsPage::Latest));
    app.client.tick();
    assert!(gifts(&app.client).expect("profile").page.is_none());
    for _ in 0..2 {
        app.client.dispatch(load(None, StarsPage::Latest));
    }
    assert!(app.tick_until(|c| gifts(c).is_some_and(|s| {
        s.collections.len() == 1
            && s.page
                .as_ref()
                .is_some_and(|p| p.phase == SearchPhase::Ready)
    })));
    let state = gifts(&app.client).expect("profile");
    assert_eq!(state.collections[0].title, "Flowers");
    let entries = &state.page.as_ref().expect("page").entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Tulip #16");
    assert_eq!(entries[0].attributes, ["Model · Pearl"]);
    assert!(entries[0].pinned && entries[0].sender.is_none());
    assert!(!format!("{entries:?}").contains("private"));
    for phase in [SearchPhase::Failed, SearchPhase::Ready] {
        app.client.dispatch(load(None, StarsPage::Older));
        assert!(app.tick_until(|c| {
            gifts(c)
                .and_then(|s| s.page.as_ref())
                .is_some_and(|p| p.phase == phase)
        }));
    }
    let page = gifts(&app.client)
        .expect("profile")
        .page
        .as_ref()
        .expect("page");
    assert_eq!(page.entries.len(), 3);
    assert_eq!(page.entries[1].name, "Daisy");
    assert_eq!(page.entries[1].sender.as_deref(), Some("Nora"));
    assert_eq!(page.entries[2].attributes, ["25 Stars"]);
    app.client.dispatch(load(None, StarsPage::Older));
    app.client.dispatch(load(Some(72), StarsPage::Latest));
    assert!(app.tick_until(|c| gifts(c).is_some_and(|s| {
        s.collection == Some(72)
            && s.page
                .as_ref()
                .is_some_and(|p| p.entries.is_empty() && p.phase == SearchPhase::Ready)
    })));
}

#[test]
fn late_all_gifts_cannot_replace_a_collection_and_retry_keeps_the_filter() {
    let mut calls = 0;
    let mut tabs_seen = false;
    let mut app = profile(move |q| {
        if super::GetCommonChats::from_bytes(q).is_ok() {
            return Reply::Result(
                enums::messages::Chats::Slice(types::messages::ChatsSlice {
                    count: 0,
                    chats: vec![],
                })
                .to_bytes(),
            );
        }
        if GetStarGiftCollections::from_bytes(q).is_ok() {
            if tabs_seen {
                return tabs();
            }
            tabs_seen = true;
            return Reply::Error(400, "COLLECTIONS_UNAVAILABLE".into());
        }
        let Ok(req) = GetSavedStarGifts::from_bytes(q) else {
            return Reply::Silence;
        };
        calls += 1;
        if calls == 1 {
            return Reply::Hold;
        }
        assert_eq!(req.collection_id, Some(72));
        match calls {
            2 => Reply::Error(400, "COLLECTION_UNAVAILABLE".into()),
            3 => Reply::Result(reply(vec![saved(regular(), 4)], Some("next"))),
            4 => Reply::FlushOldestHeldResult(reply(vec![saved(fixture::collectible(), 1)], None)),
            _ => panic!("unexpected request"),
        }
    });
    app.client.dispatch(load(None, StarsPage::Latest));
    assert!(
        app.tick_until(|c| gifts(c).is_some_and(|s| s.collection_phase == SearchPhase::Failed))
    );
    app.client
        .dispatch(ClientCommand::RetryGiftCollections(CHAT));
    assert!(app.tick_until(|c| gifts(c).is_some_and(|s| !s.collections.is_empty())));
    for phase in [SearchPhase::Failed, SearchPhase::Ready] {
        app.client.dispatch(load(Some(72), StarsPage::Latest));
        assert!(app.tick_until(|c| {
            gifts(c)
                .and_then(|s| s.page.as_ref())
                .is_some_and(|p| p.phase == phase)
        }));
    }
    app.client.dispatch(load(Some(72), StarsPage::Older));
    // The groups reply follows the stale page on the same simulated connection.
    app.client.dispatch(ClientCommand::LoadCommonChats {
        chat: CHAT,
        page: crangram_client::CommonChatsPage::First,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.extended.common_chats_loaded)
    }));
    let list = gifts(&app.client)
        .expect("profile")
        .page
        .as_ref()
        .expect("selected");
    assert_eq!(list.phase, SearchPhase::Loading);
    assert_eq!(list.entries[0].name, "Daisy");
    app.client.dispatch(ClientCommand::CloseChatInfo);
    assert!(app.tick_until(|c| c.snapshot_ref().chat_info.is_none()));
}

mod purchase;

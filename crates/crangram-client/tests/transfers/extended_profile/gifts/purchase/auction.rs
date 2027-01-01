//! Public gift flow with an isolated Telegram endpoint and simulated Stars.
use crangram_client::{AuctionBid, AuctionRound, GiftPrice};

use super::*;

#[test]
fn a_public_auction_link_requests_its_slug_without_opening_a_payment() {
    use crangram_client::DeepLinkPreview;
    let public = "https://t.me/auction/fair";
    let native = "tg://stargift_auction?slug=fair";
    let mut a = SignedIn::new(|q| {
        if let Ok(req) = payments::GetStarGiftAuctionState::from_bytes(q) {
            assert_eq!(req.version, 0);
            let enums::InputStarGiftAuction::Slug(input) = req.auction else {
                panic!("links must resolve by slug");
            };
            assert!(matches!(input.slug.as_str(), "fair" | "other"));
            return Reply::Result(state(Some(40)).to_bytes());
        }
        assert!(payments::GetPaymentForm::from_bytes(q).is_err());
        assert!(payments::SendStarsForm::from_bytes(q).is_err());
        Reply::Silence
    });
    for url in [public, native] {
        a.client.dispatch(Command::OpenTelegramLink(url.into()));
        assert!(a.tick_until(|c| matches!(
            c.snapshot_ref().deep_link_preview.preview.as_ref(),
            Some(DeepLinkPreview::Auction { slug, auction, .. })
            if slug == "fair" && auction.gift_id == 4 && auction.standing.is_some_and(|bid| bid.amount == 40)
        )));
        for (version, price) in [(4, 90), (2, 35)] {
            a.deliver(
                types::UpdateShort {
                    update: types::UpdateStarGiftAuctionState {
                        gift_id: 4,
                        state: active(version, price),
                    }
                    .into(),
                    date: 1,
                }
                .to_bytes(),
            );
        }
        let mut returned = user(None);
        returned.returned = true;
        a.deliver(
            types::UpdateShort {
                update: types::UpdateStarGiftAuctionUserState {
                    gift_id: 4,
                    user_state: returned,
                }
                .into(),
                date: 1,
            }
            .to_bytes(),
        );
        assert!(matches!(&a.client.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::Auction { auction, .. })
            if auction.returned && auction.minimum(CHAT) == Some(90)));
        a.client.dispatch(Command::CloseDeepLinkPreview);
    }
    a.client
        .dispatch(Command::OpenTelegramLink("t.me/auction/other".into()));
    assert!(a.tick_until(|c| c.snapshot_ref().deep_link_preview.error.is_some()));
    assert!(a.client.snapshot_ref().deep_link_preview.preview.is_none());
    a.client.dispatch(Command::OpenTelegramLink(public.into()));
    a.client.dispatch(Command::CloseDeepLinkPreview);
    a.client
        .dispatch(Command::OpenTelegramLink("t.me/auction/other".into()));
    assert!(a.tick_until(|c| c.snapshot_ref().deep_link_preview.error.is_some()));
    assert!(a.client.snapshot_ref().deep_link_preview.preview.is_none());
}

fn active(version: i32, minimum: i64) -> enums::StarGiftAuctionState {
    types::StarGiftAuctionState {
        version,
        start_date: 1,
        end_date: i32::MAX,
        min_bid_amount: minimum,
        bid_levels: vec![],
        top_bidders: vec![],
        next_round_at: i32::MAX - 1,
        last_gift_num: 2,
        gifts_left: 10,
        current_round: 2,
        total_rounds: 6,
        rounds: vec![],
    }
    .into()
}

fn user(previous: Option<i64>) -> types::StarGiftAuctionUserState {
    types::StarGiftAuctionUserState {
        returned: false,
        bid_amount: previous,
        bid_date: previous.map(|_| 3),
        min_bid_amount: previous.map(|_| 60),
        bid_peer: previous.map(|_| types::PeerUser { user_id: USER }.into()),
        acquired_count: 1,
    }
}

fn state(previous: Option<i64>) -> types::payments::StarGiftAuctionState {
    let enums::StarGift::StarGift(mut gift) = regular() else {
        panic!("regular")
    };
    gift.id = 4;
    gift.auction = true;
    gift.auction_start_date = Some(1);
    gift.auction_slug = Some("fair".into());
    gift.gifts_per_round = Some(2);
    types::payments::StarGiftAuctionState {
        gift: enums::StarGift::StarGift(gift),
        state: active(3, 35),
        user_state: user(previous),
        timeout: 120,
        users: vec![],
        chats: vec![],
    }
}

fn ask(
    reply: types::payments::StarGiftAuctionState,
    mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static,
) -> SignedIn {
    let mut a = store(move |wire| {
        if let Ok(r) = payments::GetStarGiftAuctionState::from_bytes(wire) {
            assert!(
                matches!(r.auction,enums::InputStarGiftAuction::InputStarGiftAuction(g) if g.gift_id==4)
            );
            assert_eq!(r.version, 0);
            return Reply::Result(reply.to_bytes());
        }
        answer(wire)
    });
    let catalog = shop(&a.client).expect("catalog");
    assert_eq!(catalog.designs[1].price, GiftPrice::Auction);
    let session = catalog.session;
    dispatch(
        &mut a,
        Action::Review(
            session,
            GiftDraft {
                id: 4,
                upgrade: false,
                ..draft()
            },
        ),
    );
    assert_eq!(
        shop(&a.client).expect("no fixed price").step,
        GiftStep::Choose
    );
    dispatch(&mut a, Action::Auction(session, 4));
    assert!(a.tick_until(|c| {
        shop(c).is_some_and(|s| matches!(s.step, GiftStep::Auction(_) | GiftStep::Error(_)))
    }));
    a
}

fn session(a: &SignedIn) -> u64 {
    shop(&a.client).expect("visible order").session
}
fn bid(amount: i64) -> AuctionBid {
    AuctionBid {
        amount,
        message: String::new(),
        hide_name: false,
    }
}
fn submit(a: &mut SignedIn, bid: AuctionBid) {
    dispatch(a, Action::ReviewBid(session(a), bid));
    assert!(a.tick_until(|c| {
        shop(c).is_some_and(|s| matches!(s.step, GiftStep::ConfirmBid(_) | GiftStep::Error(_)))
    }));
}
fn billed(previous: Option<i64>, charge: i64) -> (SignedIn, Arc<AtomicUsize>) {
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&sent);
    let check = move |invoice: enums::InputInvoice| {
        let enums::InputInvoice::StarGiftAuctionBid(i) = invoice else {
            panic!("wrong invoice")
        };
        assert_eq!(
            (i.gift_id, i.bid_amount, i.update_bid),
            (4, 75, previous.is_some())
        );
        if previous.is_some() {
            assert!(i.peer.is_none() && i.message.is_none() && !i.hide_name);
        } else {
            assert!(
                matches!(i.peer,Some(enums::InputPeer::User(p)) if p.user_id==USER && p.access_hash==1001)
            );
            assert!(i.hide_name);
            assert_eq!(i.message.expect("attached note").text, "🎁hi");
        }
    };
    let app = ask(state(previous), move |wire| {
        if let Ok(f) = payments::GetPaymentForm::from_bytes(wire) {
            check(f.invoice);
            return form(charge);
        }
        if let Ok(f) = payments::SendStarsForm::from_bytes(wire) {
            check(f.invoice);
            assert_eq!(f.form_id, 711);
            counter.fetch_add(1, Ordering::SeqCst);
            return paid();
        }
        Reply::Silence
    });
    (app, sent)
}

#[test]
fn new_bid_and_raise_pay_only_the_reviewed_difference_once() {
    for previous in [None, Some(40)] {
        let amount = 75 - previous.unwrap_or_default();
        let (mut a, sent) = billed(previous, amount);
        let s = session(&a);
        dispatch(
            &mut a,
            Action::ReviewBid(s, bid(if previous.is_some() { 59 } else { 34 })),
        );
        let mut requested = bid(75);
        requested.message = "🎁hi".into();
        requested.hide_name = true;
        if previous.is_some() {
            dispatch(&mut a, Action::ReviewBid(s, requested));
            requested = bid(75);
        }
        assert_eq!(session(&a), s);
        submit(&mut a, requested);
        assert!(
            matches!(&shop(&a.client).expect("confirmation").step,GiftStep::ConfirmBid(q) if q.charge==amount)
        );
        assert_eq!(sent.load(Ordering::SeqCst), 0);
        let key = session(&a);
        dispatch(&mut a, Action::Confirm(key));
        dispatch(&mut a, Action::Confirm(key));
        assert!(a.tick_until(|c| {
            shop(c).is_some_and(|s| s.step == GiftStep::Payment(StarPayment::Paid))
        }));
        assert_eq!(sent.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn raises_reject_the_full_total_as_an_additional_charge() {
    let (mut a, sent) = billed(Some(40), 75);
    submit(&mut a, bid(75));
    assert!(matches!(
        shop(&a.client).expect("error").step,
        GiftStep::Error(_)
    ));
    let id = session(&a);
    dispatch(&mut a, Action::Confirm(id));
    assert_eq!(sent.load(Ordering::SeqCst), 0);
}

#[test]
fn only_newer_terms_or_an_account_change_can_retire_bid_consent() {
    let (mut a, sent) = billed(Some(40), 35);
    submit(&mut a, bid(75));
    let first = session(&a);
    for version in [2, 4] {
        a.deliver(
            types::UpdateShort {
                update: types::UpdateStarGiftAuctionState {
                    gift_id: 4,
                    state: active(version, 90),
                }
                .into(),
                date: 1,
            }
            .to_bytes(),
        );
        assert_eq!(session(&a) == first, version == 2);
    }
    dispatch(&mut a, Action::Confirm(first));
    submit(&mut a, bid(75));
    let second = session(&a);
    let mut returned = user(None);
    returned.returned = true;
    a.deliver(
        types::UpdateShort {
            update: types::UpdateStarGiftAuctionUserState {
                gift_id: 4,
                user_state: returned,
            }
            .into(),
            date: 1,
        }
        .to_bytes(),
    );
    dispatch(&mut a, Action::Confirm(second));
    assert!(
        matches!(&shop(&a.client).expect("fresh terms").step,GiftStep::Auction(data) if data.returned && data.minimum(CHAT)==Some(90))
    );
    assert_eq!(sent.load(Ordering::SeqCst), 0);
}

#[test]
fn another_recipient_a_closed_auction_and_wrong_gift_never_create_a_form() {
    let never = |wire: &[u8]| {
        assert!(payments::GetPaymentForm::from_bytes(wire).is_err());
        Reply::Silence
    };
    let mut reply = state(Some(40));
    reply.user_state.bid_peer = Some(types::PeerUser { user_id: USER + 1 }.into());
    let mut a = ask(reply, never);
    let s = session(&a);
    dispatch(&mut a, Action::ReviewBid(s, bid(75)));
    assert!(
        matches!(&shop(&a.client).expect("other").step,GiftStep::Auction(data) if data.minimum(CHAT).is_none())
    );
    drop(a);
    let mut end = state(None);
    end.state = types::StarGiftAuctionStateFinished {
        start_date: 1,
        end_date: 2,
        average_price: 40,
        listed_count: None,
        fragment_listed_count: None,
        fragment_listed_url: None,
    }
    .into();
    let mut a = ask(end, never);
    let s = session(&a);
    dispatch(&mut a, Action::ReviewBid(s, bid(75)));
    assert!(
        matches!(&shop(&a.client).expect("end").step,GiftStep::Auction(data) if data.round==AuctionRound::Finished(40))
    );
    drop(a);
    let mut wrong = state(None);
    wrong.gift = regular();
    let a = ask(wrong, never);
    assert!(matches!(
        shop(&a.client).expect("rejected").step,
        GiftStep::Error(_)
    ));
}

#[test]
fn auction_history_retries_and_associates_each_edition_with_its_recipient() {
    use crangram_client::{AuctionWin, AuctionWins};
    let mut requests = 0;
    let mut a = ask(state(None), move |wire| {
        assert!(payments::GetPaymentForm::from_bytes(wire).is_err());
        assert!(payments::SendStarsForm::from_bytes(wire).is_err());
        if let Ok(req) = payments::GetStarGiftAuctionAcquiredGifts::from_bytes(wire) {
            assert_eq!(req.gift_id, 4);
            requests += 1;
            if requests == 1 {
                return Reply::Result(Vec::new());
            }
            assert_eq!(requests, 2);
            let gift = types::StarGiftAuctionAcquiredGift {
                name_hidden: true,
                peer: types::PeerUser { user_id: 402 }.into(),
                date: 42,
                bid_amount: 75,
                round: 3,
                pos: 2,
                message: Some(types::TextWithEntities {
                    text: "Congrats".into(),
                    entities: vec![],
                }),
                gift_num: Some(17),
            };
            return Reply::Result(
                types::payments::StarGiftAuctionAcquiredGifts {
                    gifts: vec![
                        gift,
                        types::StarGiftAuctionAcquiredGift {
                            name_hidden: false,
                            peer: types::PeerUser { user_id: 403 }.into(),
                            date: 51,
                            bid_amount: 120,
                            round: 4,
                            pos: 1,
                            message: None,
                            gift_num: None,
                        },
                    ],
                    users: vec![
                        super::super::sample_user(402, 109, "Nora", false, None, None),
                        super::super::sample_user(403, 110, "Robin", false, None, None),
                    ],
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let old = session(&a);
    dispatch(&mut a, Action::Wins(old));
    dispatch(&mut a, Action::Wins(old));
    assert!(
        a.tick_until(|c| shop(c).is_some_and(|s| s.step == GiftStep::Wins(4, AuctionWins::Failed)))
    );
    let retry = session(&a);
    dispatch(&mut a, Action::Wins(retry));
    assert!(a.tick_until(|c| {
        shop(c).is_some_and(|s| matches!(&s.step, GiftStep::Wins(4, AuctionWins::Ready(_))))
    }));
    let GiftStep::Wins(_, AuctionWins::Ready(awards)) = &shop(&a.client).expect("order").step
    else {
        panic!("no awards")
    };
    assert_eq!(awards.len(), 2);
    assert_eq!(
        awards[0],
        AuctionWin {
            recipient: "Nora".into(),
            amount: 75,
            round: 3,
            position: 2,
            number: Some(17),
            date: 42,
            message: Some("Congrats".into()),
            hidden: true
        }
    );
    assert_eq!(awards[1].recipient, "Robin");
    assert!(awards[1].number.is_none() && awards[1].message.is_none() && !awards[1].hidden);
    let view = session(&a);
    dispatch(&mut a, Action::Auction(view, 5));
    assert_eq!(view, session(&a));
    dispatch(&mut a, Action::Auction(view, 4));
    assert!(a.tick_until(|c| shop(c).is_some_and(|s| matches!(s.step, GiftStep::Auction(_)))));
    dispatch(&mut a, Action::Wins(view));
    assert!(matches!(
        shop(&a.client).expect("auction").step,
        GiftStep::Auction(_)
    ));
}

#[test]
fn an_auction_without_any_wins_cannot_open_private_history() {
    let mut response = state(None);
    response.user_state.acquired_count = 0;
    let mut a = ask(response, |wire| {
        assert!(payments::GetStarGiftAuctionAcquiredGifts::from_bytes(wire).is_err());
        Reply::Silence
    });
    let id = session(&a);
    dispatch(&mut a, Action::Wins(id));
    assert_eq!(session(&a), id);
    assert!(matches!(
        shop(&a.client).expect("auction").step,
        GiftStep::Auction(_)
    ));
}

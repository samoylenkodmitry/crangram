//! A listed collectible must retain its exact price, addressee and attribution.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{GiftAction as Action, GiftPrice, GiftStep, ResaleDraft, StarPayment};
use crangram_tl::api::functions::{help::GetAppConfig, payments};

use super::{
    CHAT, Reply, SignedIn, TlDeserialize, TlSerialize, USER, enums, fixture, profile,
    purchase::{dispatch, form, shop},
    regular, types,
};
use crate::{account_limits::config, checkout::stars::paid};

fn catalog() -> Reply {
    let mut market = regular();
    if let enums::StarGift::StarGift(g) = &mut market {
        g.id = 12;
        g.sold_out = true;
        g.first_sale_date = Some(1);
        g.last_sale_date = Some(2);
        g.availability_resale = Some(3);
        g.resell_min_stars = Some(75);
    }
    Reply::Result(
        types::payments::StarGifts {
            hash: 1,
            gifts: vec![regular(), market],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn listings() -> Reply {
    let mut item = fixture::collectible();
    if let enums::StarGift::Unique(g) = &mut item {
        g.owner_address = None;
        g.gift_address = None;
        g.resell_amount = Some(vec![enums::StarsAmount::StarsAmount(types::StarsAmount {
            amount: 80,
            nanos: 0,
        })]);
    }
    let mut own = item.clone();
    if let enums::StarGift::Unique(g) = &mut own {
        g.id = 46;
        g.slug = "self".into();
        g.my_sale = true;
    }
    let mut ton = item.clone();
    if let enums::StarGift::Unique(g) = &mut ton {
        g.id = 47;
        g.slug = "ton".into();
        g.resale_ton_only = true;
    }
    Reply::Result(
        types::payments::ResaleStarGifts {
            count: 4,
            gifts: vec![item.clone(), own, ton, item],
            next_offset: Some("next".into()),
            attributes: None,
            attributes_hash: None,
            chats: vec![],
            counters: None,
            users: vec![],
        }
        .to_bytes(),
    )
}

fn check(invoice: &enums::InputInvoice, expected: &ResaleDraft) {
    let enums::InputInvoice::StarGiftResale(gift) = invoice else {
        panic!("marketplace invoice")
    };
    assert_eq!(gift.slug, "private-slug");
    assert_eq!(gift.show_name, expected.signed);
    assert!(!gift.ton);
    assert!(
        matches!(&gift.to_id,enums::InputPeer::User(p) if p.user_id==USER && p.access_hash==1001)
    );
    assert_eq!(
        gift.message.as_ref().map(|m| m.text.as_str()),
        (!expected.message.is_empty()).then_some(expected.message.as_str())
    );
}

fn market(price: i64, expected: ResaleDraft) -> (SignedIn, Arc<AtomicUsize>) {
    let paid_count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&paid_count);
    let mut app = profile(move |wire| {
        if GetAppConfig::from_bytes(wire).is_ok() {
            return config(&[("stargifts_message_length_max", 4.)]);
        }
        if payments::GetStarGifts::from_bytes(wire).is_ok() {
            return catalog();
        }
        if let Ok(req) = payments::GetResaleStarGifts::from_bytes(wire) {
            assert_eq!(req.gift_id, 12);
            assert!(req.stars_only && req.sort_by_price && !req.ton_only);
            assert!(req.offset.is_empty() || req.offset == "next");
            return listings();
        }
        if let Ok(req) = payments::GetPaymentForm::from_bytes(wire) {
            check(&req.invoice, &expected);
            return form(price);
        }
        if let Ok(req) = payments::SendStarsForm::from_bytes(wire) {
            check(&req.invoice, &expected);
            assert_eq!(req.form_id, 711);
            counter.fetch_add(1, Ordering::SeqCst);
            return paid();
        }
        Reply::Silence
    });
    dispatch(&mut app, Action::Market(CHAT));
    assert!(app.tick_until(|c| {
        shop(c).is_some_and(|s| s.step == GiftStep::Choose && s.note_limit == Some(4))
    }));
    let order = shop(&app.client).expect("resale catalog");
    assert_eq!(order.designs.len(), 1);
    assert_eq!(order.designs[0].price, GiftPrice::Resale(75));
    let session = order.session;
    dispatch(&mut app, Action::Listings(session, 12));
    assert!(app.tick_until(|c| shop(c).is_some_and(
        |s| matches!(&s.step,GiftStep::Market(page) if page.items.len()==1 && page.next.is_some())
    )));
    (app, paid_count)
}

fn session(a: &SignedIn) -> u64 {
    shop(&a.client).expect("shop").session
}
fn draft() -> ResaleDraft {
    ResaleDraft {
        id: 45,
        signed: true,
        message: "🎁hi".into(),
    }
}

#[test]
fn signing_a_resale_gift_is_explicit_and_only_a_fresh_confirmation_can_pay() {
    let (mut a, charges) = market(80, draft());
    let first = session(&a);
    dispatch(&mut a, Action::Listings(first, 12));
    assert!(a.tick_until(|c| shop(c).is_some_and(
        |s| matches!(&s.step,GiftStep::Market(page) if page.items.len()==1 && page.next.is_none())
    )));
    let page = session(&a);
    dispatch(&mut a, Action::ReviewResale(first, draft()));
    dispatch(
        &mut a,
        Action::ReviewResale(page, ResaleDraft { id: 46, ..draft() }),
    );
    dispatch(
        &mut a,
        Action::ReviewResale(
            page,
            ResaleDraft {
                message: "🎁abc".into(),
                ..draft()
            },
        ),
    );
    assert_eq!(session(&a), page);
    dispatch(&mut a, Action::ReviewResale(page, draft()));
    assert!(a.tick_until(|c| shop(c).is_some_and(
        |s| matches!(&s.step,GiftStep::ConfirmResale(q) if q.item.stars==80 && q.draft==draft())
    )));
    let confirm = session(&a);
    dispatch(&mut a, Action::Confirm(page));
    assert_eq!(charges.load(Ordering::SeqCst), 0);
    dispatch(&mut a, Action::Confirm(confirm));
    dispatch(&mut a, Action::Confirm(confirm));
    assert!(
        a.tick_until(|c| shop(c).is_some_and(|s| s.step == GiftStep::Payment(StarPayment::Paid)))
    );
    assert_eq!(charges.load(Ordering::SeqCst), 1);
}

#[test]
fn changed_resale_prices_never_submit_a_payment() {
    let (mut a, charges) = market(81, draft());
    let page = session(&a);
    dispatch(&mut a, Action::ReviewResale(page, draft()));
    assert!(a.tick_until(|c| {
        shop(c).is_some_and(
            |s| matches!(&s.step,GiftStep::Error(message) if message.contains("price")),
        )
    }));
    let error = session(&a);
    dispatch(&mut a, Action::Confirm(error));
    assert_eq!(charges.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unsigned_gift_omits_both_optional_fields_and_cannot_charge_after_close() {
    let plain = ResaleDraft {
        id: 45,
        signed: false,
        message: String::new(),
    };
    let (mut a, charges) = market(80, plain.clone());
    let page = session(&a);
    dispatch(&mut a, Action::ReviewResale(page, plain));
    assert!(a.tick_until(|c|shop(c).is_some_and(|s|matches!(&s.step,GiftStep::ConfirmResale(q) if !q.draft.signed && q.draft.message.is_empty()))));
    let review = session(&a);
    dispatch(&mut a, Action::Close(review));
    dispatch(&mut a, Action::Confirm(review));
    dispatch(&mut a, Action::Market(CHAT));
    assert!(a.tick_until(|c| {
        shop(c).is_some_and(|s| s.session != review && s.step == GiftStep::Choose)
    }));
    assert_eq!(charges.load(Ordering::SeqCst), 0);
}

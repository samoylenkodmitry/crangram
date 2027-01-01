//! Gift checkout uses a simulated Telegram data center, never a real Stars balance.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ClientCommand as Command, GiftAction as Action, GiftDraft, GiftShop, GiftStep, StarPayment,
    TelegramClient,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{help::GetAppConfig, payments},
        types,
    },
};

use super::{CHAT, Reply, SignedIn, USER, profile, regular};
use crate::{account_limits::config, bot_interactions::sample_invoice, checkout::stars::paid};

fn catalog() -> Reply {
    let mut rows = Vec::new();
    for id in 1..=6 {
        let enums::StarGift::StarGift(mut flower) = regular() else {
            panic!("flower")
        };
        flower.id = id;
        match id {
            1 => {
                flower.locked_until_date = Some(i32::MAX);
                flower.upgrade_stars = Some(10);
            }
            2 => {
                flower.sold_out = true;
                flower.first_sale_date = Some(1);
                flower.last_sale_date = Some(2);
            }
            3 => {
                flower.limited_per_user = true;
                flower.per_user_total = Some(1);
                flower.per_user_remains = Some(0);
            }
            4 => {
                flower.auction = true;
                flower.auction_slug = Some("fair".into());
                flower.gifts_per_round = Some(2);
                flower.auction_start_date = Some(1);
            }
            5 => flower.require_premium = true,
            _ => {
                flower.limited = true;
                flower.availability_remains = Some(0);
                flower.availability_total = Some(10);
            }
        }
        rows.push(enums::StarGift::StarGift(flower));
    }
    Reply::Result(
        types::payments::StarGifts {
            hash: 901,
            gifts: rows,
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

pub(super) fn shop(c: &TelegramClient) -> Option<&GiftShop> {
    c.snapshot_ref()
        .chat_info
        .as_ref()?
        .extended
        .gift_shop
        .as_deref()
}
pub(super) fn dispatch(a: &mut SignedIn, action: Action) {
    a.client.dispatch(Command::Gift(action));
    a.client.tick();
}
fn draft() -> GiftDraft {
    GiftDraft {
        id: 1,
        message: "🎁hi".into(),
        hide_name: true,
        upgrade: true,
    }
}

fn store(mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut a = profile(move |wire| {
        if GetAppConfig::from_bytes(wire).is_ok() {
            return config(&[("stargifts_message_length_max", 4.)]);
        }
        if payments::GetStarGifts::from_bytes(wire).is_ok() {
            return catalog();
        }
        answer(wire)
    });
    dispatch(&mut a, Action::Open(CHAT));
    assert!(a.tick_until(|c| {
        shop(c).is_some_and(|s| s.step == GiftStep::Choose && s.note_limit == Some(4))
    }));
    let items = &shop(&a.client).expect("shop").designs;
    assert_eq!(items.iter().map(|d| d.id).collect::<Vec<_>>(), [1, 4, 5]);
    a
}

fn invoice(source: &enums::InputInvoice) {
    let enums::InputInvoice::StarGift(gift) = source else {
        panic!("gift invoice")
    };
    assert!(
        matches!(&gift.peer,enums::InputPeer::User(p) if p.user_id==USER && p.access_hash==1001)
    );
    assert_eq!(gift.gift_id, 1);
    assert!(gift.hide_name && gift.include_upgrade);
    assert_eq!(gift.message.as_ref().expect("note").text, "🎁hi");
}

pub(super) fn form(amount: i64) -> Reply {
    let mut invoice = sample_invoice("XTR");
    invoice.test = false;
    invoice.prices = vec![types::LabeledPrice {
        label: "Daisy".into(),
        amount,
    }];
    Reply::Result(
        types::payments::PaymentFormStarGift {
            form_id: 711,
            invoice,
        }
        .to_bytes(),
    )
}

fn merchant(
    amount: i64,
    payment: impl Fn() -> Reply + Send + 'static,
) -> (SignedIn, Arc<AtomicUsize>) {
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&sent);
    let mut checked = false;
    let a = store(move |wire| {
        if let Ok(r) = payments::CheckCanSendGift::from_bytes(wire) {
            assert_eq!(r.gift_id, 1);
            checked = true;
            return Reply::Result(types::payments::CheckCanSendGiftResultOk.to_bytes());
        }
        if let Ok(request) = payments::GetPaymentForm::from_bytes(wire) {
            assert!(std::mem::take(&mut checked));
            invoice(&request.invoice);
            return form(amount);
        }
        if let Ok(request) = payments::SendStarsForm::from_bytes(wire) {
            assert_eq!(request.form_id, 711);
            invoice(&request.invoice);
            counter.fetch_add(1, Ordering::SeqCst);
            return payment();
        }
        assert!(payments::SendPaymentForm::from_bytes(wire).is_err());
        Reply::Silence
    });
    (a, sent)
}

fn review(a: &mut SignedIn) -> u64 {
    let first = shop(&a.client).expect("catalog").session;
    dispatch(a, Action::Review(first, draft()));
    assert!(a.tick_until(|c| shop(c).is_some_and(
        |s| matches!(&s.step,GiftStep::Confirm(q) if q.total==35 && q.draft==draft())
    )));
    let token = shop(&a.client).expect("confirmation").session;
    assert_ne!(first, token);
    token
}

#[test]
fn a_review_preserves_options_and_a_fresh_confirmation_pays_exactly_once() {
    let (mut app, sent) = merchant(35, paid);
    let previous = review(&mut app);
    dispatch(&mut app, Action::Back(previous));
    dispatch(&mut app, Action::Confirm(previous));
    let current = review(&mut app);
    dispatch(&mut app, Action::Confirm(previous));
    assert_eq!(sent.load(Ordering::SeqCst), 0);
    dispatch(&mut app, Action::Confirm(current));
    dispatch(&mut app, Action::Confirm(current));
    assert!(
        app.tick_until(|c| shop(c).is_some_and(|s| s.step == GiftStep::Payment(StarPayment::Paid)))
    );
    assert_eq!(sent.load(Ordering::SeqCst), 1);
}

#[test]
fn a_changed_total_invalidates_the_offer() {
    let (mut app, sent) = merchant(36, paid);
    let first = shop(&app.client).expect("catalog").session;
    dispatch(&mut app, Action::Review(first, draft()));
    assert!(app.tick_until(|c| {
        shop(c).is_some_and(|s| matches!(&s.step,GiftStep::Error(msg) if msg.contains("price")))
    }));
    let invalid = shop(&app.client).expect("order").session;
    dispatch(&mut app, Action::Confirm(invalid));
    assert_eq!(sent.load(Ordering::SeqCst), 0);
}

#[test]
fn expired_recipient_and_unknown_payment_never_trigger_resubmission() {
    let (mut app, sent) = merchant(35, || Reply::Disconnect);
    let current = review(&mut app);
    dispatch(&mut app, Action::Confirm(current));
    assert!(app.tick_until(|c| {
        shop(c).is_some_and(|s| s.step == GiftStep::Payment(StarPayment::Unconfirmed))
    }));
    dispatch(&mut app, Action::Confirm(current));
    assert_eq!(sent.load(Ordering::SeqCst), 1);
}

#[test]
fn closing_the_recipient_profile_cancels_the_unsubmitted_offer() {
    let (mut app, sent) = merchant(35, paid);
    let current = review(&mut app);
    app.client.dispatch(Command::CloseChatInfo);
    dispatch(&mut app, Action::Confirm(current));
    assert_eq!(sent.load(Ordering::SeqCst), 0);
}

#[test]
fn the_configured_note_limit_and_premium_requirement_apply_before_payment() {
    let mut app = store(|wire| {
        assert!(payments::CheckCanSendGift::from_bytes(wire).is_err());
        assert!(payments::GetPaymentForm::from_bytes(wire).is_err());
        Reply::Silence
    });
    let first = shop(&app.client).expect("catalog").session;
    dispatch(
        &mut app,
        Action::Review(
            first,
            GiftDraft {
                message: "🎁hey".into(),
                ..draft()
            },
        ),
    );
    assert_eq!(
        shop(&app.client).expect("no request").step,
        GiftStep::Choose
    );
    dispatch(
        &mut app,
        Action::Review(
            first,
            GiftDraft {
                id: 5,
                upgrade: false,
                ..draft()
            },
        ),
    );
    assert!(
        matches!(&shop(&app.client).expect("denied").step,GiftStep::Error(message) if message.contains("Premium"))
    );
}

#[test]
fn a_recipient_can_accept_gifts_without_displaying_any_and_can_disallow_them() {
    use crangram_client::GiftAccess;
    for (limited, unlimited, access) in [
        (false, false, Some(GiftAccess::All)),
        (false, true, Some(GiftAccess::Limited)),
        (true, false, Some(GiftAccess::Unlimited)),
        (true, true, None),
    ] {
        let mut app = super::profile_with(
            move |u| {
                u.stargifts_count = None;
                u.disallowed_gifts = Some(types::DisallowedGiftsSettings {
                    disallow_limited_stargifts: limited,
                    disallow_unlimited_stargifts: unlimited,
                    disallow_premium_gifts: false,
                    disallow_unique_stargifts: false,
                    disallow_stargifts_from_channels: false,
                });
            },
            move |wire| {
                if payments::GetStarGifts::from_bytes(wire).is_ok() {
                    assert!(access.is_some());
                    return catalog();
                }
                Reply::Silence
            },
        );
        let ext = &app
            .client
            .snapshot_ref()
            .chat_info
            .as_ref()
            .expect("profile")
            .extended;
        assert!(ext.gifts.is_none());
        assert_eq!(ext.gift_access, access);
        dispatch(&mut app, Action::Open(CHAT));
        if access.is_none() {
            assert!(shop(&app.client).is_none());
        } else {
            assert!(app.tick_until(|c| shop(c).is_some_and(|s| s.step == GiftStep::Choose)));
            let entries = &shop(&app.client).expect("catalog").designs;
            let expected: &[i64] = if unlimited {
                &[4]
            } else if limited {
                &[1, 5]
            } else {
                &[1, 4, 5]
            };
            assert_eq!(entries.iter().map(|d| d.id).collect::<Vec<_>>(), expected);
        }
    }
}

#[test]
fn telegram_can_decline_a_locked_design_before_invoice_creation() {
    let mut app = store(|wire| {
        if payments::CheckCanSendGift::from_bytes(wire).is_ok() {
            return Reply::Result(
                types::payments::CheckCanSendGiftResultFail {
                    reason: types::TextWithEntities {
                        text: "Wait for the next sale".into(),
                        entities: vec![],
                    },
                }
                .to_bytes(),
            );
        }
        assert!(payments::GetPaymentForm::from_bytes(wire).is_err());
        assert!(payments::SendStarsForm::from_bytes(wire).is_err());
        Reply::Silence
    });
    let first = shop(&app.client).expect("shop").session;
    dispatch(&mut app, Action::Review(first, draft()));
    assert!(app.tick_until(|c| {
        shop(c).is_some_and(|s| s.step == GiftStep::Error("Wait for the next sale".into()))
    }));
}

#[test]
fn a_declined_gift_cannot_reuse_a_payment_form() {
    for (error, status) in [
        ("BALANCE_TOO_LOW", StarPayment::LowBalance),
        ("STARGIFT_SOLD_OUT", StarPayment::RefreshRequired),
    ] {
        let (mut app, sent) = merchant(35, move || Reply::Error(400, error.into()));
        let id = review(&mut app);
        dispatch(&mut app, Action::Confirm(id));
        assert!(app.tick_until(|c| shop(c).is_some_and(|s| s.step == GiftStep::Payment(status))));
        dispatch(&mut app, Action::Confirm(id));
        assert_eq!(sent.load(Ordering::SeqCst), 1);
    }
}

mod auction;

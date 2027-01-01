//! Collectible transfers use simulated inventory and payment forms.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{GiftAction as Action, GiftStep, StarPayment};
use crangram_tl::api::functions::payments;

use super::{
    CHAT, Reply, SignedIn, TlDeserialize, TlSerialize, USER, enums, fixture, profile, profile_with,
    purchase::{dispatch, form, shop},
    regular, reply, saved, types,
};
use crate::{checkout::stars::paid, support::ACCOUNT};

fn own(fee: Option<i64>) -> types::SavedStarGift {
    let mut gift = fixture::collectible();
    if let enums::StarGift::Unique(g) = &mut gift {
        g.owner_address = None;
        g.gift_address = None;
        g.owner_id = Some(enums::Peer::User(types::PeerUser { user_id: ACCOUNT }));
    }
    let mut item = saved(gift, 51);
    item.unsaved = true;
    item.transfer_stars = fee;
    item
}

fn check_saved(g: &enums::InputSavedStarGift) {
    assert!(matches!(g,enums::InputSavedStarGift::User(u) if u.msg_id==51));
}
fn check_peer(p: &enums::InputPeer) {
    assert!(matches!(p,enums::InputPeer::User(u) if u.user_id==USER && u.access_hash==1001));
}
fn check_invoice(i: &enums::InputInvoice) {
    let enums::InputInvoice::StarGiftTransfer(t) = i else {
        panic!("transfer invoice")
    };
    check_saved(&t.stargift);
    check_peer(&t.to_id);
}

fn inventory(fee: Option<i64>, verified: Option<i64>, total: i64) -> (SignedIn, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let mut app = profile(move |q| {
        if let Ok(req) = payments::GetSavedStarGifts::from_bytes(q) {
            assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
            assert!(req.exclude_hosted && !req.exclude_unique && !req.exclude_unsaved);
            if req.offset.is_empty() {
                let mut blocked = own(None);
                blocked.can_transfer_at = Some(i32::MAX);
                let mut refunded = own(None);
                refunded.refunded = true;
                return Reply::Result(reply(
                    vec![blocked, refunded, saved(regular(), 12), own(Some(-1))],
                    Some("more"),
                ));
            }
            assert_eq!(req.offset, "more");
            return Reply::Result(reply(vec![own(fee)], None));
        }
        if let Ok(req) = payments::GetSavedStarGift::from_bytes(q) {
            assert_eq!(req.stargift.len(), 1);
            check_saved(&req.stargift[0]);
            return Reply::Result(reply(vec![own(verified)], None));
        }
        if let Ok(req) = payments::GetPaymentForm::from_bytes(q) {
            assert!(fee.is_some());
            check_invoice(&req.invoice);
            return form(total);
        }
        if let Ok(req) = payments::TransferStarGift::from_bytes(q) {
            assert!(fee.is_none());
            check_saved(&req.stargift);
            check_peer(&req.to_id);
            count.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    chats: vec![],
                    users: vec![],
                    date: 123,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = payments::SendStarsForm::from_bytes(q) {
            assert_eq!(fee, Some(total));
            assert_eq!(req.form_id, 711);
            check_invoice(&req.invoice);
            count.fetch_add(1, Ordering::SeqCst);
            return paid();
        }
        Reply::Silence
    });
    dispatch(&mut app, Action::OpenTransfers(CHAT));
    assert!(app.tick_until(|c| shop(c).is_some_and(
        |s| matches!(&s.step,GiftStep::Collectibles(items,Some(_)) if items.is_empty())
    )));
    let page = shop(&app.client).expect("inventory").session;
    dispatch(&mut app, Action::MoreTransfers(page));
    assert!(app.tick_until(|c|shop(c).is_some_and(|s|matches!(&s.step,GiftStep::Collectibles(items,None) if items.len()==1 && items[0].name=="Tulip #16"))));
    let current = shop(&app.client).expect("inventory").session;
    dispatch(&mut app, Action::ReviewTransfer(page, 45));
    dispatch(&mut app, Action::ReviewTransfer(current, 99));
    assert_eq!(shop(&app.client).expect("inventory").session, current);
    dispatch(&mut app, Action::ReviewTransfer(current, 45));
    (app, calls)
}

#[test]
fn only_a_fresh_confirmation_can_transfer_the_reviewed_collectible_once() {
    for fee in [None, Some(19)] {
        let (mut app, count) = inventory(fee, fee, 19);
        assert!(app.tick_until(|c|shop(c).is_some_and(|s|matches!(&s.step,GiftStep::ConfirmTransfer(g) if g.fee.map(|n|n.get().cast_signed())==fee))));
        let session = shop(&app.client).expect("confirmation").session;
        dispatch(&mut app, Action::Confirm(session));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        dispatch(&mut app, Action::ConfirmTransfer(session));
        dispatch(&mut app, Action::ConfirmTransfer(session));
        assert!(app.tick_until(|c| {
            shop(c).is_some_and(|s| s.step == GiftStep::TransferResult(StarPayment::Paid))
        }));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn cancel_or_a_change_in_ownership_terms_or_invoice_prevents_a_transfer() {
    for (fee, rechecked, total) in [(None, Some(6), 6), (Some(5), Some(5), 7), (None, None, 0)] {
        let (mut app, count) = inventory(fee, rechecked, total);
        assert!(app.tick_until(|c| shop(c).is_some_and(|s| if total == 0 {
            matches!(s.step, GiftStep::ConfirmTransfer(_))
        } else {
            matches!(s.step, GiftStep::Error(_))
        })));
        let id = shop(&app.client).expect("review").session;
        dispatch(&mut app, Action::Close(id));
        dispatch(&mut app, Action::ConfirmTransfer(id));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(shop(&app.client).is_none());
    }
}

#[test]
fn unique_gift_restriction_applies_even_when_standard_gifts_are_allowed() {
    let mut app = profile_with(
        |u| {
            u.disallowed_gifts = Some(types::DisallowedGiftsSettings {
                disallow_limited_stargifts: false,
                disallow_unlimited_stargifts: false,
                disallow_unique_stargifts: true,
                disallow_premium_gifts: false,
                disallow_stargifts_from_channels: false,
            });
        },
        |wire| {
            assert!(payments::GetSavedStarGifts::from_bytes(wire).is_err());
            assert!(payments::GetStarGifts::from_bytes(wire).is_err());
            Reply::Silence
        },
    );
    dispatch(&mut app, Action::OpenTransfers(CHAT));
    assert!(shop(&app.client).is_none());
    dispatch(&mut app, Action::Market(CHAT));
    assert!(shop(&app.client).is_none());
}

#[test]
fn a_channel_transfer_requires_an_enabled_broadcast_and_a_fresh_receipt() {
    use crangram_client::ClientCommand;
    use crangram_tl::api::functions::{channels::GetFullChannel, messages::GetDialogs};

    use crate::chat_settings::linked_profile::{
        COMMENTS, GROUP_CHAT, NEWS, NEWS_CHAT, detail, dialogs,
    };
    for (target, id, enabled) in [
        (GROUP_CHAT, COMMENTS, true),
        (NEWS_CHAT, NEWS, false),
        (NEWS_CHAT, NEWS, true),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let mut app = SignedIn::new(move |q| {
            if GetDialogs::from_bytes(q).is_ok_and(|req| req.folder_id != Some(1)) {
                return Reply::Result(dialogs());
            }
            if GetFullChannel::from_bytes(q).is_ok() {
                let mut result = detail(id, Some(if id == NEWS { COMMENTS } else { NEWS }));
                if let enums::ChatFull::ChannelFull(full) = &mut result.full_chat {
                    full.stargifts_available = enabled;
                }
                return Reply::Result(result.to_bytes());
            }
            if payments::GetSavedStarGifts::from_bytes(q).is_ok()
                || payments::GetSavedStarGift::from_bytes(q).is_ok()
            {
                assert!(enabled && id == NEWS);
                return Reply::Result(reply(vec![own(None)], None));
            }
            if let Ok(req) = payments::TransferStarGift::from_bytes(q) {
                check_saved(&req.stargift);
                assert!(
                    matches!(req.to_id,enums::InputPeer::Channel(p) if p.channel_id==NEWS && p.access_hash==70200)
                );
                count.fetch_add(1, Ordering::SeqCst);
                return Reply::Result(true.to_bytes());
            }
            Reply::Silence
        });
        assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
        app.client.dispatch(ClientCommand::OpenChatInfo(target));
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .chat_info
                .as_ref()
                .is_some_and(|p| p.chat == target && p.linked_chat_id.is_some())
        }));
        dispatch(&mut app, Action::OpenTransfers(target));
        if !enabled || id != NEWS {
            assert!(shop(&app.client).is_none());
            continue;
        }
        assert!(
            shop(&app.client).is_some(),
            "enabled channel should open the inventory"
        );
        assert!(
            app.tick_until(
                |c| shop(c).is_some_and(|s| matches!(s.step, GiftStep::Collectibles(..)))
            )
        );
        let offer = shop(&app.client).expect("inventory").session;
        dispatch(&mut app, Action::ReviewTransfer(offer, 45));
        assert!(app.tick_until(|c| {
            shop(c).is_some_and(|s| matches!(s.step, GiftStep::ConfirmTransfer(_)))
        }));
        let token = shop(&app.client).expect("transfer").session;
        dispatch(&mut app, Action::ConfirmTransfer(token));
        assert!(app.tick_until(|c| {
            shop(c).is_some_and(|s| s.step == GiftStep::TransferResult(StarPayment::Unconfirmed))
        }));
        dispatch(&mut app, Action::ConfirmTransfer(token));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

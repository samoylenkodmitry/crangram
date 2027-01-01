//! A new bid and an increase share the same explicit Stars confirmation.
use crangram_client::{
    AuctionBid, AuctionRound, BidReview, ChatId, GiftAction, GiftAuction, GiftShop,
};
use cranpose::prelude::{
    ImeAction, KeyboardOptions, KeyboardType, LaunchedEffect, Modifier, composable,
};

use super::{Editor, Message, Profile, Summary};
use crate::{
    checkout::Detail,
    deadline::rememberBeforeDeadline,
    schedule_picker::delivery_label,
    theme::CrangramPalette,
    widgets::{InputFieldSpec, PillButtonEnabled, StyledTextField},
};

#[composable]
pub(super) fn Round(
    shop: &GiftShop,
    chat: ChatId,
    a: &GiftAuction,
    editor: Editor,
    vm: Profile,
    palette: CrangramPalette,
) {
    let session = shop.session;
    let gift = a.gift_id;
    if let Some(design) = shop.designs.iter().find(|d| d.id == gift) {
        Summary(design, false, palette);
    }
    if a.acquired > 0 {
        crate::widgets::PillButton(
            format!("Gifts won: {}", a.acquired),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("auction-wins-open"),
            move || vm.get().on_gift(GiftAction::Wins(session)),
        );
    }
    if a.returned {
        Detail("Telegram returned your previous bid.".into(), palette);
    }
    if let AuctionRound::Finished(price) = a.round {
        Detail(
            format!("Auction ended · Average winning bid: {price} Stars"),
            palette,
        );
        return;
    }
    if !rememberBeforeDeadline(a.deadline()) {
        LaunchedEffect(session, async move |_| {
            vm.get().on_gift(GiftAction::Auction(session, gift));
        });
        return;
    }
    match a.round {
        AuctionRound::Upcoming(start) => {
            Detail(format!("Starts {}", delivery_label(start)), palette);
        }
        AuctionRound::Open {
            number,
            total,
            left,
            until,
            ..
        } => {
            Detail(format!("Round {number} of {total} · {left} left"), palette);
            Detail(format!("Round ends {}", delivery_label(until)), palette);
            if let Some(minimum) = a.minimum(chat) {
                Bid(shop, a, minimum, editor, vm, palette);
            } else {
                Detail(
                    "Your bid belongs to another recipient. Open their profile to raise it.".into(),
                    palette,
                );
            }
        }
        AuctionRound::Finished(_) => {}
    }
}

#[composable]
fn Bid(
    shop: &GiftShop,
    a: &GiftAuction,
    minimum: i64,
    editor: Editor,
    vm: Profile,
    palette: CrangramPalette,
) {
    let session = shop.session;
    let raise = a.standing.is_some();
    if let Some(current) = a.standing {
        Detail(format!("Current bid: {} Stars", current.amount), palette);
    }
    Detail(format!("Minimum bid: {minimum} Stars"), palette);
    StyledTextField(
        editor.amount,
        InputFieldSpec::single_line("Total bid in Stars").with_keyboard(KeyboardOptions {
            keyboard_type: KeyboardType::Number,
            ime_action: ImeAction::Done,
            auto_correct: false,
            ..KeyboardOptions::default()
        }),
        Modifier::empty()
            .fill_max_width()
            .test_tag("auction-amount"),
        palette,
    );
    let amount = editor
        .amount
        .text()
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= minimum);
    let valid = if raise {
        Detail("Your recipient and message stay the same.".into(), palette);
        true
    } else {
        Message(shop, editor, palette)
    };
    PillButtonEnabled(
        "Review bid".into(),
        palette.accent,
        palette.text_on_accent,
        valid && amount.is_some(),
        Modifier::empty().test_tag("auction-review"),
        move || {
            if let Some(amount) = amount {
                vm.get().on_gift(GiftAction::ReviewBid(
                    session,
                    AuctionBid {
                        amount,
                        hide_name: !raise && editor.hidden.get(),
                        message: if raise {
                            String::new()
                        } else {
                            editor.note.text()
                        },
                    },
                ));
            }
        },
    );
}

#[composable]
pub(super) fn Confirm(shop: &GiftShop, review: &BidReview, vm: Profile, palette: CrangramPalette) {
    let session = shop.session;
    if let Some(design) = shop.designs.iter().find(|d| d.id == review.auction.gift_id) {
        Summary(design, false, palette);
    }
    if !rememberBeforeDeadline(review.auction.deadline()) {
        Detail(
            "These terms expired. Reopen the auction to review the latest price.".into(),
            palette,
        );
        return;
    }
    if let AuctionRound::Open { number, total, .. } = review.auction.round {
        Detail(format!("Round {number} of {total}"), palette);
    }
    let bid = &review.bid;
    if let Some(previous) = review.auction.standing {
        Detail(format!("Current bid: {} Stars", previous.amount), palette);
    } else {
        if !bid.message.is_empty() {
            Detail(format!("Message: {}", bid.message), palette);
        }
        Detail(
            if bid.hide_name {
                "Only the recipient will see your name."
            } else {
                "Your name can appear on the recipient’s profile."
            }
            .into(),
            palette,
        );
    }
    Detail(format!("Total bid: {} Stars", bid.amount), palette);
    Detail("You cannot cancel a bid. It carries over to later rounds. Telegram refunds unsuccessful bids.".into(),palette);
    let label = if review.auction.standing.is_some() {
        format!("Add {} Stars", review.charge)
    } else {
        format!("Bid {} Stars", review.charge)
    };
    PillButtonEnabled(
        label,
        palette.accent,
        palette.text_on_accent,
        true,
        Modifier::empty().test_tag("auction-confirm"),
        move || vm.get().on_gift(GiftAction::Confirm(session)),
    );
}

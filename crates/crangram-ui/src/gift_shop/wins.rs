//! A single auction can contain prizes sent to several different recipients.
use std::sync::Arc;

use crangram_client::{AuctionWins, GiftAction, GiftShop, GiftStep};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Text, composable, rememberLazyListState,
    },
    text::FontWeight,
};

use super::{GiftDialog, Profile};
use crate::{
    checkout::Detail,
    schedule_picker::delivery_label,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(super) fn History(shop: Arc<GiftShop>, vm: Profile, palette: CrangramPalette) {
    let session = shop.session;
    let GiftStep::Wins(gift_id, rows) = &shop.step else {
        return;
    };
    let gift_id = *gift_id;
    let title = shop
        .designs
        .iter()
        .find(|d| d.id == gift_id)
        .map_or("Auction", |d| d.title.as_str());
    let rows = rows.clone();
    GiftDialog(
        session,
        "auction-wins",
        format!("{title} · Gifts won"),
        vm,
        palette,
        move || {
            match &rows {
                AuctionWins::Loading => Detail("Loading gifts…".into(), palette),
                AuctionWins::Failed => {
                    Detail("Telegram could not load these gifts.".into(), palette);
                    PillButton(
                        "Retry".into(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().test_tag("auction-wins-retry"),
                        move || vm.get().on_gift(GiftAction::Wins(session)),
                    );
                }
                AuctionWins::Ready(list) if list.is_empty() => {
                    Detail("No gifts yet.".into(), palette);
                }
                AuctionWins::Ready(list) => {
                    let items = Arc::clone(list);
                    LazyColumn(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        rememberLazyListState(),
                        LazyColumnSpec::new(),
                        move |scope| {
                            let rows = Arc::clone(&items);
                            scope.items(LazyItems::new(rows.len()), move |index| {
                                let data = Arc::clone(&rows);
                                Column(
                                    Modifier::empty().fill_max_width(),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                                    move || {
                                        let win = &data[index];
                                        let label = win.number.map_or_else(
                                            || win.recipient.clone(),
                                            |n| format!("#{n} · {}", win.recipient),
                                        );
                                        Text(
                                            label,
                                            Modifier::empty().padding_symmetric(0.0, 6.0),
                                            text_style(
                                                16.0,
                                                FontWeight::BOLD,
                                                palette.text_primary,
                                            ),
                                        );
                                        Detail(
                                            format!(
                                                "Round {} · Place {} · {} Stars",
                                                win.round, win.position, win.amount
                                            ),
                                            palette,
                                        );
                                        Detail(delivery_label(win.date), palette);
                                        if win.hidden {
                                            Detail(
                                                "Your name is hidden on the profile.".into(),
                                                palette,
                                            );
                                        }
                                        if let Some(note) = &win.message {
                                            Detail(note.clone(), palette);
                                        }
                                    },
                                );
                            });
                        },
                    );
                }
            }
            PillButton(
                "Back to auction".into(),
                palette.surface_elevated,
                palette.accent_text,
                Modifier::empty().test_tag("auction-wins-back"),
                move || vm.get().on_gift(GiftAction::Auction(session, gift_id)),
            );
        },
    );
}

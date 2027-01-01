//! Standard gifts use the same explicit review and payment feedback as Stars invoices.
pub(crate) mod auction;
mod resale;
mod wins;
use std::sync::Arc;

use crangram_client::{
    ChatId, ChatInfoView, GiftAction, GiftDesign, GiftDraft, GiftPrice, GiftShop, GiftStep,
};
use cranpose::{
    prelude::{
        Alignment, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, MutableState, Row, RowSpec, Text, TextFieldState,
        VerticalAlignment, composable, key, mutableStateOf, remember, rememberLazyListState,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    checkout::{Detail, payment_message},
    data::AppServices,
    payment_receipt::InvoiceDialog,
    presentation::ExtendedProfileViewModel,
    profile_gifts::GiftImage,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CheckPill, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier,
    },
};

type Profile = Handle<ExtendedProfileViewModel>;

#[derive(Clone, Copy, PartialEq)]
struct Editor {
    selected: MutableState<Option<i64>>,
    hidden: MutableState<bool>,
    upgrade: MutableState<bool>,
    note: TextFieldState,
    amount: TextFieldState,
}

#[composable]
pub(crate) fn SendGift(
    info: Arc<ChatInfoView>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let chat = info.chat;
    let vm = viewModel(chat, move |scope| {
        ExtendedProfileViewModel::new(scope, services.get().as_ref())
    });
    if info.extended.gift_access.is_some() {
        PillButton(
            "Send Gift".into(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty().test_tag("send-gift"),
            move || vm.get().on_gift(GiftAction::Open(chat)),
        );
    }
    if info.extended.accepts_collectibles {
        PillButton(
            "Collectible marketplace".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("gift-market"),
            move || vm.get().on_gift(GiftAction::Market(chat)),
        );
        PillButton(
            "Transfer collectible".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("transfer-gift"),
            move || vm.get().on_gift(GiftAction::OpenTransfers(chat)),
        );
    }
    let Some(order) = &info.extended.gift_shop else {
        return;
    };
    let premium = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .get()
        .is_some_and(|p| p.premium);
    let name = info.username.as_ref().map_or_else(
        || info.title.clone(),
        |handle| format!("{} (@{handle})", info.title),
    );
    let order = Arc::clone(order);
    key(chat, move || {
        let editor = remember(|| Editor {
            selected: mutableStateOf(None),
            hidden: mutableStateOf(false),
            upgrade: mutableStateOf(false),
            note: TextFieldState::new(""),
            amount: TextFieldState::new(""),
        })
        .with(|state| *state);
        let session = order.session;
        if matches!(order.step, GiftStep::Wins(..)) {
            wins::History(Arc::clone(&order), vm, palette);
            return;
        }
        if order.step == GiftStep::Choose
            && editor.selected.get().is_none()
            && !order.designs.is_empty()
        {
            Catalog(Arc::clone(&order), editor, premium, vm, palette);
            return;
        }
        let shop = Arc::clone(&order);
        let recipient = name.clone();
        key(session, move || {
            let data = Arc::clone(&shop);
            let title = recipient.clone();
            InvoiceDialog(
                "gift-order",
                palette,
                Callback::new(move || vm.get().on_gift(GiftAction::Close(session))),
                move || {
                    Order(&data, chat, &title, editor, vm, palette);
                },
            );
        });
    });
}

#[composable]
fn Catalog(
    order: Arc<GiftShop>,
    editor: Editor,
    premium: bool,
    vm: Profile,
    palette: CrangramPalette,
) {
    let id = order.session;
    GiftDialog(
        id,
        "gift-catalog",
        if order
            .designs
            .first()
            .is_some_and(|d| matches!(d.price, GiftPrice::Resale(_)))
        {
            "Collectible gifts"
        } else {
            "Choose a gift"
        }
        .into(),
        vm,
        palette,
        move || {
            let rows = Arc::clone(&order.designs);
            LazyColumn(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .clip_to_bounds(),
                rememberLazyListState(),
                LazyColumnSpec::new(),
                move |scope| {
                    let items = Arc::clone(&rows);
                    let keys = Arc::clone(&rows);
                    scope.items(
                        LazyItems::new(items.len()).key(move |i| keys[i].id.cast_unsigned()),
                        move |i| {
                            let gifts = Arc::clone(&items);
                            Row(
                                Modifier::empty()
                                    .fill_max_width()
                                    .padding_symmetric(0.0, 6.0),
                                RowSpec::new()
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let gift = &gifts[i];
                                    if let Some(image) = &gift.thumbnail {
                                        GiftImage(&gift.title, image);
                                    }
                                    let gift_id = gift.id;
                                    let mut label = price_label(gift);
                                    let auction = gift.price == GiftPrice::Auction;
                                    let resale = matches!(gift.price, GiftPrice::Resale(_));
                                    if let Some(left) = gift.remaining {
                                        label.push_str(&format!(" · {left} left"));
                                    }
                                    if gift.premium {
                                        label.push_str(" · Premium");
                                    }
                                    PillButtonEnabled(
                                        label,
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        premium || !gift.premium,
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag(format!("gift-design-{gift_id}")),
                                        move || {
                                            editor.upgrade.set(false);
                                            if resale {
                                                vm.get().on_gift(GiftAction::Listings(id, gift_id));
                                            } else if auction {
                                                editor.amount.set_text("");
                                                editor.note.set_text("");
                                                editor.hidden.set(false);
                                                vm.get().on_gift(GiftAction::Auction(id, gift_id));
                                            } else {
                                                editor.selected.set(Some(gift_id));
                                            }
                                        },
                                    );
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn GiftDialog(
    id: u64,
    tag: &'static str,
    title: String,
    vm: Profile,
    palette: CrangramPalette,
    content: impl Fn() + Clone + 'static,
) {
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_gift(GiftAction::Close(id)),
        move || {
            let title = title.clone();
            let body = content.clone();
            Column(
                glass_modal_modifier(
                    Modifier::empty()
                        .width_in(0.0, 480.0)
                        .height_in(0.0, 600.0)
                        .fill_max_width()
                        .test_tag(tag),
                    22.0,
                    palette,
                )
                .padding(14.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    Text(
                        title.clone(),
                        Modifier::empty(),
                        text_style(18.0, FontWeight::BOLD, palette.text_primary),
                    );
                    body();
                    Close(id, vm, palette);
                },
            );
        },
    );
}

#[composable]
fn Close(id: u64, vm: Profile, palette: CrangramPalette) {
    PillButton(
        "Close".into(),
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag("gift-close"),
        move || vm.get().on_gift(GiftAction::Close(id)),
    );
}

#[composable]
fn Order(
    shop: &GiftShop,
    chat: ChatId,
    recipient: &str,
    editor: Editor,
    vm: Profile,
    palette: CrangramPalette,
) {
    let session = shop.session;
    let heading = if shop.test { "Test gift" } else { "Gift" };
    Text(
        format!("{heading} for {recipient}"),
        Modifier::empty(),
        text_style(18.0, FontWeight::BOLD, palette.text_primary),
    );
    let detail = |text: &str| Detail(text.to_owned(), palette);
    match &shop.step {
        GiftStep::LoadingResale(_) => detail("Loading collectible gifts…"),
        GiftStep::Market(page) => resale::Offers(shop, page, editor, vm, palette),
        GiftStep::CheckingResale(_) => detail("Checking the listing price…"),
        GiftStep::ConfirmResale(review) => resale::Review(session, review, vm, palette),
        GiftStep::Collectibles(gifts, cursor) => {
            detail("Choose a collectible from your gifts.");
            if gifts.is_empty() {
                detail("No transferable gifts on this page.");
            }
            for gift in gifts.iter() {
                let id = gift.id;
                PillButton(
                    format!("{} · {}", gift.name, gift.cost()),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag(format!("gift-transfer-select-{id}")),
                    move || vm.get().on_gift(GiftAction::ReviewTransfer(session, id)),
                );
            }
            if cursor.is_some() {
                PillButton(
                    "More collectibles".into(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag("gift-transfer-more"),
                    move || vm.get().on_gift(GiftAction::MoreTransfers(session)),
                );
            }
        }
        GiftStep::CheckingTransfer(_) => detail("Checking ownership and transfer fee…"),
        GiftStep::ConfirmTransfer(gift) => {
            Detail(format!("Transfer {} to {recipient}?", gift.name), palette);
            detail("The recipient will own this collectible. You cannot undo the transfer.");
            let label = if gift.fee.is_some() {
                format!("Transfer for {}", gift.cost())
            } else {
                "Transfer for free".into()
            };
            PillButton(
                label,
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("gift-transfer-confirm"),
                move || vm.get().on_gift(GiftAction::ConfirmTransfer(session)),
            );
        }
        GiftStep::TransferResult(status) => {
            use crangram_client::StarPayment;
            detail(match status {
                StarPayment::Sending => {
                    "Telegram is processing the transfer. Closing this window cannot cancel it."
                }
                StarPayment::Paid => "Telegram confirmed the transfer.",
                StarPayment::Unconfirmed => {
                    "Check your gifts before trying again. Telegram did not confirm the transfer."
                }
                StarPayment::Offline => "Reconnect to Telegram to start the transfer.",
                StarPayment::RefreshRequired => {
                    "The gift or its price changed. Reopen your collectibles."
                }
                StarPayment::LowBalance => payment_message(*status),
            });
        }
        GiftStep::Wins(..) => return,
        GiftStep::LoadingAuction(_) => detail("Loading auction…"),
        GiftStep::Auction(data) => auction::Round(shop, chat, data, editor, vm, palette),
        GiftStep::CheckingBid(_) => detail("Checking bid and price…"),
        GiftStep::ConfirmBid(review) => auction::Confirm(shop, review, vm, palette),
        GiftStep::Loading => detail("Loading gifts…"),
        GiftStep::Checking(_) => detail("Checking availability and price…"),
        GiftStep::Choose => {
            if let Some(design) = shop
                .designs
                .iter()
                .find(|g| Some(g.id) == editor.selected.get())
            {
                Edit(design, shop, editor, vm, palette);
            } else {
                detail("No gifts are available for this recipient.");
            }
        }
        GiftStep::Confirm(quote) => {
            let draft = &quote.draft;
            if let Some(design) = shop.designs.iter().find(|d| d.id == draft.id) {
                Summary(design, draft.upgrade, palette);
                if !draft.message.is_empty() {
                    Detail(format!("Message: {}", draft.message), palette);
                }
                detail(if draft.hide_name {
                    "Only the recipient will see your name."
                } else {
                    "Your name can appear on the recipient’s profile."
                });
                PillButton(
                    format!("Send for {} Stars", quote.total),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty().test_tag("gift-confirm"),
                    move || vm.get().on_gift(GiftAction::Confirm(session)),
                );
            }
        }
        GiftStep::Error(message) => detail(message),
        GiftStep::Payment(status) => detail(payment_message(*status)),
    }
    if matches!(
        shop.step,
        GiftStep::Confirm(_)
            | GiftStep::Market(_)
            | GiftStep::CheckingResale(_)
            | GiftStep::ConfirmResale(_)
            | GiftStep::Error(_)
            | GiftStep::Auction(_)
            | GiftStep::ConfirmBid(_)
            | GiftStep::CheckingBid(_)
    ) && !shop.designs.is_empty()
    {
        PillButton(
            "Back".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("gift-back"),
            move || vm.get().on_gift(GiftAction::Back(session)),
        );
    }
    Close(session, vm, palette);
}

fn price_label(design: &GiftDesign) -> String {
    match design.price {
        GiftPrice::Fixed(price) => format!("{} · {price} Stars", design.title),
        GiftPrice::Auction => format!("{} · Auction", design.title),
        GiftPrice::Resale(price) => format!("{} · From {price} Stars", design.title),
    }
}

#[composable]
fn Summary(design: &GiftDesign, upgrade: bool, palette: CrangramPalette) {
    if let Some(bytes) = &design.thumbnail {
        GiftImage(&design.title, bytes);
    }
    Detail(price_label(design), palette);
    if upgrade && let Some(cost) = design.upgrade {
        Detail(format!("Prepaid upgrade · {cost} Stars"), palette);
    }
}

#[composable]
fn Edit(
    design: &GiftDesign,
    shop: &GiftShop,
    editor: Editor,
    vm: Profile,
    palette: CrangramPalette,
) {
    Summary(design, false, palette);
    let id = design.id;
    let session = shop.session;
    let note_valid = Message(shop, editor, palette);
    Extras(design, editor, palette);
    PillButtonEnabled(
        "Review gift".into(),
        palette.accent,
        palette.text_on_accent,
        note_valid,
        Modifier::empty().test_tag("gift-review"),
        move || {
            vm.get().on_gift(GiftAction::Review(
                session,
                GiftDraft {
                    id,
                    message: editor.note.text(),
                    hide_name: editor.hidden.get(),
                    upgrade: editor.upgrade.get(),
                },
            ));
        },
    );
    PillButton(
        "Choose another gift".into(),
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag("gift-change"),
        move || editor.selected.set(None),
    );
}

#[composable]
fn Note(shop: &GiftShop, editor: Editor, palette: CrangramPalette) -> bool {
    let length = editor.note.text().encode_utf16().count();
    let limit = shop.note_limit.unwrap_or_default() as usize;
    if limit > 0 {
        StyledTextField(
            editor.note,
            InputFieldSpec::multiline("Gift message", 3),
            Modifier::empty().fill_max_width().test_tag("gift-message"),
            palette,
        );
        Detail(format!("{length} / {limit}"), palette);
    } else {
        Detail("Gift messages are unavailable.".into(), palette);
    }
    length <= limit
}

#[composable]
fn Message(shop: &GiftShop, editor: Editor, palette: CrangramPalette) -> bool {
    let valid = Note(shop, editor, palette);
    CheckPill(
        "Hide my name on the profile".into(),
        editor.hidden.get(),
        palette.surface_elevated,
        palette.text_primary,
        Modifier::empty().test_tag("gift-private"),
        move || editor.hidden.set(!editor.hidden.get()),
    );
    Detail("The recipient can still see your name.".into(), palette);
    valid
}

#[composable]
fn Extras(design: &GiftDesign, editor: Editor, palette: CrangramPalette) {
    if let Some(price) = design.upgrade {
        CheckPill(
            format!("Prepay upgrade · {price} Stars"),
            editor.upgrade.get(),
            palette.surface_elevated,
            palette.text_primary,
            Modifier::empty().test_tag("gift-upgrade"),
            move || editor.upgrade.set(!editor.upgrade.get()),
        );
    }
}

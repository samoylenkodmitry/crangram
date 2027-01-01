//! The marketplace shows personal attribution only after an explicit choice.
use crangram_client::{GiftAction, GiftShop, ResaleDraft, ResalePage, ResaleReview};
use cranpose::prelude::{Modifier, composable, rememberMutableStateOf};

use super::{
    CheckPill, CrangramPalette, Detail, Editor, Note, PillButton, PillButtonEnabled, Profile,
};

#[composable]
pub(super) fn Offers(
    shop: &GiftShop,
    page: &ResalePage,
    editor: Editor,
    vm: Profile,
    palette: CrangramPalette,
) {
    let choice = rememberMutableStateOf(|| None);
    let signed = rememberMutableStateOf(|| false);
    let id = shop.session;
    if let Some(item) = page.items.iter().find(|item| Some(item.id) == choice.get()) {
        Detail(format!("{} · {} Stars", item.name, item.stars), palette);
        let valid = Note(shop, editor, palette);
        CheckPill(
            "Add my signature".into(),
            signed.get(),
            palette.surface_elevated,
            palette.text_primary,
            Modifier::empty().test_tag("resale-sign"),
            move || signed.set(!signed.get()),
        );
        let gift = item.id;
        PillButtonEnabled(
            "Review gift".into(),
            palette.accent,
            palette.text_on_accent,
            valid,
            Modifier::empty().test_tag("resale-review"),
            move || {
                vm.get().on_gift(GiftAction::ReviewResale(
                    id,
                    ResaleDraft {
                        id: gift,
                        signed: signed.get(),
                        message: editor.note.text(),
                    },
                ));
            },
        );
        PillButton(
            "Other listings".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("resale-other"),
            move || choice.set(None),
        );
        return;
    }
    Detail("Collectibles priced in Stars".into(), palette);
    if page.items.is_empty() {
        Detail("No available listings on this page.".into(), palette);
    }
    for item in &page.items {
        let gift = item.id;
        PillButton(
            format!("{} · {} Stars", item.name, item.stars),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag(format!("resale-item-{gift}")),
            move || {
                editor.note.set_text("");
                signed.set(false);
                choice.set(Some(gift));
            },
        );
    }
    if page.next.is_some() {
        let design = page.design;
        PillButton(
            "More listings".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("resale-more"),
            move || vm.get().on_gift(GiftAction::Listings(id, design)),
        );
    }
}

#[composable]
pub(super) fn Review(id: u64, review: &ResaleReview, vm: Profile, palette: CrangramPalette) {
    Detail(review.item.name.clone(), palette);
    Detail(
        if review.draft.signed {
            "The gift will include your signature."
        } else {
            "The gift will have no signature."
        }
        .into(),
        palette,
    );
    if !review.draft.message.is_empty() {
        Detail(review.draft.message.clone(), palette);
    }
    PillButton(
        format!("Buy for {} Stars", review.item.stars),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty().test_tag("resale-confirm"),
        move || vm.get().on_gift(GiftAction::Confirm(id)),
    );
}

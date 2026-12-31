//! Review public business addresses and map pins before publication.
use cranpose::prelude::{
    Column, ColumnSpec, LinearArrangement, Modifier, ScrollState, TextFieldState, composable, key,
    remember,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use super::business_fields::{Choice, Hint};
use crate::{
    presentation::{AddressReview, BusinessAddressEditor as Editor, SettingsViewModel},
    theme::CrangramPalette,
    widgets::{InputFieldSpec, StyledTextField},
};

#[composable]
pub(super) fn BusinessAddressPage(vm: Handle<SettingsViewModel>, p: CrangramPalette) {
    super::AccountPage(
        "Business address",
        "business-address-back",
        vm,
        p,
        move || {
            let details = vm.get().account_details().collectAsStateWithLifecycle();
            let previous = details.read(|s| s.business_address.clone());
            key(previous.clone(), move || {
                let initial = previous.clone();
                ViewModelStoreOwner(move || {
                    let prior = initial.clone();
                    let editor = viewModel("business-address-editor", move |scope| {
                        vm.get().business_address_editor(scope, prior)
                    });
                    let scroll = remember(|| ScrollState::new(0.)).with(|s| *s);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.)
                            .vertical_scroll(scroll, false)
                            .test_tag("business-address-list"),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.)),
                        move || Contents(vm, editor, p),
                    );
                });
            });
        },
    );
}

#[composable]
fn Contents(vm: Handle<SettingsViewModel>, editor: Handle<Editor>, p: CrangramPalette) {
    let details = vm.get().account_details().collectAsStateWithLifecycle();
    let state = editor.get();
    let old = state.previous();
    let position = old
        .and_then(crangram_client::BusinessAddress::pin)
        .map(crangram_client::BusinessPoint::degrees);
    let text =
        remember(|| TextFieldState::new(old.map_or("", crangram_client::BusinessAddress::address)))
            .with(|v| *v);
    let lat =
        remember(|| TextFieldState::new(position.map(|(a, _)| a.to_string()).unwrap_or_default()))
            .with(|v| *v);
    let lon =
        remember(|| TextFieldState::new(position.map(|(_, b)| b.to_string()).unwrap_or_default()))
            .with(|v| *v);
    let review = state.review().collectAsStateWithLifecycle().get();
    if details.read(|s| s.loading || s.busy) {
        Hint("Updating business address…", p);
        return;
    }
    if let Some(message) = details.read(|s| s.error.clone().or_else(|| s.status_message.clone())) {
        Hint(message, p);
    }
    if !details.read(|s| s.loaded) {
        Choice(
            "Refresh".into(),
            "business-address-reload",
            false,
            p,
            move || vm.get().on_open_business_address(),
        );
        return;
    }
    match review {
        AddressReview::Publish(ref place) => {
            Hint("Publish this address on your public profile?", p);
            Hint(place.address(), p);
            if let Some(point) = place.pin() {
                let (a, b) = point.degrees();
                Hint(
                    format!("Map pin · {a}, {b}. People nearby may discover your business."),
                    p,
                );
            } else if position.is_some() {
                Hint("This change removes the map pin.", p);
            }
        }
        AddressReview::Remove => Hint("Remove your public address and map pin?", p),
        AddressReview::Invalid(_) | AddressReview::Editing => {
            Hint(
                "Your address will appear on your public profile. Leave both coordinates empty to omit a map pin.",
                p,
            );
            for (field, label, tag) in [
                (text, "Public address", "business-address-text"),
                (lat, "Latitude (optional)", "business-address-lat"),
                (lon, "Longitude (optional)", "business-address-lon"),
            ] {
                StyledTextField(
                    field,
                    InputFieldSpec::single_line(label),
                    Modifier::empty().fill_max_width().test_tag(tag),
                    p,
                );
            }
            crate::location_fields::FillCurrentLocation(lat, lon, p);
            if let AddressReview::Invalid(error) = review {
                Hint(error, p);
            }
            Choice(
                "Review changes".into(),
                "business-address-review",
                true,
                p,
                move || {
                    editor
                        .get()
                        .on_review(&text.text(), &lat.text(), &lon.text());
                },
            );
            if old.is_some() {
                Choice(
                    "Remove address".into(),
                    "business-address-remove",
                    false,
                    p,
                    move || editor.get().on_remove(),
                );
            }
            return;
        }
    }
    let confirm = if matches!(review, AddressReview::Remove) {
        "Confirm removal"
    } else {
        "Publish address"
    };
    Choice(
        confirm.into(),
        "business-address-confirm",
        true,
        p,
        move || editor.get().on_confirm(),
    );
    Choice(
        "Cancel".into(),
        "business-address-cancel",
        false,
        p,
        move || editor.get().on_cancel(),
    );
}

//! Keep the narrow phone-only action separate from a full contact reset.

use crangram_client::AccountKey;
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Text, TextWithOptions, composable, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    data::PickerAccess,
    list_actions::ActionDialog,
    presentation::{ContactReview, SettingsViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConfirmActionDialog, PillButton, PillButtonEnabled, glass_modal_modifier,
        single_line_options,
    },
};

#[composable]
pub(super) fn RemovalChoices(
    account: AccountKey,
    vm: Handle<SettingsViewModel>,
    busy: bool,
    palette: CrangramPalette,
) {
    let confirm = rememberMutableStateOf(|| false);
    let access = rememberMutableStateOf(|| None::<PickerAccess>);
    let review = rememberMutableStateOf(|| None::<ContactReview>);
    PillButtonEnabled(
        "Remove Numbers Without Telegram Accounts".into(),
        palette.surface,
        palette.danger_red,
        !busy,
        Modifier::empty()
            .fill_max_width()
            .test_tag("settings-contacts-reset-saved"),
        move || {
            if let Some(grant) = vm.get().contacts_access(account) {
                access.set(Some(grant));
                confirm.set(true);
            }
        },
    );
    ConfirmActionDialog(
        confirm,
        "contacts-reset",
        "Turn off sync and remove saved numbers without Telegram accounts? Telegram contacts and device contacts will stay.",
        "Remove Saved Numbers",
        palette,
        move || {
            if let Some(grant) = access.update(Option::take) {
                vm.get().on_remove_saved_numbers(&grant);
            }
        },
    );
    PillButtonEnabled(
        "Review All Synced Contacts".into(),
        palette.surface,
        palette.danger_red,
        !busy,
        Modifier::empty()
            .fill_max_width()
            .test_tag("settings-contacts-review-all"),
        move || review.set(vm.get().on_review_contacts(account)),
    );
    let Some(shown) = review.get() else {
        return;
    };
    let dismiss = move || review.set(None);
    ActionDialog(Callback::new(dismiss), move |place| {
        let shown = shown.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(16.0)
                    .width_in(0.0, 420.0)
                    .test_tag("contacts-all-dialog"),
                22.0,
                palette,
            )
            .padding(16.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
            move || {
                Text(
                    format!("Remove all {} Telegram contacts?", shown.len()),
                    Modifier::empty(),
                    text_style(18.0, FontWeight::BOLD, palette.text_primary),
                );
                Text(
                    "This turns off sync here. Telegram removes saved numbers and everyone listed below, including manually added contacts. Chats and device contacts stay. Other devices can sync again.",
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
                ReviewedContacts(shown.clone(), palette);
                PillButtonEnabled(
                    "Remove All Contacts".into(),
                    palette.danger_red,
                    palette.text_on_accent,
                    !busy,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("contacts-all-confirm"),
                    {
                        let selection = shown.clone();
                        move || {
                            if review.get_non_reactive().as_ref() == Some(&selection)
                                && let Some(approved) = review.update(Option::take)
                            {
                                vm.get().on_remove_reviewed(approved);
                            }
                        }
                    },
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("contacts-all-cancel"),
                    dismiss,
                );
            },
        );
    });
}

#[composable]
fn ReviewedContacts(shown: ContactReview, palette: CrangramPalette) {
    LazyColumn(
        Modifier::empty()
            .fill_max_width()
            .weight(1.0)
            .test_tag("contacts-all-list"),
        rememberLazyListState(),
        LazyColumnSpec::new(),
        move |scope| {
            let rows = shown.clone();
            let keys = rows.clone();
            scope.items(
                LazyItems::new(rows.len()).key(move |index| keys.row(index).user_id as u64),
                move |index| {
                    let row = rows.row(index);
                    let name = if let Some(username) = &row.username {
                        format!("{} · @{username}", row.name)
                    } else {
                        row.name.clone()
                    };
                    TextWithOptions(
                        name,
                        Modifier::empty()
                            .fill_max_width()
                            .padding_symmetric(4.0, 10.0),
                        text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
        },
    );
}

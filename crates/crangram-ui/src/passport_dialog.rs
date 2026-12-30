// Liquid Glass Telegram Passport secure document vault & third-party bot
// authorization review modal (`README.md:1137`).

use crangram_client::{
    ClientCommand, PassportAuthFormView, PassportFieldValues, PassportValueKind, PassportVaultEntry,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, MutableState,
        Row, RowSpec, ScrollState, Text, TextFieldState, TextObfuscationMode, VerticalAlignment,
        composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    theme::{CrangramPalette, text_style},
    widgets::{
        ConfirmActionRow, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, SecureFieldSpec, StyledSecureField, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn PassportSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let state = services
        .get()
        .telegram
        .passport()
        .collectAsStateWithLifecycle()
        .get();
    if !state.open {
        return;
    }
    PassportDialog(services, state, palette);
}

#[composable]
fn PassportDialog(
    services: Handle<AppServices>,
    state: crangram_client::PassportState,
    palette: CrangramPalette,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let password_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let reveal_pw = rememberMutableStateOf(|| false);
    let selected_kind = rememberMutableStateOf(|| PassportValueKind::PersonalDetails);
    let confirm_delete_kind = rememberMutableStateOf(|| None::<PassportValueKind>);
    let first_name_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let last_name_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let doc_no_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let country_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let street_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let city_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let contact_field = remember(|| TextFieldState::new("")).with(|s| *s);

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::ClosePassport);
        },
        move || {
            let st = state.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("passport-dialog")
                        .width_in(310.0, 480.0)
                        .height_in(0.0, 680.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = st.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let st = st_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Telegram Passport",
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || {
                                            services
                                                .get()
                                                .telegram
                                                .dispatch(ClientCommand::ClosePassport);
                                        },
                                    );
                                },
                            );

                            Text(
                                "End-to-end encrypted identity vault for sharing verified documents with services you approve.",
                                Modifier::empty(),
                                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                            );

                            if let Some(err) = &st.error {
                                Text(
                                    err.clone(),
                                    Modifier::empty().test_tag("passport-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = &st.status_message {
                                Text(
                                    msg.clone(),
                                    Modifier::empty().test_tag("passport-status"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }
                            if st.busy {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(18.0, 18.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Syncing with Telegram Passport…",
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            }

                            if let Some(form) = st.auth_form.clone() {
                                PassportAuthReviewCard(services, form, st.busy, palette);
                                GlassHairline(palette, 0.0, 0.0);
                            }

                            if !st.unlocked {
                                PassportUnlockCard(
                                    services,
                                    password_field,
                                    reveal_pw,
                                    st.busy,
                                    palette,
                                );
                            } else {
                                PassportVaultSection(
                                    services,
                                    st.entries.clone(),
                                    st.busy,
                                    selected_kind,
                                    confirm_delete_kind,
                                    PassportEditorFields {
                                        first_name: first_name_field,
                                        last_name: last_name_field,
                                        doc_no: doc_no_field,
                                        country: country_field,
                                        street: street_field,
                                        city: city_field,
                                        contact: contact_field,
                                    },
                                    palette,
                                );
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn PassportUnlockCard(
    services: Handle<AppServices>,
    password_field: TextFieldState,
    reveal_pw: MutableState<bool>,
    busy: bool,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("passport-unlock-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Unlock Passport Vault",
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledSecureField(
                password_field,
                SecureFieldSpec::new(
                    "Cloud password",
                    if reveal_pw.get() {
                        TextObfuscationMode::Visible
                    } else {
                        TextObfuscationMode::Hidden
                    },
                )
                .with_reveal_toggle(reveal_pw),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("passport-password-input"),
                palette,
            );
            PillButtonEnabled(
                "Unlock Vault".to_owned(),
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("passport-unlock-btn"),
                move || {
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::UnlockPassport {
                            password: password_field.text(),
                        });
                },
            );
        },
    );
}

#[composable]
fn PassportAuthReviewCard(
    services: Handle<AppServices>,
    form: PassportAuthFormView,
    busy: bool,
    palette: CrangramPalette,
) {
    let all_ready = form
        .required_items
        .iter()
        .all(|item| item.present_in_vault && item.error_message.is_none());
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.accent_soft)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("passport-auth-review"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                format!("{} requests Passport access", form.bot_name),
                Modifier::empty().test_tag("passport-auth-bot-name"),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            if let Some(url) = &form.privacy_policy_url {
                Text(
                    format!("Privacy policy: {url}"),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            for item in form.required_items.clone() {
                let status = if let Some(err) = &item.error_message {
                    format!("Error: {err}")
                } else if item.present_in_vault {
                    "Ready in vault".to_owned()
                } else {
                    "Missing — add below".to_owned()
                };
                let color = if item.error_message.is_some() || !item.present_in_vault {
                    palette.danger_red
                } else {
                    palette.accent_text
                };
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            item.kind.label(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        Text(
                            status.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::MEDIUM, color),
                        );
                    },
                );
            }
            if form.accepted {
                Text(
                    "Authorization approved and sent.",
                    Modifier::empty().test_tag("passport-auth-approved"),
                    text_style(12.5, FontWeight::BOLD, palette.accent_text),
                );
            } else {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        PillButtonEnabled(
                            "Authorize & Share".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            !busy && all_ready,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("passport-auth-accept-btn"),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::AcceptPassportAuthorization);
                            },
                        );
                        PillButton(
                            "Decline".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("passport-auth-decline-btn"),
                            move || {
                                services
                                    .get()
                                    .telegram
                                    .dispatch(ClientCommand::DismissPassportAuthForm);
                            },
                        );
                    },
                );
            }
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct PassportEditorFields {
    first_name: TextFieldState,
    last_name: TextFieldState,
    doc_no: TextFieldState,
    country: TextFieldState,
    street: TextFieldState,
    city: TextFieldState,
    contact: TextFieldState,
}

#[composable]
fn PassportVaultSection(
    services: Handle<AppServices>,
    entries: Vec<PassportVaultEntry>,
    busy: bool,
    selected_kind: MutableState<PassportValueKind>,
    confirm_delete_kind: MutableState<Option<PassportValueKind>>,
    fields: PassportEditorFields,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("passport-vault-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Text(
                format!("Stored Records ({})", entries.len()),
                Modifier::empty(),
                text_style(13.0, FontWeight::BOLD, palette.text_secondary),
            );
            if entries.is_empty() {
                Text(
                    "No documents stored yet. Add an identity record below.",
                    Modifier::empty().test_tag("passport-vault-empty"),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for entry in entries.clone() {
                    let kind = entry.kind;
                    let summary = entry.fields.summary(kind);
                    let confirming = confirm_delete_kind.get() == Some(kind);
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .background(palette.surface)
                            .rounded_corners(12.0)
                            .padding(10.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                        move || {
                            let summary_row = summary.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let s = summary_row.clone();
                                    Column(
                                        Modifier::empty().weight(1.0),
                                        ColumnSpec::new()
                                            .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                        move || {
                                            Text(
                                                kind.label(),
                                                Modifier::empty(),
                                                text_style(
                                                    13.0,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.text_primary,
                                                ),
                                            );
                                            Text(
                                                s.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    11.5,
                                                    FontWeight::NORMAL,
                                                    palette.text_muted,
                                                ),
                                            );
                                        },
                                    );
                                    if !confirming {
                                        PillButtonEnabled(
                                            "Delete".to_owned(),
                                            palette.danger_soft,
                                            palette.danger_red,
                                            !busy,
                                            Modifier::empty().test_tag(format!(
                                                "passport-delete-{}",
                                                kind.scope_key()
                                            )),
                                            move || confirm_delete_kind.set(Some(kind)),
                                        );
                                    }
                                },
                            );
                            if confirming {
                                ConfirmActionRow(
                                    "Remove this record from Telegram Passport?",
                                    "Confirm Delete",
                                    palette,
                                    move || {
                                        confirm_delete_kind.set(None);
                                        services
                                            .get()
                                            .telegram
                                            .dispatch(ClientCommand::DeletePassportValue { kind });
                                    },
                                    move || confirm_delete_kind.set(None),
                                );
                            }
                        },
                    );
                }
            }

            GlassHairline(palette, 0.0, 0.0);
            Text(
                "Add or Update Record",
                Modifier::empty(),
                text_style(13.0, FontWeight::BOLD, palette.text_secondary),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for &kind in PassportValueKind::ALL {
                        let active = selected_kind.get() == kind;
                        PillButton(
                            kind.label().to_owned(),
                            if active {
                                palette.accent
                            } else {
                                palette.surface
                            },
                            if active {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty()
                                .test_tag(format!("passport-kind-{}", kind.scope_key())),
                            move || selected_kind.set(kind),
                        );
                    }
                },
            );

            let active_kind = selected_kind.get();
            match active_kind {
                PassportValueKind::PersonalDetails => {
                    StyledTextField(
                        fields.first_name,
                        InputFieldSpec::single_line("First name"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-first-name"),
                        palette,
                    );
                    StyledTextField(
                        fields.last_name,
                        InputFieldSpec::single_line("Last name"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-last-name"),
                        palette,
                    );
                    StyledTextField(
                        fields.country,
                        InputFieldSpec::single_line("Country code (e.g. US, GB)"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-country"),
                        palette,
                    );
                }
                PassportValueKind::Passport
                | PassportValueKind::DriverLicense
                | PassportValueKind::IdentityCard => {
                    StyledTextField(
                        fields.doc_no,
                        InputFieldSpec::single_line("Document number"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-doc-no"),
                        palette,
                    );
                    StyledTextField(
                        fields.country,
                        InputFieldSpec::single_line("Issuing country code"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-country"),
                        palette,
                    );
                }
                PassportValueKind::Address
                | PassportValueKind::UtilityBill
                | PassportValueKind::BankStatement => {
                    StyledTextField(
                        fields.street,
                        InputFieldSpec::single_line("Street address"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-street"),
                        palette,
                    );
                    StyledTextField(
                        fields.city,
                        InputFieldSpec::single_line("City"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-city"),
                        palette,
                    );
                    StyledTextField(
                        fields.country,
                        InputFieldSpec::single_line("Country code"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-country"),
                        palette,
                    );
                }
                PassportValueKind::Phone | PassportValueKind::Email => {
                    StyledTextField(
                        fields.contact,
                        InputFieldSpec::single_line(if active_kind == PassportValueKind::Phone {
                            "Phone number (+1…)"
                        } else {
                            "Email address"
                        }),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("passport-field-contact"),
                        palette,
                    );
                }
            }

            PillButtonEnabled(
                format!("Save {}", active_kind.label()),
                palette.accent,
                palette.text_on_accent,
                !busy,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("passport-save-btn"),
                move || {
                    let payload = PassportFieldValues {
                        first_name: fields.first_name.text(),
                        last_name: fields.last_name.text(),
                        birth_date: String::new(),
                        country_code: fields.country.text(),
                        document_no: fields.doc_no.text(),
                        expiry_date: String::new(),
                        street_line1: fields.street.text(),
                        city: fields.city.text(),
                        post_code: String::new(),
                        contact_value: fields.contact.text(),
                    };
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::SavePassportValue {
                            kind: active_kind,
                            fields: Box::new(payload),
                        });
                },
            );
        },
    );
}

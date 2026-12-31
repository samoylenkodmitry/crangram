//! Self-assigned member custom tag editor (`L797`) and explicit group ownership transfer
//! confirmation flow with optional 2FA password and leave-group option (`L798`).

use crangram_client::{AdminMemberEntry, ChatId, GroupModerationState, OwnershipTransferDeparture};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, MutableState, Row, RowSpec, Text,
        TextFieldState, TextObfuscationMode, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::GroupModerationViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        InputFieldSpec, PillButton, PillButtonEnabled, SecureFieldSpec, StyledSecureField,
        StyledTextField,
    },
};

#[composable]
pub(crate) fn SelfCustomTagCard(
    chat: ChatId,
    state: &GroupModerationState,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    let Some(self_uid) = state.self_user_id else {
        return;
    };
    if !state.can_edit_self_rank() {
        return;
    }
    let initial = state.self_rank.clone();
    let tag_field = remember(move || TextFieldState::new(initial)).with(|s| *s);
    let current = tag_field.text();
    let interactive = !state.busy;

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("mod-self-tag-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "My Custom Tag",
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledTextField(
                tag_field,
                InputFieldSpec::single_line("Your group tag (max 16 chars)"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("mod-self-tag-input"),
                palette,
            );
            let value = current.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let save_val = value.clone();
                    PillButtonEnabled(
                        "Save My Tag".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        interactive,
                        Modifier::empty().test_tag("mod-self-tag-save"),
                        move || vm.get().on_edit_rank(chat, self_uid, save_val.clone()),
                    );
                    if !value.trim().is_empty() {
                        PillButtonEnabled(
                            "Clear Tag".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            interactive,
                            Modifier::empty().test_tag("mod-self-tag-clear"),
                            move || {
                                tag_field.set_text("");
                                vm.get().on_edit_rank(chat, self_uid, String::new());
                            },
                        );
                    }
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnershipTransferPermission {
    Allowed,
    Forbidden,
}

#[composable]
pub(crate) fn OwnershipTransferControl(
    chat: ChatId,
    entry: &AdminMemberEntry,
    permission: OwnershipTransferPermission,
    confirm_transfer: MutableState<Option<i64>>,
    vm: Handle<GroupModerationViewModel>,
    palette: CrangramPalette,
) {
    if permission != OwnershipTransferPermission::Allowed || entry.is_creator {
        return;
    }
    let uid = entry.user_id;
    let target_name = entry.name.clone();
    let open = confirm_transfer.get() == Some(uid);
    let password_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let leave_after = rememberMutableStateOf(|| false);

    if !open {
        PillButton(
            "Transfer Ownership".to_owned(),
            palette.surface,
            palette.danger_red,
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("mod-transfer-owner-{uid}")),
            move || confirm_transfer.set(Some(uid)),
        );
        return;
    }

    let leaving = leave_after.get();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.danger_soft)
            .rounded_corners(10.0)
            .padding(10.0)
            .test_tag(format!("mod-transfer-confirm-panel-{uid}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                format!("Transfer full ownership to {target_name}? This cannot be undone."),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledSecureField(
                password_field,
                SecureFieldSpec::new(
                    "2FA password (if enabled)",
                    TextObfuscationMode::RevealLastTyped,
                ),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("mod-transfer-password-{uid}")),
                palette,
            );
            PillButton(
                if leaving {
                    "Leave group after transfer: Yes"
                } else {
                    "Leave group after transfer: No"
                }
                .to_owned(),
                if leaving {
                    palette.accent_soft
                } else {
                    palette.surface
                },
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .semantics(move |cfg| cfg.selected = Some(leaving))
                    .test_tag(format!("mod-transfer-leave-toggle-{uid}")),
                move || leave_after.set(!leaving),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButton(
                        "Confirm Transfer".to_owned(),
                        palette.danger_red,
                        palette.text_on_accent,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("mod-transfer-confirm-btn-{uid}")),
                        move || {
                            let raw_pwd = password_field.text();
                            let pwd = (!raw_pwd.is_empty()).then_some(raw_pwd);
                            confirm_transfer.set(None);
                            vm.get().on_transfer_ownership(
                                chat,
                                uid,
                                pwd,
                                if leave_after.get_non_reactive() {
                                    OwnershipTransferDeparture::LeaveGroup
                                } else {
                                    OwnershipTransferDeparture::StayInGroup
                                },
                            );
                        },
                    );
                    PillButton(
                        "Cancel".to_owned(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag(format!("mod-transfer-cancel-btn-{uid}")),
                        move || confirm_transfer.set(None),
                    );
                },
            );
        },
    );
}

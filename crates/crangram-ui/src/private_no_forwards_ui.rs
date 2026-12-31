use crangram_client::{ChatId, PrivateNoForwardsState};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrivateSharingAction {
    Restrict,
    Allow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoForwardsRequestViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) outgoing: bool,
    pub(crate) new_enabled: bool,
    pub(crate) expired: bool,
}

#[composable]
pub(crate) fn NoForwardsRequestAttachment(
    data: NoForwardsRequestViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat = data.chat;
    let msg_id = data.message_id;
    let req_id = i32::try_from(msg_id).ok().filter(|&id| id > 0);
    let headline = if data.expired {
        "Sharing restriction request expired"
    } else if data.new_enabled {
        "Request to restrict sharing & forwarding"
    } else {
        "Request to allow sharing & forwarding"
    };
    let detail = if data.expired {
        "Send a new request from Chat Info if you still want to change sharing protection."
    } else if data.new_enabled {
        "Accepting disables forwarding, copying, and saving media in this private chat."
    } else {
        "Accepting restores forwarding and saving messages in this private chat."
    };

    Column(
        Modifier::empty()
            .width_in(220.0, 320.0)
            .background(palette.surface_elevated)
            .rounded_corners(14.0)
            .padding(10.0)
            .test_tag(format!("noforwards-request-card-{msg_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                headline,
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                detail,
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            if !data.expired && !data.outgoing {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        PillButton(
                            if data.new_enabled {
                                "Accept & Restrict"
                            } else {
                                "Accept & Allow"
                            }
                            .to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty().test_tag(format!("noforwards-accept-{msg_id}")),
                            move || {
                                vm.get().on_toggle_private_no_forwards(
                                    chat,
                                    if data.new_enabled {
                                        PrivateSharingAction::Restrict
                                    } else {
                                        PrivateSharingAction::Allow
                                    },
                                    req_id,
                                );
                            },
                        );
                        PillButton(
                            "Decline".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag(format!("noforwards-decline-{msg_id}")),
                            move || {
                                vm.get().on_toggle_private_no_forwards(
                                    chat,
                                    if data.new_enabled {
                                        PrivateSharingAction::Allow
                                    } else {
                                        PrivateSharingAction::Restrict
                                    },
                                    req_id,
                                );
                            },
                        );
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn PrivateNoForwardsProfileCard(
    state: PrivateNoForwardsState,
    palette: CrangramPalette,
    on_toggle: Callback,
) {
    let protected = state.is_protected();
    let status = if state.my_enabled && state.peer_enabled {
        "Both participants restricted forwarding and saving."
    } else if state.my_enabled {
        "You disabled forwarding and saving in this private chat."
    } else if state.peer_enabled {
        "This contact disabled forwarding and saving in this chat."
    } else {
        "Forwarding and saving are currently allowed in this private chat."
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("private-noforwards-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Private Sharing Protection",
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                status,
                Modifier::empty().test_tag("private-noforwards-status"),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            let toggle = on_toggle.clone();
            PillButton(
                if state.my_enabled {
                    "Allow Forwarding & Saving"
                } else if protected {
                    "Also Restrict From My Side"
                } else {
                    "Disable Forwarding & Saving"
                }
                .to_owned(),
                if state.my_enabled {
                    palette.surface_elevated
                } else {
                    palette.accent
                },
                if state.my_enabled {
                    palette.accent_text
                } else {
                    palette.text_on_accent
                },
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("private-noforwards-toggle"),
                move || toggle.call(),
            );
        },
    );
}

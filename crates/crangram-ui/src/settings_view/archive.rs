//! Configurable Archive Behavior section inside Settings (`D04`).

use crangram_client::{ArchiveBehaviorPatch, ArchiveSettingsState};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconKind, VectorIcon},
    presentation::ArchiveSettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButtonEnabled},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct ArchiveToggleSpec {
    label: &'static str,
    enabled: bool,
    interactive: bool,
    tag: &'static str,
}

#[composable]
pub(super) fn ArchiveBehaviorSection(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        ArchiveSettingsViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(12.0)
            .test_tag("settings-archive-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let state = state.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Archive, palette.accent_text, 16.0);
                            Text(
                                "Archive Behavior",
                                Modifier::empty(),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                        },
                    );
                    PillButtonEnabled(
                        if state.loading {
                            "Loading…"
                        } else if state.loaded {
                            "Refresh"
                        } else {
                            "Load"
                        }
                        .to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !state.loading && !state.busy,
                        Modifier::empty().test_tag(if state.loaded {
                            "settings-archive-refresh"
                        } else {
                            "settings-archive-load"
                        }),
                        move || vm.get().on_load(),
                    );
                },
            );

            if let Some(err) = state.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("settings-archive-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            if let Some(msg) = state.status_message.clone() {
                Text(
                    msg,
                    Modifier::empty().test_tag("settings-archive-status"),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }

            if !state.loaded {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_vertical(4.0)
                        .test_tag("settings-archive-loading"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        if state.loading {
                            VectorIcon(IconKind::Refresh, palette.accent_text, 14.0);
                        }
                        Text(
                            if state.loading {
                                "Loading archive settings from Telegram…"
                            } else {
                                "Load server settings before changing archive behavior."
                            },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    },
                );
            } else {
                ArchiveBehaviorToggles(&state, vm, palette);
            }
        },
    );
}

#[composable]
fn ArchiveBehaviorToggles(
    state: &ArchiveSettingsState,
    vm: Handle<ArchiveSettingsViewModel>,
    palette: CrangramPalette,
) {
    let base = ArchiveBehaviorPatch {
        archive_and_mute_new_noncontact_peers: state.archive_and_mute_new_noncontact_peers,
        keep_archived_unmuted: state.keep_archived_unmuted,
        keep_archived_folders: state.keep_archived_folders,
        hide_read_marks: None,
    };
    let hide_read_marks = state.hide_read_marks;
    let interactive = !state.busy;

    ArchiveToggleRow(
        ArchiveToggleSpec {
            label: "Archive & mute non-contacts",
            enabled: base.archive_and_mute_new_noncontact_peers,
            interactive,
            tag: "settings-archive-noncontacts",
        },
        palette,
        Callback::new(move || {
            let mut next = base;
            next.archive_and_mute_new_noncontact_peers =
                !next.archive_and_mute_new_noncontact_peers;
            vm.get().on_update(next);
        }),
    );

    ArchiveToggleRow(
        ArchiveToggleSpec {
            label: "Keep unmuted chats archived",
            enabled: base.keep_archived_unmuted,
            interactive,
            tag: "settings-archive-keep-unmuted",
        },
        palette,
        Callback::new(move || {
            let mut next = base;
            next.keep_archived_unmuted = !next.keep_archived_unmuted;
            vm.get().on_update(next);
        }),
    );

    ArchiveToggleRow(
        ArchiveToggleSpec {
            label: "Keep archived chats in folders",
            enabled: base.keep_archived_folders,
            interactive,
            tag: "settings-archive-keep-folders",
        },
        palette,
        Callback::new(move || {
            let mut next = base;
            next.keep_archived_folders = !next.keep_archived_folders;
            vm.get().on_update(next);
        }),
    );

    ArchiveToggleRow(
        ArchiveToggleSpec {
            label: "Hide read time in private chats",
            enabled: hide_read_marks,
            interactive,
            tag: "settings-privacy-hide-read-time",
        },
        palette,
        Callback::new(move || {
            let mut next = base;
            next.hide_read_marks = Some(!hide_read_marks);
            vm.get().on_update(next);
        }),
    );
}

#[composable]
fn ArchiveToggleRow(spec: ArchiveToggleSpec, palette: CrangramPalette, on_toggle: Callback) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                spec.label,
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            let toggle = on_toggle.clone();
            PillButtonEnabled(
                if spec.enabled { "On" } else { "Off" }.to_owned(),
                if spec.enabled {
                    palette.accent
                } else {
                    palette.surface_elevated
                },
                if spec.enabled {
                    palette.text_on_accent
                } else {
                    palette.text_secondary
                },
                spec.interactive,
                Modifier::empty().test_tag(spec.tag),
                move || toggle.call(),
            );
        },
    );
}

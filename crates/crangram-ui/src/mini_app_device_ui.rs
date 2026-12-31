// Independent Mini App file attachment, location, and motion sensor permissions
// backed by Cranpose's unified file picker, location, and device_motion services (L912).

use crangram_client::{MiniAppDeviceFeature, MiniAppDevicePermissions, MiniAppPermissionDecision};
use cranpose::{
    WebViewController,
    prelude::{
        Column, ColumnSpec, FilePickerOptions, LinearArrangement, Modifier, Row, RowSpec, Text,
        VerticalAlignment, composable, rememberMutableStateOf, rememberOpenFileLauncher,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    device_motion::{
        DeviceMotionStatus, MotionConfig, device_motion_available, rememberDeviceMotion,
        request_device_motion_permission,
    },
    location::{
        LocationAccuracy, LocationStatus, location_available, rememberLocation,
        request_location_permission,
    },
};

use crate::{
    mini_app_bridge::{
        BridgeAccess, BridgeAvailability, device_motion_status_js, file_picker_result_js,
        location_data_js,
    },
    presentation::MiniAppsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

#[composable]
pub(crate) fn MiniAppDevicePermissionsSection(
    bot_id: i64,
    permissions: MiniAppDevicePermissions,
    controller: WebViewController,
    vm: Handle<MiniAppsViewModel>,
    palette: CrangramPalette,
) {
    let expanded = rememberMutableStateOf(|| false);
    let last_picked_file = rememberMutableStateOf(|| Option::<String>::None);

    let file_granted = permissions.file_attachment.is_granted();
    let location_granted = permissions.location.is_granted();
    let motion_granted = permissions.device_motion.is_granted();

    // Hardware location provider runs ONLY while this Mini App has explicit location grant.
    let loc_reading = rememberLocation(if location_granted {
        Some(LocationAccuracy::Coarse)
    } else {
        None
    })
    .get();

    // Motion sensor lease exists ONLY while this Mini App has explicit motion grant.
    let motion_status = if motion_granted {
        let motion = rememberDeviceMotion(MotionConfig::default());
        Some(motion.status().get())
    } else {
        None
    };

    let ctrl_pick = controller.clone();
    let file_launcher = rememberOpenFileLauncher("crangram.mini-app-file", move |result| {
        if let Ok(Some(handle)) = result {
            let name = handle.metadata().name;
            last_picked_file.set(Some(name.clone()));
            ctrl_pick.eval_js(file_picker_result_js(Some(&name)));
        } else {
            ctrl_pick.eval_js(file_picker_result_js(None));
        }
    });

    let granted_count =
        usize::from(file_granted) + usize::from(location_granted) + usize::from(motion_granted);
    let is_open = expanded.get();

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("mini-app-device-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            PillButton(
                if is_open {
                    format!("Hide Device Permissions ({granted_count}/3 allowed)")
                } else {
                    format!("Device Permissions ({granted_count}/3 allowed)")
                },
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("mini-app-device-perms-toggle"),
                move || expanded.set(!is_open),
            );

            if !is_open {
                return;
            }

            let ctrl_inner = controller.clone();
            let file_launcher_inner = file_launcher.clone();
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(12.0)
                    .padding(10.0)
                    .test_tag("mini-app-device-perms-panel"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        "File, location, and motion permissions are controlled and revoked independently.",
                        Modifier::empty(),
                        text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
                    );

                    // 1. File Attachments
                    let file_label = last_picked_file.get().map_or_else(
                        || format!("File Attachments · {}", permissions.file_attachment.label()),
                        |f| {
                            format!(
                                "File Attachments · {} ({f})",
                                permissions.file_attachment.label()
                            )
                        },
                    );
                    let pick_launch = file_launcher_inner.clone();
                    let ctrl_file_revoke = ctrl_inner.clone();
                    PermissionRow(
                        file_label,
                        permissions.file_attachment,
                        "mini-app-perm-file",
                        palette,
                        move || {
                            vm.get().on_set_device_permission(
                                bot_id,
                                MiniAppDeviceFeature::FileAttachment,
                                MiniAppPermissionDecision::Granted,
                            );
                        },
                        move || {
                            last_picked_file.set(None);
                            vm.get().on_set_device_permission(
                                bot_id,
                                MiniAppDeviceFeature::FileAttachment,
                                MiniAppPermissionDecision::Revoked,
                            );
                            ctrl_file_revoke.eval_js(file_picker_result_js(None));
                        },
                    );
                    if file_granted {
                        PillButton(
                            "Attach File to Mini App".to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("mini-app-perm-file-pick"),
                            move || {
                                pick_launch.launch(
                                    FilePickerOptions::default()
                                        .with_title("Attach file for Mini App"),
                                );
                            },
                        );
                    }

                    // 2. Location
                    let loc_detail = match loc_reading.status {
                        LocationStatus::Live => loc_reading.live_fix().map_or_else(
                            || "Live".to_owned(),
                            |fix| format!("{:.4}, {:.4}", fix.latitude, fix.longitude),
                        ),
                        LocationStatus::Acquiring => "Acquiring GPS".to_owned(),
                        LocationStatus::Idle => "Ready".to_owned(),
                        LocationStatus::NeedsPermission => "OS permission needed".to_owned(),
                        LocationStatus::Denied => "OS denied".to_owned(),
                        LocationStatus::Unavailable => "Unavailable on device".to_owned(),
                    };
                    let ctrl_loc_grant = ctrl_inner.clone();
                    let ctrl_loc_revoke = ctrl_inner.clone();
                    PermissionRow(
                        format!("Location · {} ({loc_detail})", permissions.location.label()),
                        permissions.location,
                        "mini-app-perm-location",
                        palette,
                        move || {
                            request_location_permission();
                            vm.get().on_set_device_permission(
                                bot_id,
                                MiniAppDeviceFeature::Location,
                                MiniAppPermissionDecision::Granted,
                            );
                            ctrl_loc_grant.eval_js(location_data_js(
                                if location_available() {
                                    BridgeAvailability::Available
                                } else {
                                    BridgeAvailability::Unavailable
                                },
                                BridgeAccess::Granted,
                                loc_reading.live_fix().map(|f| (f.latitude, f.longitude)),
                            ));
                        },
                        move || {
                            vm.get().on_set_device_permission(
                                bot_id,
                                MiniAppDeviceFeature::Location,
                                MiniAppPermissionDecision::Revoked,
                            );
                            ctrl_loc_revoke.eval_js(location_data_js(
                                if location_available() {
                                    BridgeAvailability::Available
                                } else {
                                    BridgeAvailability::Unavailable
                                },
                                BridgeAccess::Denied,
                                None,
                            ));
                        },
                    );

                    // 3. Motion Sensors
                    let motion_detail = match motion_status {
                        Some(DeviceMotionStatus::Live) => "Streaming".to_owned(),
                        Some(DeviceMotionStatus::NeedsPermission) => {
                            "OS permission needed".to_owned()
                        }
                        Some(DeviceMotionStatus::Denied) => "OS denied".to_owned(),
                        Some(DeviceMotionStatus::Unavailable) => "Unavailable on device".to_owned(),
                        Some(_) => "Idle".to_owned(),
                        None => "Stopped".to_owned(),
                    };
                    let ctrl_mot_grant = ctrl_inner.clone();
                    let ctrl_mot_revoke = ctrl_inner.clone();
                    PermissionRow(
                        format!(
                            "Motion Sensors · {} ({motion_detail})",
                            permissions.device_motion.label()
                        ),
                        permissions.device_motion,
                        "mini-app-perm-motion",
                        palette,
                        move || {
                            request_device_motion_permission();
                            vm.get().on_set_device_permission(
                                bot_id,
                                MiniAppDeviceFeature::DeviceMotion,
                                MiniAppPermissionDecision::Granted,
                            );
                            ctrl_mot_grant.eval_js(device_motion_status_js(
                                if device_motion_available() {
                                    BridgeAvailability::Available
                                } else {
                                    BridgeAvailability::Unavailable
                                },
                                BridgeAccess::Granted,
                            ));
                        },
                        move || {
                            vm.get().on_set_device_permission(
                                bot_id,
                                MiniAppDeviceFeature::DeviceMotion,
                                MiniAppPermissionDecision::Revoked,
                            );
                            ctrl_mot_revoke.eval_js(device_motion_status_js(
                                if device_motion_available() {
                                    BridgeAvailability::Available
                                } else {
                                    BridgeAvailability::Unavailable
                                },
                                BridgeAccess::Denied,
                            ));
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn PermissionRow(
    label: String,
    decision: MiniAppPermissionDecision,
    tag_prefix: &'static str,
    palette: CrangramPalette,
    on_grant: impl Fn() + Clone + 'static,
    on_revoke: impl Fn() + Clone + 'static,
) {
    let granted = decision.is_granted();
    Row(
        Modifier::empty().fill_max_width().test_tag(tag_prefix),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                label.clone(),
                Modifier::empty()
                    .weight(1.0)
                    .test_tag(format!("{tag_prefix}-status")),
                text_style(11.5, FontWeight::MEDIUM, palette.text_primary),
            );
            let grant_click = on_grant.clone();
            let revoke_click = on_revoke.clone();
            Row(
                Modifier::empty(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButtonEnabled(
                        "Allow".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !granted,
                        Modifier::empty().test_tag(format!("{tag_prefix}-allow")),
                        grant_click.clone(),
                    );
                    PillButtonEnabled(
                        "Revoke".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        granted || matches!(decision, MiniAppPermissionDecision::NotRequested),
                        Modifier::empty().test_tag(format!("{tag_prefix}-revoke")),
                        revoke_click.clone(),
                    );
                },
            );
        },
    );
}

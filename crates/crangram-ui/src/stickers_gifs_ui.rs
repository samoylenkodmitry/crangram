// Liquid Glass sticker pack discovery, install/uninstall, reorder, and creation dialog (C07).

use std::sync::Arc;

use crangram_client::{
    CreateStickerPackDraft, DiscoveredStickerSet, ExpressionPickerState, StickerGifCatalogState,
    StickerSetMove, validate_sticker_pack_draft,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, FileFilter, FilePickerOptions,
        LinearArrangement, Modifier, MutableState, Row, RowSpec, ScrollState, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, mutableStateOf, remember,
        rememberMutableStateOf, rememberOpenFileLauncher,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, rememberCoroutineScope};

use crate::{
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    quiet_tap::QuietTap as _,
    sticker_cutout_panel::{PickedStickerFile, StickerCutoutControls, StickerCutoutPanel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PackDialogTab {
    Installed,
    Discover,
    Create,
}

#[derive(Clone, Copy, PartialEq)]
struct CreatePackForm {
    title: TextFieldState,
    short_name: TextFieldState,
    emoji: TextFieldState,
    next_pick_id: MutableState<u64>,
    picked_file: MutableState<Option<PickedStickerFile>>,
    cutout: StickerCutoutControls,
    error: MutableState<Option<String>>,
}

impl CreatePackForm {
    fn new() -> Self {
        Self {
            title: TextFieldState::new(""),
            short_name: TextFieldState::new(""),
            emoji: TextFieldState::new("🦀"),
            next_pick_id: mutableStateOf(0),
            picked_file: mutableStateOf(None),
            cutout: StickerCutoutControls::new(),
            error: mutableStateOf(None),
        }
    }
}

#[composable]
pub(crate) fn StickerPackManagerDialog(
    picker: Arc<ExpressionPickerState>,
    catalog: Arc<StickerGifCatalogState>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_dismiss: Callback,
) {
    let tab = rememberMutableStateOf(|| PackDialogTab::Installed);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let search_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let form = remember(CreatePackForm::new).with(|f| *f);

    let active_tab = tab.get();
    let dismiss_outer = on_dismiss.clone();
    ActionDialog(on_dismiss, move |place| {
        let picker = Arc::clone(&picker);
        let catalog = Arc::clone(&catalog);
        let close_cb = dismiss_outer.clone();
        Column(
            glass_modal_modifier(
                place
                    .padding(14.0)
                    .width_in(300.0, 380.0)
                    .height_in(320.0, 560.0)
                    .test_tag("sticker-pack-manager-dialog"),
                22.0,
                palette,
            )
            .clip_to_bounds()
            .keep_taps()
            .padding(14.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                let close_btn = close_cb.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "Sticker Packs",
                            Modifier::empty(),
                            text_style(16.5, FontWeight::BOLD, palette.text_primary),
                        );
                        let close_click = close_btn.clone();
                        PillButton(
                            "Close".into(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag("sticker-pack-manager-close"),
                            move || close_click.call(),
                        );
                    },
                );

                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        for (kind, label, tag) in [
                            (PackDialogTab::Installed, "Installed", "pack-tab-installed"),
                            (PackDialogTab::Discover, "Discover", "pack-tab-discover"),
                            (PackDialogTab::Create, "Create", "pack-tab-create"),
                        ] {
                            let selected = active_tab == kind;
                            PillButton(
                                label.into(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_secondary
                                },
                                Modifier::empty().test_tag(tag),
                                move || {
                                    tab.set(kind);
                                    if kind == PackDialogTab::Discover {
                                        vm.get().on_load_featured_stickers();
                                    }
                                },
                            );
                        }
                    },
                );

                if let Some(err) = catalog.error.clone() {
                    Text(
                        err,
                        Modifier::empty().test_tag("sticker-pack-error"),
                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                } else if let Some(msg) = catalog.status_message.clone() {
                    Text(
                        msg,
                        Modifier::empty().test_tag("sticker-pack-status"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }

                let picker_body = Arc::clone(&picker);
                let catalog_body = Arc::clone(&catalog);
                Box(
                    Modifier::empty().fill_max_width().weight(1.0),
                    BoxSpec::new(),
                    move || {
                        let picker_inner = Arc::clone(&picker_body);
                        let catalog_inner = Arc::clone(&catalog_body);
                        Column(
                            Modifier::empty()
                                .fill_max_size()
                                .vertical_scroll(scroll, false)
                                .padding_each(0.0, 0.0, 10.0, 0.0)
                                .test_tag("sticker-pack-scroll-body"),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || match active_tab {
                                PackDialogTab::Installed => {
                                    InstalledPacksSection(
                                        Arc::clone(&picker_inner),
                                        catalog_inner.mutating_packs,
                                        palette,
                                        vm,
                                    );
                                }
                                PackDialogTab::Discover => {
                                    DiscoverPacksSection(
                                        Arc::clone(&catalog_inner),
                                        search_state,
                                        palette,
                                        vm,
                                    );
                                }
                                PackDialogTab::Create => {
                                    CreatePackSection(
                                        form,
                                        catalog_inner.mutating_packs,
                                        palette,
                                        vm,
                                    );
                                }
                            },
                        );
                        CrangramVerticalScrollbar(
                            scroll,
                            palette,
                            Modifier::empty()
                                .align(Alignment::CENTER_END)
                                .fill_max_height(),
                        );
                    },
                );
            },
        );
    });
}

#[composable]
fn InstalledPacksSection(
    picker: Arc<ExpressionPickerState>,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if picker.sticker_sets.is_empty() {
        Text(
            "No installed sticker packs yet.",
            Modifier::empty().padding_vertical(8.0),
            text_style(13.0, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }
    let total = picker.sticker_sets.len();
    for (idx, set) in picker.sticker_sets.iter().cloned().enumerate() {
        let set_id = set.id;
        let hash = set.access_hash;
        let can_up = idx > 0;
        let can_down = idx + 1 < total;
        let subtitle = format!("{} stickers · {}", set.count, set.short_name);
        Row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(4.0, 6.0)
                .test_tag(format!("installed-pack-row-{set_id}")),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                let title = set.title.clone();
                let subtitle = subtitle.clone();
                Column(
                    Modifier::empty().weight(1.0),
                    ColumnSpec::new(),
                    move || {
                        TextWithOptions(
                            title.clone(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            single_line_options(),
                        );
                        TextWithOptions(
                            subtitle.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                            single_line_options(),
                        );
                    },
                );
                if can_up {
                    PillButtonEnabled(
                        "Up".into(),
                        palette.surface,
                        palette.text_primary,
                        !busy,
                        Modifier::empty().test_tag(format!("sticker-pack-up-{set_id}")),
                        move || vm.get().on_move_sticker_set(set_id, StickerSetMove::Up),
                    );
                }
                if can_down {
                    PillButtonEnabled(
                        "Down".into(),
                        palette.surface,
                        palette.text_primary,
                        !busy,
                        Modifier::empty().test_tag(format!("sticker-pack-down-{set_id}")),
                        move || vm.get().on_move_sticker_set(set_id, StickerSetMove::Down),
                    );
                }
                PillButtonEnabled(
                    "Remove".into(),
                    palette.danger_soft,
                    palette.danger_red,
                    !busy,
                    Modifier::empty().test_tag(format!("sticker-pack-remove-{set_id}")),
                    move || vm.get().on_uninstall_sticker_set(set_id, hash),
                );
            },
        );
        if idx + 1 < total {
            GlassHairline(palette, 4.0, 4.0);
        }
    }
}

#[composable]
fn DiscoverPacksSection(
    catalog: Arc<StickerGifCatalogState>,
    search_state: TextFieldState,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                search_state,
                InputFieldSpec::single_line("Search sticker packs…").with_submit(Callback::new(
                    move || vm.get().on_search_sticker_sets(search_state.text()),
                )),
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("sticker-pack-search-input"),
                palette,
            );
            PillButton(
                "Search".into(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("sticker-pack-search-btn"),
                move || vm.get().on_search_sticker_sets(search_state.text()),
            );
        },
    );

    let showing_search = !catalog.sticker_search_query.is_empty();
    let sets: Vec<DiscoveredStickerSet> = if showing_search {
        catalog.search_sets.clone()
    } else {
        catalog.featured_sets.clone()
    };
    if sets.is_empty() {
        Text(
            if catalog.loading_discovery {
                "Loading sticker packs…"
            } else if showing_search {
                "No matching sticker packs found."
            } else {
                "No featured sticker packs available."
            },
            Modifier::empty().padding_vertical(8.0),
            text_style(12.5, FontWeight::NORMAL, palette.text_muted),
        );
        return;
    }

    let busy = catalog.mutating_packs;
    for (idx, set) in sets.iter().cloned().enumerate() {
        let set_id = set.id;
        let hash = set.access_hash;
        let short_name = set.short_name.clone();
        let installed = set.installed;
        let emoji = set.cover_emoji.clone();
        let subtitle = format!("{} stickers · {}", set.count, set.short_name);
        Row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(4.0, 6.0)
                .test_tag(format!("discovered-pack-row-{set_id}")),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                let emoji_txt = emoji.clone();
                Box(
                    Modifier::empty()
                        .size_points(34.0, 34.0)
                        .background(palette.surface)
                        .rounded_corners(10.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            emoji_txt.clone(),
                            Modifier::empty(),
                            text_style(18.0, FontWeight::NORMAL, palette.text_primary),
                        );
                    },
                );
                let title = set.title.clone();
                let subtitle = subtitle.clone();
                Column(
                    Modifier::empty().weight(1.0),
                    ColumnSpec::new(),
                    move || {
                        TextWithOptions(
                            title.clone(),
                            Modifier::empty(),
                            text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            single_line_options(),
                        );
                        TextWithOptions(
                            subtitle.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                            single_line_options(),
                        );
                    },
                );
                let short_for_btn = short_name.clone();
                PillButtonEnabled(
                    if installed { "Remove" } else { "Install" }.into(),
                    if installed {
                        palette.surface_elevated
                    } else {
                        palette.accent
                    },
                    if installed {
                        palette.text_secondary
                    } else {
                        palette.text_on_accent
                    },
                    !busy,
                    Modifier::empty().test_tag(format!("sticker-pack-install-{set_id}")),
                    move || {
                        if installed {
                            vm.get().on_uninstall_sticker_set(set_id, hash);
                        } else {
                            vm.get()
                                .on_install_sticker_set(set_id, hash, short_for_btn.clone());
                        }
                    },
                );
            },
        );
        if idx + 1 < sets.len() {
            GlassHairline(palette, 4.0, 4.0);
        }
    }
}

#[composable]
fn CreatePackSection(
    form: CreatePackForm,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let scope = rememberCoroutineScope();
    let file_launcher = rememberOpenFileLauncher("crangram.sticker-pack-image", move |picked| {
        let Ok(Some(handle)) = picked else {
            return;
        };
        let next_id_state = form.next_pick_id;
        let picked_state = form.picked_file;
        let err_state = form.error;
        scope.get().launch(async move {
            let meta = handle.metadata();
            let name = if meta.name.is_empty() {
                "sticker.webp".to_owned()
            } else {
                meta.name
            };
            match handle.read_all().await {
                Ok(bytes) => {
                    let id = next_id_state.get_non_reactive().saturating_add(1);
                    next_id_state.set(id);
                    picked_state.set(Some(PickedStickerFile {
                        id,
                        name,
                        bytes: Arc::from(bytes),
                    }));
                    err_state.set(None);
                }
                Err(err) => {
                    err_state.set(Some(format!("Could not read sticker image: {err}")));
                }
            }
        });
    });

    StyledTextField(
        form.title,
        InputFieldSpec::single_line("Pack title"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("sticker-create-title-input"),
        palette,
    );
    StyledTextField(
        form.short_name,
        InputFieldSpec::single_line("Short link name (e.g. my_pack_by_bot)"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("sticker-create-short-input"),
        palette,
    );
    StyledTextField(
        form.emoji,
        InputFieldSpec::single_line("Sticker emoji (e.g. 🦀)"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("sticker-create-emoji-input"),
        palette,
    );
    let current_file = form.picked_file.get();
    let cutout_file = current_file.clone();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let launcher = file_launcher.clone();
            PillButton(
                "Choose Image".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().test_tag("sticker-create-pick-file-btn"),
                move || {
                    if !launcher.is_in_flight() {
                        launcher.launch(
                            FilePickerOptions::default()
                                .with_title("Choose Sticker Image")
                                .with_filter(FileFilter::new(
                                    "Sticker Images",
                                    &["webp", "png", "jpg", "jpeg", "bmp", "gif", "heic"],
                                )),
                        );
                    }
                },
            );
            Text(
                current_file.as_ref().map_or_else(
                    || "No image attached".into(),
                    |f| format!("{} ({} B)", f.name, f.bytes.len()),
                ),
                Modifier::empty().weight(1.0),
                text_style(12.0, FontWeight::NORMAL, palette.text_muted),
            );
        },
    );
    let cutout_busy = form.cutout.is_busy_for(cutout_file.as_ref());
    StickerCutoutPanel(cutout_file, form.cutout, palette);
    if let Some(err) = form.error.get() {
        Text(
            err,
            Modifier::empty().test_tag("sticker-create-error"),
            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    PillButtonEnabled(
        if cutout_busy {
            "Cutting Out Subject…"
        } else {
            "Create Sticker Pack"
        }
        .into(),
        palette.accent,
        palette.text_on_accent,
        !busy && !cutout_busy,
        Modifier::empty()
            .fill_max_width()
            .test_tag("sticker-create-submit-btn"),
        move || {
            let (file_name, bytes) = match form.cutout.resolve_upload(form.picked_file.get()) {
                Ok(out) => out,
                Err(msg) => {
                    form.error.set(Some(format!("Photo cutout failed: {msg}")));
                    return;
                }
            };
            let draft = CreateStickerPackDraft {
                title: form.title.text(),
                short_name: form.short_name.text(),
                emoji: form.emoji.text(),
                file_name,
                bytes,
            };
            if let Err(msg) = validate_sticker_pack_draft(&draft) {
                form.error.set(Some(msg.into()));
                return;
            }
            form.error.set(None);
            vm.get().on_create_sticker_pack(draft);
        },
    );
}

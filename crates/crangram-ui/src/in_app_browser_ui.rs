// Per-link external browser chooser powered by Cranpose's `UriHandler::available_browsers` /
// `open_uri_in_browser` (L989) and reopenable in-app browser tabs with history, downloads,
// Instant View reader handoff, and Mini App link tracking (L990).

use std::rc::Rc;

use crangram_client::{
    BrowserDownloadStatus, BrowserLinkPrompt, BrowserTabSource, InAppBrowserTab,
    suggested_download_name,
};
use cranpose::{
    WebViewEvent, WebViewWithController,
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        key, local_uri_handler, remember, rememberWebViewController,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::{AppEvent, AppMessages, BrowserViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn InAppBrowserSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    ViewModelStoreOwner(move || {
        let vm = viewModel("in-app-browser-root", move |scope| {
            BrowserViewModel::new(scope, services.get().telegram.clone())
        });

        CollectFlow((), messages.get().events(), move |event| match event {
            AppEvent::OpenExternalLink { url, title, source } => {
                vm.get().on_open_chooser(&url, title, source);
            }
            AppEvent::OpenInAppBrowserTab { url, title, source } => {
                vm.get().on_open_in_app_tab(&url, title, source);
            }
            AppEvent::DismissBrowserOverlay => {
                let st = vm.get().state().value();
                if st.chooser.is_some() {
                    vm.get().on_dismiss_chooser();
                } else if st.active_tab_id.is_some() {
                    vm.get().on_minimize_active();
                }
            }
            _ => {}
        });

        let state = vm.get().state().collectAsStateWithLifecycle().get();

        if let Some(prompt) = state.chooser.clone() {
            BrowserChooserDialog(prompt, state.error, vm, palette);
        } else if let Some(active) = state.active_tab().cloned() {
            InAppBrowserTabDialog(
                active,
                state.tabs,
                state.status_message,
                state.error,
                vm,
                palette,
            );
        } else if !state.tabs.is_empty() {
            ReopenBrowserTabsDock(state.tabs, vm, palette);
        }
    });
}

#[composable]
fn BrowserChooserDialog(
    prompt: BrowserLinkPrompt,
    error: Option<String>,
    vm: Handle<BrowserViewModel>,
    palette: CrangramPalette,
) {
    let uri = local_uri_handler().current();
    let installed_browsers = uri.available_browsers();
    let on_close = Callback::new(move || vm.get().on_dismiss_chooser());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let prompt = prompt.clone();
        let error = error.clone();
        let browsers = installed_browsers.clone();
        let uri_dlg = Rc::clone(&uri);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let prompt = prompt.clone();
            let error = error.clone();
            let browsers = browsers.clone();
            let uri_col = Rc::clone(&uri_dlg);
            let close_btn = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 460.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .padding(16.0)
                .test_tag("browser-chooser-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_hdr = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                "Choose Browser",
                                Modifier::empty().test_tag("browser-chooser-title"),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            let c = close_hdr.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("browser-chooser-close"),
                                move || c.call(),
                            );
                        },
                    );

                    TextWithOptions(
                        prompt.url.clone(),
                        Modifier::empty().test_tag("browser-chooser-url"),
                        text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        single_line_options(),
                    );
                    Text(
                        format!("From {}", prompt.source.badge_label()),
                        Modifier::empty().test_tag("browser-chooser-source"),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    );

                    if let Some(err) = error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("browser-chooser-error"),
                            text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    let in_app_url = prompt.url.clone();
                    let in_app_title = prompt.title.clone();
                    let in_app_src = prompt.source.clone();
                    PillButton(
                        "Open in In-App Browser Tab".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("browser-choose-in-app"),
                        move || {
                            vm.get().on_open_in_app_tab(
                                &in_app_url,
                                Some(in_app_title.clone()),
                                in_app_src.clone(),
                            );
                        },
                    );

                    let reader_url = prompt.url.clone();
                    PillButton(
                        "Open in Instant View Reader".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("browser-choose-reader"),
                        move || vm.get().on_handoff_to_reader(reader_url.clone()),
                    );

                    if !browsers.is_empty() {
                        GlassHairline(palette, 2.0, 2.0);
                        Text(
                            "Installed External Browsers",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                        );
                        for browser in &browsers {
                            let b_id = browser.id.clone();
                            let b_name = browser.display_name.clone();
                            let label = if browser.is_default {
                                format!("{b_name} (Default)")
                            } else {
                                b_name.clone()
                            };
                            let open_url = prompt.url.clone();
                            let uri_ext = Rc::clone(&uri_col);
                            PillButton(
                                label,
                                palette.surface,
                                palette.text_primary,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag(format!("browser-choose-ext-{b_id}")),
                                move || match uri_ext.open_uri_in_browser(&open_url, &b_id) {
                                    Ok(()) => vm.get().on_external_handoff_ok(b_name.clone()),
                                    Err(err) => {
                                        vm.get().on_external_handoff_error(err.to_string());
                                    }
                                },
                            );
                        }
                    }

                    let sys_url = prompt.url.clone();
                    let uri_sys = Rc::clone(&uri_col);
                    PillButton(
                        "Open in System Default Browser".to_owned(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("browser-choose-system"),
                        move || match uri_sys.open_uri(&sys_url) {
                            Ok(()) => vm
                                .get()
                                .on_external_handoff_ok("System Default Browser".to_owned()),
                            Err(err) => vm.get().on_external_handoff_error(err.to_string()),
                        },
                    );

                    PillButton(
                        "Return to Chat".to_owned(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("browser-chooser-return"),
                        move || vm.get().on_dismiss_chooser(),
                    );
                },
            );
        });
    });
}

#[composable]
fn InAppBrowserTabDialog(
    tab: InAppBrowserTab,
    all_tabs: Vec<InAppBrowserTab>,
    status_message: Option<String>,
    error: Option<String>,
    vm: Handle<BrowserViewModel>,
    palette: CrangramPalette,
) {
    let controller = rememberWebViewController();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let init_url = tab.url.clone();
    let url_input = remember(move || TextFieldState::new(init_url)).with(|s| *s);
    let on_minimize = Callback::new(move || vm.get().on_minimize_active());

    crate::list_actions::ActionDialog(on_minimize, move |place| {
        let tab = tab.clone();
        let all_tabs = all_tabs.clone();
        let status_message = status_message.clone();
        let error = error.clone();
        let controller = controller.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let tab = tab.clone();
            let all_tabs = all_tabs.clone();
            let status_message = status_message.clone();
            let error = error.clone();
            let controller = controller.clone();

            Box(
                glass_modal_modifier(
                    place
                        .padding(10.0)
                        .width_in(320.0, 560.0)
                        .height_in(280.0, 680.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .clickable(|_: Point| {})
                .test_tag("in-app-browser-dialog"),
                BoxSpec::new(),
                move || {
                    let tab = tab.clone();
                    let all_tabs = all_tabs.clone();
                    let status_message = status_message.clone();
                    let error = error.clone();
                    let controller = controller.clone();

                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(14.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            let tab_id = tab.id;
                            let can_back = tab.can_go_back();
                            let can_fwd = tab.can_go_forward();
                            let cur_url = tab.url.clone();
                            let cur_title = tab.title.clone();
                            let cur_source = tab.source.clone();
                            let history = tab.history.clone();
                            let downloads = tab.downloads.clone();
                            let ctrl_nav = controller.clone();

                            let hdr_title_row = cur_title.clone();
                            let hdr_source_row = cur_source.clone();
                            // Top navigation bar: Back, Forward, Title/Source, Minimize, Close
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let ctrl_b = ctrl_nav.clone();
                                    PillButtonEnabled(
                                        "Back".to_owned(),
                                        palette.surface,
                                        palette.text_primary,
                                        can_back,
                                        Modifier::empty().test_tag("browser-tab-back"),
                                        move || {
                                            if let Some(prev) = vm.get().on_go_back() {
                                                url_input.set_text(&prev);
                                                let _ = ctrl_b;
                                            }
                                        },
                                    );
                                    let ctrl_f = ctrl_nav.clone();
                                    PillButtonEnabled(
                                        "Fwd".to_owned(),
                                        palette.surface,
                                        palette.text_primary,
                                        can_fwd,
                                        Modifier::empty().test_tag("browser-tab-forward"),
                                        move || {
                                            if let Some(next) = vm.get().on_go_forward() {
                                                url_input.set_text(&next);
                                                let _ = ctrl_f;
                                            }
                                        },
                                    );
                                    let hdr_title = hdr_title_row.clone();
                                    let hdr_badge = hdr_source_row.badge_label();
                                    Column(
                                        Modifier::empty().weight(1.0),
                                        ColumnSpec::new()
                                            .vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                                        move || {
                                            TextWithOptions(
                                                hdr_title.clone(),
                                                Modifier::empty().test_tag("browser-tab-title"),
                                                text_style(
                                                    13.5,
                                                    FontWeight::BOLD,
                                                    palette.text_primary,
                                                ),
                                                single_line_options(),
                                            );
                                            TextWithOptions(
                                                hdr_badge.clone(),
                                                Modifier::empty().test_tag("browser-tab-source"),
                                                text_style(
                                                    10.5,
                                                    FontWeight::MEDIUM,
                                                    palette.accent_text,
                                                ),
                                                single_line_options(),
                                            );
                                        },
                                    );
                                    PillButton(
                                        "Minimize".to_owned(),
                                        palette.surface,
                                        palette.text_primary,
                                        Modifier::empty().test_tag("browser-tab-minimize"),
                                        move || vm.get().on_minimize_active(),
                                    );
                                    VectorIconButtonWithModifier(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            30.0,
                                        ),
                                        Modifier::empty().test_tag("browser-tab-close"),
                                        move || vm.get().on_close_tab(tab_id),
                                    );
                                },
                            );

                            // Address bar + Go navigation (tracks history)
                            let typed_url = url_input.text();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    StyledTextField(
                                        url_input,
                                        InputFieldSpec::single_line("https://..."),
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("browser-tab-url-input"),
                                        palette,
                                    );
                                    let go_url = typed_url.clone();
                                    PillButton(
                                        "Go".to_owned(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        Modifier::empty().test_tag("browser-tab-go"),
                                        move || vm.get().on_navigate_active(go_url.clone(), None),
                                    );
                                },
                            );

                            if let Some(err) = error.clone() {
                                Text(
                                    err,
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            } else if let Some(msg) = status_message.clone() {
                                Text(
                                    msg,
                                    Modifier::empty().test_tag("browser-tab-status"),
                                    text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            // Embedded Cranpose WebView
                            let wv_url = cur_url.clone();
                            let wv_ctrl = controller.clone();
                            Box(
                                Modifier::empty()
                                    .fill_max_width()
                                    .height(220.0)
                                    .background(palette.surface)
                                    .rounded_corners(12.0),
                                BoxSpec::new(),
                                move || {
                                    WebViewWithController(
                                        &wv_url,
                                        &wv_ctrl,
                                        "",
                                        Modifier::empty()
                                            .fill_max_size()
                                            .test_tag("in-app-browser-webview"),
                                        move |event| {
                                            if let WebViewEvent::Loaded(loaded) = event {
                                                url_input.set_text(&loaded);
                                                vm.get().on_navigate_active(loaded, None);
                                            }
                                        },
                                    );
                                },
                            );

                            // Action bar: Reader handoff, Choose External Browser, Save/Download
                            let reader_url = cur_url.clone();
                            let choose_url = cur_url.clone();
                            let choose_title = cur_title;
                            let choose_src = cur_source;
                            let dl_url = cur_url;
                            FlowRow(
                                Modifier::empty().fill_max_width(),
                                FlowSpec::new()
                                    .main_axis_spacing(6.0)
                                    .cross_axis_spacing(6.0),
                                move || {
                                    let r_url = reader_url.clone();
                                    PillButton(
                                        "Reader View".to_owned(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("browser-tab-reader"),
                                        move || vm.get().on_handoff_to_reader(r_url.clone()),
                                    );
                                    let c_url = choose_url.clone();
                                    let c_title = choose_title.clone();
                                    let c_src = choose_src.clone();
                                    PillButton(
                                        "Choose Browser".to_owned(),
                                        palette.surface_elevated,
                                        palette.text_primary,
                                        Modifier::empty().test_tag("browser-tab-choose-browser"),
                                        move || {
                                            vm.get().on_open_chooser(
                                                &c_url,
                                                Some(c_title.clone()),
                                                c_src.clone(),
                                            );
                                        },
                                    );
                                    let d_url = dl_url.clone();
                                    PillButton(
                                        "Download File".to_owned(),
                                        palette.surface_elevated,
                                        palette.text_primary,
                                        Modifier::empty().test_tag("browser-tab-download"),
                                        move || {
                                            let fname = suggested_download_name(&d_url);
                                            vm.get().on_record_download(
                                                tab_id,
                                                fname,
                                                d_url.clone(),
                                                0,
                                                BrowserDownloadStatus::Completed,
                                            );
                                        },
                                    );
                                },
                            );

                            // History summary
                            Text(
                                format!("History ({}/{})", tab.history_index + 1, history.len()),
                                Modifier::empty().test_tag("browser-tab-history-count"),
                                text_style(11.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                            );

                            // Downloads section
                            if !downloads.is_empty() {
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(10.0)
                                        .padding(8.0)
                                        .test_tag("browser-tab-downloads"),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                                    move || {
                                        Text(
                                            format!("Downloads ({})", downloads.len()),
                                            Modifier::empty(),
                                            text_style(
                                                11.5,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_primary,
                                            ),
                                        );
                                        for entry in &downloads {
                                            let line = format!("↓ {}", entry.file_name);
                                            TextWithOptions(
                                                line,
                                                Modifier::empty().test_tag(format!(
                                                    "browser-download-{}",
                                                    entry.id
                                                )),
                                                text_style(
                                                    11.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_secondary,
                                                ),
                                                single_line_options(),
                                            );
                                        }
                                    },
                                );
                            }

                            // Open tabs switcher inside dialog
                            if all_tabs.len() > 1 {
                                let switcher_tabs = all_tabs.clone();
                                FlowRow(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("browser-tab-switcher"),
                                    FlowSpec::new()
                                        .main_axis_spacing(6.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for item in &switcher_tabs {
                                            let item_id = item.id;
                                            let is_active = item_id == tab_id;
                                            let label = format!(
                                                "{} ({})",
                                                item.title,
                                                item.source.badge_label()
                                            );
                                            PillButton(
                                                label,
                                                if is_active {
                                                    palette.accent
                                                } else {
                                                    palette.surface
                                                },
                                                if is_active {
                                                    palette.text_on_accent
                                                } else {
                                                    palette.text_primary
                                                },
                                                Modifier::empty().test_tag(format!(
                                                    "browser-switch-tab-{item_id}"
                                                )),
                                                move || vm.get().on_reopen_tab(item_id),
                                            );
                                        }
                                    },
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
        });
    });
}

#[composable]
fn ReopenBrowserTabsDock(
    tabs: Vec<InAppBrowserTab>,
    vm: Handle<BrowserViewModel>,
    palette: CrangramPalette,
) {
    let insets = cranpose::prelude::window_insets().safe_area;
    Row(
        crate::glass::floating_bar(
            Modifier::empty()
                .align(Alignment::BOTTOM_START)
                .padding_each(12.0, 0.0, 12.0, insets.bottom + 14.0),
            palette,
        )
        .padding_symmetric(10.0, 6.0)
        .test_tag("browser-tabs-dock"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Share, palette.accent_text, 14.0);
            for tab in &tabs {
                let tab_id = tab.id;
                let title = tab.title.clone();
                let badge = match &tab.source {
                    BrowserTabSource::MiniApp { .. } => "Mini App",
                    BrowserTabSource::InstantView => "Reader",
                    BrowserTabSource::Chat { .. } | BrowserTabSource::ChatLink => "Tab",
                };
                key(tab_id, move || {
                    PillButton(
                        format!("{badge}: {title}"),
                        palette.surface_elevated,
                        palette.text_primary,
                        Modifier::empty().test_tag(format!("browser-dock-reopen-{tab_id}")),
                        move || vm.get().on_reopen_tab(tab_id),
                    );
                });
            }
        },
    );
}

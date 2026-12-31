//! Liquid Glass Telegram Instant View reader modal (`B09`).

use std::rc::Rc;

use crangram_client::{
    BrowserTabSource, InstantViewBlock, InstantViewCaption, InstantViewLink, InstantViewLinkTarget,
    InstantViewListItem, InstantViewPage, InstantViewRelatedArticle, InstantViewState,
    InstantViewTableCell, InstantViewText, SummaryTarget,
};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, ContentScale, ImageRequest,
        LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text, TextOptions,
        TextOverflow, TextWithOptions, VerticalAlignment, composable, local_uri_handler, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton, VectorIconButtonWithModifier},
    presentation::{AppEvent, AppMessages, InstantViewViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{CrangramVerticalScrollbar, PillButton, content_image_key, glass_modal_modifier},
};

#[composable]
pub(crate) fn InstantViewSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let state = services
        .get()
        .telegram
        .instant_view()
        .collectAsStateWithLifecycle()
        .get();
    if !state.is_open() {
        return;
    }
    ViewModelStoreOwner(move || {
        InstantViewDialog(services, messages, palette);
    });
}

#[composable]
fn InstantViewDialog(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let vm = viewModel((), move |scope| {
        InstantViewViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close(),
        move || {
            let st = state.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("instant-view-dialog")
                        .width_in(310.0, 560.0)
                        .height_in(220.0, 680.0),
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
                            InstantViewHeader(st_col.clone(), palette, vm, services, messages);

                            if let Some(loading_url) = st_col.loading_url.clone() {
                                LoadingCard(loading_url, palette);
                            }

                            if let Some(anchor) = st_col.active_anchor.clone() {
                                ActiveAnchorBanner(anchor, palette, vm);
                            }

                            if let Some(err) = st_col.error.clone() {
                                ErrorCard(
                                    err,
                                    st_col.external_url().map(str::to_owned),
                                    !st_col.history.is_empty(),
                                    palette,
                                    vm,
                                );
                            }

                            if let Some(page) = st_col.page.clone() {
                                ArticleBody(page, st_col.active_anchor.clone(), palette, vm);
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
fn InstantViewHeader(
    state: InstantViewState,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
) {
    let uri = local_uri_handler().current();
    // The error card already exposes both navigation actions in larger controls.
    let has_back = state.error.is_none() && !state.history.is_empty();
    let header_title = state
        .page
        .as_ref()
        .and_then(|p| p.site_name.clone().or_else(|| p.title.clone()))
        .unwrap_or_else(|| "Instant View".to_owned());
    let subtitle = state
        .page
        .as_ref()
        .map(|p| {
            if p.display_url.trim().is_empty() {
                p.url.clone()
            } else {
                p.display_url.clone()
            }
        })
        .or_else(|| state.external_url().map(str::to_owned));
    let browser_url = state
        .external_url()
        .filter(|_| state.error.is_none())
        .map(str::to_owned);

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let title_text = header_title.clone();
            let sub_text = subtitle.clone();
            let open_url = browser_url.clone();
            let page_for_summary = state.page.clone();
            let uri_row = Rc::clone(&uri);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if has_back {
                        VectorIconButtonWithModifier(
                            IconKind::Back,
                            IconButtonSpec::round(
                                palette.surface_elevated,
                                palette.text_primary,
                                34.0,
                            ),
                            Modifier::empty().test_tag("instant-view-back"),
                            move || vm.get().on_back(),
                        );
                    }
                    let title_inner = title_text.clone();
                    let sub_inner = sub_text.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            TextWithOptions(
                                title_inner.clone(),
                                Modifier::empty().test_tag("instant-view-header-title"),
                                text_style(15.5, FontWeight::BOLD, palette.text_primary),
                                TextOptions {
                                    overflow: TextOverflow::Ellipsis,
                                    soft_wrap: false,
                                    max_lines: Some(1),
                                    min_lines: 1,
                                },
                            );
                            if let Some(sub) = &sub_inner {
                                TextWithOptions(
                                    sub.clone(),
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                    TextOptions {
                                        overflow: TextOverflow::Ellipsis,
                                        soft_wrap: false,
                                        max_lines: Some(1),
                                        min_lines: 1,
                                    },
                                );
                            }
                        },
                    );
                    if let Some(url) = open_url.clone() {
                        let uri_btn = Rc::clone(&uri_row);
                        let choose_url = url.clone();
                        let choose_title = title_text.clone();
                        PillButton(
                            "Browser".to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag("instant-view-open-browser"),
                            move || {
                                if let Err(err) = uri_btn.open_uri(&url) {
                                    log::warn!("Could not open the article in the browser: {err}");
                                }
                            },
                        );
                        PillButton(
                            "Choose".to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag("instant-view-choose-browser"),
                            move || {
                                messages.get().send(AppEvent::OpenExternalLink {
                                    url: choose_url.clone(),
                                    title: Some(choose_title.clone()),
                                    source: BrowserTabSource::InstantView,
                                });
                            },
                        );
                    }
                    if let Some(page) = page_for_summary.clone() {
                        let sum_title = page
                            .title
                            .clone()
                            .or_else(|| page.site_name.clone())
                            .unwrap_or_else(|| "Instant View Article".to_owned());
                        let sum_url = page.url.clone();
                        let sum_body = page.author.as_deref().map_or_else(
                            || format!("{sum_title}\n{sum_url}"),
                            |author| format!("{sum_title} — {author}\n{sum_url}"),
                        );
                        PillButton(
                            "Summarize".to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("instant-view-summarize"),
                            move || {
                                services.get().telegram.dispatch(
                                    crangram_client::ClientCommand::OpenTextSummary {
                                        target: SummaryTarget::Article {
                                            url: sum_url.clone(),
                                            title: sum_title.clone(),
                                            backing_message: None,
                                        },
                                        original_text: sum_body.clone(),
                                    },
                                );
                            },
                        );
                    }
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 34.0),
                        move || vm.get().on_close(),
                    );
                },
            );
        },
    );
}

#[composable]
fn LoadingCard(url: String, palette: CrangramPalette) {
    Row(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(12.0)
            .test_tag("instant-view-loading"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            CircularProgressIndicator(
                Modifier::empty().size_points(18.0, 18.0),
                palette.accent,
                2.0,
            );
            TextWithOptions(
                format!("Loading Instant View: {url}"),
                Modifier::empty().weight(1.0),
                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                TextOptions {
                    overflow: TextOverflow::Ellipsis,
                    soft_wrap: true,
                    max_lines: Some(2),
                    min_lines: 1,
                },
            );
        },
    );
}

#[composable]
fn ActiveAnchorBanner(anchor: String, palette: CrangramPalette, vm: Handle<InstantViewViewModel>) {
    Row(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 10.0, palette)
            .padding_symmetric(10.0, 6.0)
            .test_tag("instant-view-active-anchor"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                format!("Section: #{anchor}"),
                Modifier::empty().weight(1.0),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                TextOptions {
                    overflow: TextOverflow::Ellipsis,
                    soft_wrap: true,
                    max_lines: Some(2),
                    min_lines: 1,
                },
            );
            PillButton(
                "Clear".to_owned(),
                palette.surface,
                palette.text_secondary,
                Modifier::empty().test_tag("instant-view-clear-anchor"),
                move || vm.get().on_jump_anchor(String::new()),
            );
        },
    );
}

#[composable]
fn ErrorCard(
    error: String,
    external_url: Option<String>,
    can_go_back: bool,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let uri = local_uri_handler().current();
    Column(
        glass_modal_modifier(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(12.0)
            .test_tag("instant-view-error"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                error.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
            );
            let retry_url = external_url.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    if let Some(url) = &retry_url {
                        let url = url.clone();
                        PillButton(
                            "Retry".into(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("instant-view-error-retry"),
                            move || vm.get().on_retry(url.clone()),
                        );
                    }
                    if can_go_back {
                        PillButton(
                            "Go Back".into(),
                            palette.surface_elevated,
                            palette.text_primary,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("instant-view-error-back"),
                            move || vm.get().on_back(),
                        );
                    }
                },
            );
            if let Some(url) = external_url.clone() {
                let opener = Rc::clone(&uri);
                PillButton(
                    "Open in Browser".into(),
                    palette.surface_elevated,
                    palette.text_primary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("instant-view-error-browser"),
                    move || {
                        if let Err(err) = opener.open_uri(&url) {
                            log::warn!("Could not open the article in the browser: {err}");
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn ArticleBody(
    page: InstantViewPage,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let has_title_block = page
        .blocks
        .iter()
        .any(|b| matches!(b, InstantViewBlock::Title(_)));
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("instant-view-body"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            if !has_title_block && let Some(title) = &page.title {
                Text(
                    title.clone(),
                    Modifier::empty(),
                    text_style(20.0, FontWeight::BOLD, palette.text_primary),
                );
            }
            if let Some(views) = page.views
                && views > 0
            {
                Text(
                    format!("{views} views"),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            for (idx, block) in page.blocks.iter().enumerate() {
                RenderBlock(block.clone(), idx, active_anchor.clone(), palette, vm);
            }
        },
    );
}

#[composable]
fn RenderBlock(
    block: InstantViewBlock,
    index: usize,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    match block {
        InstantViewBlock::Kicker(text) => {
            RichTextBlock(
                text,
                12.0,
                FontWeight::BOLD,
                palette.accent_text,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Title(text) => {
            RichTextBlock(
                text,
                21.0,
                FontWeight::BOLD,
                palette.text_primary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Subtitle(text) => {
            RichTextBlock(
                text,
                15.0,
                FontWeight::MEDIUM,
                palette.text_secondary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::AuthorDate {
            author,
            published_date,
        } => {
            let line = if published_date > 0 && !author.is_empty() {
                format!(
                    "{} · {}",
                    author.plain.trim(),
                    format_unix_date(published_date)
                )
            } else if published_date > 0 {
                format_unix_date(published_date)
            } else {
                author.plain.trim().to_owned()
            };
            if !line.is_empty() {
                Text(
                    line,
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            RenderLinks(&author.links, palette, vm);
        }
        InstantViewBlock::Header(text) => {
            RichTextBlock(
                text,
                17.5,
                FontWeight::BOLD,
                palette.text_primary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Subheader(text) => {
            RichTextBlock(
                text,
                15.5,
                FontWeight::SEMI_BOLD,
                palette.text_primary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Heading { level, text } => {
            let size = match level {
                1 => 19.0,
                2 => 17.0,
                3 => 15.5,
                4 => 14.5,
                _ => 13.5,
            };
            RichTextBlock(
                text,
                size,
                FontWeight::BOLD,
                palette.text_primary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Paragraph(text) => {
            RichTextBlock(
                text,
                13.5,
                FontWeight::NORMAL,
                palette.text_primary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Preformatted { text, language } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.code_bg)
                    .rounded_corners(10.0)
                    .padding(10.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                move || {
                    if !language.trim().is_empty() {
                        Text(
                            language.clone(),
                            Modifier::empty(),
                            text_style(11.0, FontWeight::BOLD, palette.accent_text),
                        );
                    }
                    Text(
                        text.plain.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                    );
                },
            );
        }
        InstantViewBlock::Math { source } => {
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.code_bg)
                    .rounded_corners(10.0)
                    .padding(10.0),
                BoxSpec::new(),
                move || {
                    Text(
                        source.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                    );
                },
            );
        }
        InstantViewBlock::Thinking(text) => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(10.0)
                    .padding(10.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                move || {
                    Text(
                        text.plain.clone(),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
        }
        InstantViewBlock::Blockquote {
            text,
            blocks,
            caption,
            pullquote,
            collapsed,
        } => {
            BlockquoteView(
                BlockquoteData {
                    text,
                    blocks,
                    caption,
                    pullquote,
                    collapsed,
                },
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::List { items, .. } => {
            ListBlockView(items, active_anchor, palette, vm);
        }
        InstantViewBlock::Details {
            title,
            open_default,
            blocks,
        } => {
            DetailsBlockView(
                title,
                open_default,
                blocks,
                index,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Table { title, rows } => {
            TableBlockView(title, rows, palette, vm);
        }
        InstantViewBlock::Divider => {
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(1.0)
                    .background(palette.divider),
                BoxSpec::new(),
                || {},
            );
        }
        InstantViewBlock::Anchor(name) => {
            let highlighted = active_anchor.as_deref() == Some(name.as_str());
            if highlighted {
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface_elevated)
                        .rounded_corners(8.0)
                        .padding_symmetric(8.0, 4.0)
                        .test_tag(format!("instant-view-anchor-{name}")),
                    BoxSpec::new(),
                    move || {
                        Text(
                            format!("#{name}"),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::BOLD, palette.accent_text),
                        );
                    },
                );
            }
        }
        InstantViewBlock::Photo {
            photo_id,
            preview_bytes,
            caption,
            url,
            webpage_id,
            spoiler,
        } => {
            PhotoBlockView(
                PhotoBlockData {
                    photo_id,
                    preview_bytes,
                    caption,
                    url,
                    webpage_id,
                    spoiler,
                },
                palette,
                vm,
            );
        }
        InstantViewBlock::Video {
            video_id,
            preview_bytes,
            duration_secs,
            caption,
            spoiler,
        } => {
            VideoBlockView(
                video_id,
                preview_bytes,
                duration_secs,
                caption,
                spoiler,
                palette,
                vm,
            );
        }
        InstantViewBlock::Audio {
            title,
            performer,
            duration_secs,
            caption,
            ..
        } => {
            let heading = title.unwrap_or_else(|| "Audio".to_owned());
            let mut meta = performer.unwrap_or_default();
            if let Some(secs) = duration_secs {
                if !meta.is_empty() {
                    meta.push_str(" · ");
                }
                meta.push_str(&format!("{}:{:02}", secs / 60, secs % 60));
            }
            MediaMetaCard("Audio", heading, meta, caption, palette, vm);
        }
        InstantViewBlock::Document {
            file_name,
            mime_type,
            size_bytes,
            caption,
            ..
        } => {
            let meta = if size_bytes > 0 {
                format!("{mime_type} · {} KB", (size_bytes / 1024).max(1))
            } else {
                mime_type
            };
            MediaMetaCard("Document", file_name, meta, caption, palette, vm);
        }
        InstantViewBlock::Cover(inner) => {
            RenderBlock(*inner, index, active_anchor, palette, vm);
        }
        InstantViewBlock::Embed { url, caption } => {
            EmbedBlockView(url, caption, palette, vm);
        }
        InstantViewBlock::EmbedPost {
            url,
            webpage_id,
            author,
            date,
            blocks,
            caption,
        } => {
            EmbedPostView(
                EmbedPostData {
                    url,
                    webpage_id,
                    author,
                    date,
                    blocks,
                    caption,
                },
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Gallery {
            items,
            caption,
            slideshow,
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(12.0)
                    .padding(10.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        if slideshow {
                            format!("Slideshow ({} items)", items.len())
                        } else {
                            format!("Gallery ({} items)", items.len())
                        },
                        Modifier::empty(),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                    );
                    for (child_idx, item) in items.iter().enumerate() {
                        RenderBlock(item.clone(), child_idx, active_anchor.clone(), palette, vm);
                    }
                    RenderCaption(caption.clone(), palette, vm);
                },
            );
        }
        InstantViewBlock::Channel {
            title, username, ..
        } => {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(12.0)
                    .padding(10.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    Text(
                        title.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::BOLD, palette.text_primary),
                    );
                    if let Some(handle) = &username {
                        Text(
                            format!("@{handle}"),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }
                },
            );
        }
        InstantViewBlock::Map {
            lat_e6,
            lon_e6,
            zoom,
            caption,
        } => {
            let lat = (lat_e6 as f64) / 1_000_000.0;
            let lon = (lon_e6 as f64) / 1_000_000.0;
            let coords = format!("{lat:.5}, {lon:.5} (zoom {zoom})");
            MediaMetaCard("Map", coords, String::new(), caption, palette, vm);
        }
        InstantViewBlock::RelatedArticles { title, articles } => {
            RelatedArticlesView(title, articles, palette, vm);
        }
        InstantViewBlock::Buttons(buttons) => {
            let uri = local_uri_handler().current();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    for btn in buttons.iter().cloned() {
                        let uri_btn = Rc::clone(&uri);
                        PillButton(
                            btn.label,
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty(),
                            move || {
                                if let Some(url) = &btn.url
                                    && let Err(err) = uri_btn.open_uri(url)
                                {
                                    log::warn!(
                                        "failed to open Instant View button URL {url}: {err}"
                                    );
                                }
                            },
                        );
                    }
                },
            );
        }
        InstantViewBlock::Footer(text) => {
            RichTextBlock(
                text,
                11.5,
                FontWeight::NORMAL,
                palette.text_secondary,
                active_anchor,
                palette,
                vm,
            );
        }
        InstantViewBlock::Unsupported => {
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(10.0)
                    .padding(10.0)
                    .test_tag("instant-view-unsupported"),
                BoxSpec::new(),
                move || {
                    Text(
                        "This block is not supported in Instant View. Use Browser above to view the full page.",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
        }
    }
}

#[composable]
fn RichTextBlock(
    text: InstantViewText,
    size: f32,
    weight: FontWeight,
    color: Color,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let highlighted = active_anchor
        .as_deref()
        .is_some_and(|a| text.anchors.iter().any(|cand| cand == a));
    let container_mod = if highlighted {
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface_elevated)
            .rounded_corners(8.0)
            .padding(6.0)
    } else {
        Modifier::empty().fill_max_width()
    };
    Column(
        container_mod,
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            if !text.is_empty() {
                Text(
                    text.plain.clone(),
                    Modifier::empty(),
                    text_style(size, weight, color),
                );
            }
            RenderLinks(&text.links, palette, vm);
        },
    );
}

#[composable]
fn RenderLinks(
    links: &[InstantViewLink],
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    if links.is_empty() {
        return;
    }
    let uri = local_uri_handler().current();
    let owned: Vec<InstantViewLink> = links.to_vec();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            for (idx, link) in owned.iter().cloned().enumerate() {
                let uri_click = Rc::clone(&uri);
                let label = match &link.target {
                    InstantViewLinkTarget::Anchor(name) => format!("Jump to #{name}"),
                    InstantViewLinkTarget::Url { webpage_id, .. } if *webpage_id != 0 => {
                        format!("{} (Instant View)", link.label)
                    }
                    _ => link.label.clone(),
                };
                let tag = match &link.target {
                    InstantViewLinkTarget::Anchor(name) => {
                        format!("instant-view-anchor-link-{name}")
                    }
                    _ => format!("instant-view-link-{idx}"),
                };
                PillButton(
                    label,
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag(tag),
                    move || match &link.target {
                        InstantViewLinkTarget::Anchor(name) => {
                            vm.get().on_jump_anchor(name.clone());
                        }
                        InstantViewLinkTarget::Url { url, webpage_id } => {
                            if *webpage_id != 0 {
                                vm.get().on_open(url.clone(), Some(*webpage_id), None);
                            } else if let Err(err) = uri_click.open_uri(url) {
                                log::warn!("failed to open Instant View link {url}: {err}");
                            }
                        }
                        InstantViewLinkTarget::Email(addr) => {
                            let mailto = format!("mailto:{addr}");
                            if let Err(err) = uri_click.open_uri(&mailto) {
                                log::warn!("failed to open email link {mailto}: {err}");
                            }
                        }
                        InstantViewLinkTarget::Phone(tel) => {
                            let href = format!("tel:{tel}");
                            if let Err(err) = uri_click.open_uri(&href) {
                                log::warn!("failed to open phone link {href}: {err}");
                            }
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn RenderCaption(
    caption: InstantViewCaption,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    if caption.is_empty() {
        return;
    }
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
        move || {
            if !caption.text.is_empty() {
                RichTextBlock(
                    caption.text.clone(),
                    12.0,
                    FontWeight::NORMAL,
                    palette.text_secondary,
                    None,
                    palette,
                    vm,
                );
            }
            if !caption.credit.is_empty() {
                RichTextBlock(
                    caption.credit.clone(),
                    11.0,
                    FontWeight::MEDIUM,
                    palette.text_secondary,
                    None,
                    palette,
                    vm,
                );
            }
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct BlockquoteData {
    text: InstantViewText,
    blocks: Vec<InstantViewBlock>,
    caption: InstantViewText,
    pullquote: bool,
    collapsed: bool,
}

#[composable]
fn BlockquoteView(
    data: BlockquoteData,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let expanded = rememberMutableStateOf(|| !data.collapsed);
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(10.0)
            .padding(10.0),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            Box(
                Modifier::empty()
                    .width(3.0)
                    .height_in(24.0, 120.0)
                    .background(palette.accent)
                    .rounded_corners(1.5),
                BoxSpec::new(),
                || {},
            );
            let txt = data.text.clone();
            let blks = data.blocks.clone();
            let cap = data.caption.clone();
            let anchor_inner = active_anchor.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    if data.collapsed {
                        let toggle = expanded;
                        PillButton(
                            if expanded.get() {
                                "Hide quote"
                            } else {
                                "Show quote"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty(),
                            move || toggle.set(!toggle.get()),
                        );
                    }
                    if expanded.get() {
                        if !txt.is_empty() {
                            RichTextBlock(
                                txt.clone(),
                                if data.pullquote { 15.0 } else { 13.0 },
                                if data.pullquote {
                                    FontWeight::SEMI_BOLD
                                } else {
                                    FontWeight::NORMAL
                                },
                                palette.text_primary,
                                anchor_inner.clone(),
                                palette,
                                vm,
                            );
                        }
                        for (i, child) in blks.iter().enumerate() {
                            RenderBlock(child.clone(), i, anchor_inner.clone(), palette, vm);
                        }
                        if !cap.is_empty() {
                            RichTextBlock(
                                cap.clone(),
                                11.5,
                                FontWeight::MEDIUM,
                                palette.text_secondary,
                                None,
                                palette,
                                vm,
                            );
                        }
                    }
                },
            );
        },
    );
}

#[composable]
fn ListBlockView(
    items: Vec<InstantViewListItem>,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for (idx, item) in items.iter().cloned().enumerate() {
                let anchor_inner = active_anchor.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        Text(
                            item.marker.clone(),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                        let text_opt = item.text.clone();
                        let blocks_vec = item.blocks.clone();
                        let anchor_row = anchor_inner.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                            move || {
                                if let Some(txt) = &text_opt {
                                    RichTextBlock(
                                        txt.clone(),
                                        13.0,
                                        FontWeight::NORMAL,
                                        palette.text_primary,
                                        anchor_row.clone(),
                                        palette,
                                        vm,
                                    );
                                }
                                for (b_idx, child) in blocks_vec.iter().enumerate() {
                                    RenderBlock(
                                        child.clone(),
                                        idx * 32 + b_idx,
                                        anchor_row.clone(),
                                        palette,
                                        vm,
                                    );
                                }
                            },
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn DetailsBlockView(
    title: InstantViewText,
    open_default: bool,
    blocks: Vec<InstantViewBlock>,
    index: usize,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let open = rememberMutableStateOf(|| open_default);
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let label = if open.get() {
                format!("▾ {}", title.plain.trim())
            } else {
                format!("▸ {}", title.plain.trim())
            };
            PillButton(
                label,
                palette.surface_elevated,
                palette.text_primary,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("instant-view-details-{index}")),
                move || open.set(!open.get()),
            );
            if open.get() {
                for (i, child) in blocks.iter().enumerate() {
                    RenderBlock(child.clone(), i, active_anchor.clone(), palette, vm);
                }
            }
        },
    );
}

#[composable]
fn TableBlockView(
    title: InstantViewText,
    rows: Vec<Vec<InstantViewTableCell>>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(10.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if !title.is_empty() {
                RichTextBlock(
                    title.clone(),
                    13.0,
                    FontWeight::BOLD,
                    palette.text_primary,
                    None,
                    palette,
                    vm,
                );
            }
            for row in &rows {
                let cells = row.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        for cell in &cells {
                            Text(
                                cell.text.plain.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(
                                    12.0,
                                    if cell.header {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    },
                                    palette.text_primary,
                                ),
                            );
                        }
                    },
                );
            }
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct PhotoBlockData {
    photo_id: i64,
    preview_bytes: Option<crangram_client::SharedBytes>,
    caption: InstantViewCaption,
    url: Option<String>,
    webpage_id: Option<i64>,
    spoiler: bool,
}

#[composable]
fn PhotoBlockView(
    data: PhotoBlockData,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let revealed = rememberMutableStateOf(|| !data.spoiler);
    let uri = local_uri_handler().current();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(8.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if !revealed.get() {
                PillButton(
                    "Reveal spoiler image".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().fill_max_width(),
                    move || revealed.set(true),
                );
            } else if let Some(raw) = data.preview_bytes.as_ref().filter(|b| !b.is_empty()) {
                let prefix = format!("iv-photo-{}", data.photo_id);
                let req = ImageRequest::bytes(content_image_key(&prefix, raw), raw.to_arc());
                let click_url = data.url.clone();
                let click_wp = data.webpage_id;
                let uri_img = Rc::clone(&uri);
                let mut m = Modifier::empty()
                    .fill_max_width()
                    .height(180.0)
                    .rounded_corners(8.0)
                    .clip_to_bounds();
                if let Some(url) = click_url {
                    m = m.clickable(move |_: Point| {
                        if let Some(wp_id) = click_wp.filter(|&id| id != 0) {
                            vm.get().on_open(url.clone(), Some(wp_id), None);
                        } else if let Err(err) = uri_img.open_uri(&url) {
                            log::warn!("failed to open photo URL {url}: {err}");
                        }
                    });
                }
                Box(m, BoxSpec::new(), move || {
                    AsyncImage(
                        req.clone(),
                        Some("Instant View photo".to_owned()),
                        Modifier::empty().fill_max_size(),
                        ContentScale::Crop,
                        || {},
                        |_| {},
                    );
                });
            } else {
                Text(
                    "Photo attachment",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            RenderCaption(data.caption.clone(), palette, vm);
        },
    );
}

#[composable]
fn VideoBlockView(
    video_id: i64,
    preview_bytes: Option<crangram_client::SharedBytes>,
    duration_secs: Option<i32>,
    caption: InstantViewCaption,
    spoiler: bool,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let label = duration_secs.map_or_else(
        || format!("Video #{video_id}"),
        |s| format!("Video · {}:{:02}", s / 60, s % 60),
    );
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if !spoiler && let Some(raw) = preview_bytes.as_ref().filter(|b| !b.is_empty()) {
                let prefix = format!("iv-video-{video_id}");
                let req = ImageRequest::bytes(content_image_key(&prefix, raw), raw.to_arc());
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .height(150.0)
                        .rounded_corners(8.0)
                        .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        AsyncImage(
                            req.clone(),
                            Some("Instant View video preview".to_owned()),
                            Modifier::empty().fill_max_size(),
                            ContentScale::Crop,
                            || {},
                            |_| {},
                        );
                    },
                );
            }
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            RenderCaption(caption.clone(), palette, vm);
        },
    );
}

#[composable]
fn MediaMetaCard(
    kind: &'static str,
    title: String,
    meta: String,
    caption: InstantViewCaption,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                kind,
                Modifier::empty(),
                text_style(11.0, FontWeight::BOLD, palette.accent_text),
            );
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if !meta.is_empty() {
                Text(
                    meta.clone(),
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            RenderCaption(caption.clone(), palette, vm);
        },
    );
}

#[composable]
fn EmbedBlockView(
    url: Option<String>,
    caption: InstantViewCaption,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let uri = local_uri_handler().current();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Embedded Content",
                Modifier::empty(),
                text_style(11.5, FontWeight::BOLD, palette.accent_text),
            );
            if let Some(u) = url.clone() {
                let uri_open = Rc::clone(&uri);
                PillButton(
                    format!("Open {u}"),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty(),
                    move || {
                        if let Err(err) = uri_open.open_uri(&u) {
                            log::warn!("failed to open embed URL {u}: {err}");
                        }
                    },
                );
            }
            RenderCaption(caption.clone(), palette, vm);
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
struct EmbedPostData {
    url: String,
    webpage_id: i64,
    author: String,
    date: i32,
    blocks: Vec<InstantViewBlock>,
    caption: InstantViewCaption,
}

#[composable]
fn EmbedPostView(
    data: EmbedPostData,
    active_anchor: Option<String>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    let uri = local_uri_handler().current();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let header = if data.date > 0 {
                format!("{} · {}", data.author, format_unix_date(data.date))
            } else {
                data.author.clone()
            };
            Text(
                header,
                Modifier::empty(),
                text_style(12.5, FontWeight::BOLD, palette.text_primary),
            );
            for (i, child) in data.blocks.iter().enumerate() {
                RenderBlock(child.clone(), i, active_anchor.clone(), palette, vm);
            }
            if !data.url.trim().is_empty() {
                let url = data.url.clone();
                let wp_id = data.webpage_id;
                let uri_open = Rc::clone(&uri);
                PillButton(
                    "Open original post".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty(),
                    move || {
                        if wp_id != 0 {
                            vm.get().on_open(url.clone(), Some(wp_id), None);
                        } else if let Err(err) = uri_open.open_uri(&url) {
                            log::warn!("failed to open embedded post {url}: {err}");
                        }
                    },
                );
            }
            RenderCaption(data.caption.clone(), palette, vm);
        },
    );
}

#[composable]
fn RelatedArticlesView(
    title: InstantViewText,
    articles: Vec<InstantViewRelatedArticle>,
    palette: CrangramPalette,
    vm: Handle<InstantViewViewModel>,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let heading = if title.is_empty() {
                "Related Articles".to_owned()
            } else {
                title.plain.clone()
            };
            Text(
                heading,
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
            for (idx, art) in articles.iter().cloned().enumerate() {
                let url = art.url.clone();
                let wp_id = (art.webpage_id != 0).then_some(art.webpage_id);
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface)
                        .rounded_corners(12.0)
                        .clickable(move |_: Point| {
                            vm.get().on_open(url.clone(), wp_id, None);
                        })
                        .padding(10.0)
                        .test_tag(format!("instant-view-related-{idx}")),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                    move || {
                        Text(
                            art.title.clone().unwrap_or_else(|| art.url.clone()),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                        if let Some(desc) = &art.description {
                            TextWithOptions(
                                desc.clone(),
                                Modifier::empty(),
                                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                TextOptions {
                                    overflow: TextOverflow::Ellipsis,
                                    soft_wrap: true,
                                    max_lines: Some(2),
                                    min_lines: 1,
                                },
                            );
                        }
                        if let Some(author) = &art.author {
                            Text(
                                author.clone(),
                                Modifier::empty(),
                                text_style(11.0, FontWeight::MEDIUM, palette.text_secondary),
                            );
                        }
                    },
                );
            }
        },
    );
}

fn format_unix_date(unix_secs: i32) -> String {
    let days = i64::from(unix_secs).div_euclid(86_400);
    // Howard Hinnant civil-from-days conversion.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

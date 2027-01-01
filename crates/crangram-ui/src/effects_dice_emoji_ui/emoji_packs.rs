//! The pack picker uses Telegram set IDs for list identity and actions.
use std::sync::Arc;

use crangram_client::{CustomEmojiPackSummary, EffectsDiceEmojiState};
use cranpose::{
    liquid::{LiquidSegmentedControl, ProvideLiquidSegmentedStyle, liquid_segmented_style},
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions, VerticalAlignment,
        composable, key, rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, SearchInput, StyledSearchField, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Catalog {
    Featured,
    Installed,
    Search,
}

impl Catalog {
    fn packs(self, state: &EffectsDiceEmojiState) -> &[CustomEmojiPackSummary] {
        match self {
            Self::Featured => &state.featured_emoji_packs,
            Self::Installed => &state.installed_emoji_packs,
            Self::Search => &state.searched_emoji_packs,
        }
    }
}

#[composable]
pub(super) fn EmojiPacksTab(
    state: Arc<EffectsDiceEmojiState>,
    input: SearchInput,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let selection = rememberMutableStateOf(|| None);
    let catalog = if !state.emoji_pack_search_query.is_empty() {
        Catalog::Search
    } else {
        selection.get().unwrap_or_else(|| {
            if state.featured_emoji_packs.is_empty() && !state.installed_emoji_packs.is_empty() {
                Catalog::Installed
            } else {
                Catalog::Featured
            }
        })
    };
    let submit = move || {
        input.accept();
        vm.get().on_search_custom_emoji_packs(input.field.text());
    };
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledSearchField(
                input,
                "Search packs".into(),
                None,
                Modifier::empty()
                    .weight(1.0)
                    .test_tag("c08-emoji-pack-search"),
                palette,
                Some(Callback::new(move || {
                    input.field.set_text("");
                    vm.get().on_search_custom_emoji_packs(String::new());
                })),
                Some(Callback::new(submit)),
            );
            PillButton(
                "Search".into(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("c08-emoji-pack-search-btn"),
                submit,
            );
        },
    );
    key(
        (catalog, state.emoji_pack_search_query.clone()),
        move || {
            let entries = Arc::clone(&state);
            LazyColumn(
                Modifier::empty()
                    .fill_max_width()
                    .clip_to_bounds()
                    .test_tag("c08-emoji-pack-list"),
                rememberLazyListState(),
                LazyColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move |scope| {
                    if catalog != Catalog::Search {
                        scope.item(move || {
                            let mut style = liquid_segmented_style();
                            style.height = style.height.max(44.0);
                            ProvideLiquidSegmentedStyle(style, move || {
                                LiquidSegmentedControl(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("c08-pack-catalog"),
                                    usize::from(catalog == Catalog::Installed),
                                    move |index| {
                                        selection.set(Some(if index == 0 {
                                            Catalog::Featured
                                        } else {
                                            Catalog::Installed
                                        }));
                                    },
                                    move |tabs| {
                                        tabs.segment("Featured");
                                        tabs.segment("Installed");
                                    },
                                );
                            });
                        });
                    }
                    scope.item(move || EmojiMatches(palette, vm));
                    if !entries.matched_custom_emojis.is_empty() {
                        let results = Arc::clone(&entries);
                        scope.item(move || MatchedEmojiPreview(&results, palette));
                    }
                    let count = catalog.packs(&entries).len();
                    if count == 0 {
                        let label = if entries.emoji_packs_loading {
                            "Loading emoji packs…"
                        } else if catalog == Catalog::Installed {
                            "No installed emoji packs"
                        } else {
                            "No custom emoji packs found"
                        };
                        scope.item(move || {
                            Text(
                                label,
                                Modifier::empty(),
                                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                            );
                        });
                    }
                    let keys = Arc::clone(&entries);
                    let packs = Arc::clone(&entries);
                    scope.items(
                        LazyItems::new(count)
                            .key(move |i| catalog.packs(&keys)[i].id.cast_unsigned()),
                        move |i| EmojiPackRow(&catalog.packs(&packs)[i], palette, vm),
                    );
                },
            );
        },
    );
}

#[composable]
fn EmojiMatches(palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (idx, emoticon) in ["🔥", "❤️", "✨"].into_iter().enumerate() {
                PillButton(
                    format!("Match {emoticon}"),
                    palette.surface_elevated,
                    palette.text_primary,
                    Modifier::empty().test_tag(format!("c08-emoticon-search-{idx}")),
                    move || vm.get().on_search_custom_emoji_by_emoticon(emoticon.into()),
                );
            }
        },
    );
}

#[composable]
fn MatchedEmojiPreview(state: &EffectsDiceEmojiState, palette: CrangramPalette) {
    let preview = state
        .matched_custom_emojis
        .iter()
        .map(|m| m.alt.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Text(
        format!("Custom emojis: {preview}"),
        Modifier::empty().test_tag("c08-custom-emoji-matches"),
        text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
    );
}

#[composable]
fn EmojiPackRow(
    pack: &CustomEmojiPackSummary,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let id = pack.id;
    let access_hash = pack.access_hash;
    let short_name = pack.short_name.clone();
    let title = pack.title.clone();
    let count = pack.count;
    let installed = pack.installed;
    let samples = pack.sample_emojis.join(" ");
    Row(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(12.0)
            .background(palette.surface)
            .padding_symmetric(12.0, 8.0)
            .test_tag(format!("c08-emoji-pack-{id}")),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let title_col = title.clone();
            let samples_col = samples.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        title_col.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        if samples_col.is_empty() {
                            format!("{count} custom emojis")
                        } else {
                            format!("{samples_col} · {count} emojis")
                        },
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            if installed {
                PillButton(
                    "Remove".to_owned(),
                    palette.surface_elevated,
                    palette.danger_red,
                    Modifier::empty().test_tag(format!("c08-emoji-pack-remove-{id}")),
                    move || {
                        vm.get().on_uninstall_custom_emoji_pack(id, access_hash);
                    },
                );
            } else {
                let sn = short_name.clone();
                PillButton(
                    "Install".to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty().test_tag(format!("c08-emoji-pack-install-{id}")),
                    move || {
                        vm.get()
                            .on_install_custom_emoji_pack(id, access_hash, sn.clone());
                    },
                );
            }
        },
    );
}

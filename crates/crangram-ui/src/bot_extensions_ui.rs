// Liquid Glass modals for bot URL login confirmation, requested peer selection,
// and Telegram Games high scores, updates, and score sharing (B03).

use std::sync::Arc;

use crangram_client::{
    ActiveGameSession, BotExtensionsState, ChatId, GameScoreUpdate, RequestedPeerCandidate,
    RequestedPeerRequest, UrlAuthDecision, UrlAuthPrompt,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::BotExtensionsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn BotExtensionsSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let state = services
        .get()
        .telegram
        .bot_extensions()
        .collectAsStateWithLifecycle()
        .get();
    let active = state.url_auth_loading
        || state.url_auth_prompt.is_some()
        || state.url_auth_accepted_url.is_some()
        || state.peer_picker.is_some()
        || state.active_game.is_some();
    if !active {
        return;
    }

    ViewModelStoreOwner(move || {
        let vm = viewModel("bot-extensions-root", move |scope| {
            BotExtensionsViewModel::new(scope, services.get().telegram.clone())
        });
        let st = vm.get().state().collectAsStateWithLifecycle().get();
        if let Some(prompt) = st.url_auth_prompt.clone() {
            BotLoginConfirmDialog(Arc::clone(&st), prompt, vm, palette);
        } else if let Some(url) = st.url_auth_accepted_url.clone() {
            BotLoginAcceptedDialog(Arc::clone(&st), url, vm, palette);
        } else if let Some(req) = st.peer_picker.clone() {
            RequestedPeerPickerDialog(Arc::clone(&st), req, vm, palette);
        } else if let Some(game) = st.active_game.clone() {
            GameLeaderboardDialog(Arc::clone(&st), game, vm, palette);
        }
    });
}

#[composable]
fn BotLoginConfirmDialog(
    state: Arc<BotExtensionsState>,
    prompt: UrlAuthPrompt,
    vm: Handle<BotExtensionsViewModel>,
    palette: CrangramPalette,
) {
    let write_allowed = rememberMutableStateOf(|| false);
    let share_phone = rememberMutableStateOf(|| false);
    let selected_code = rememberMutableStateOf(|| Option::<String>::None);
    let on_close = Callback::new(move || vm.get().on_cancel_url_auth());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let prompt = prompt.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let prompt = prompt.clone();
            let close_btn = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .padding(16.0)
                .test_tag("bot-url-auth-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                "Confirm Telegram Login",
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("bot-url-auth-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    let bot_line = match &prompt.bot_username {
                        Some(uname) => format!("Bot: {} (@{uname})", prompt.bot_title),
                        None => format!("Bot: {}", prompt.bot_title),
                    };
                    Text(
                        bot_line,
                        Modifier::empty().test_tag("bot-url-auth-bot"),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        format!("Domain: {}", prompt.domain),
                        Modifier::empty().test_tag("bot-url-auth-domain"),
                        text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                    );

                    let meta: Vec<String> = [
                        prompt.browser.clone(),
                        prompt.platform.clone(),
                        prompt.region.clone(),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    if !meta.is_empty() {
                        Text(
                            meta.join(" · "),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }

                    if prompt.request_wallet {
                        Text(
                            "Wallet login authorization is not supported in CranGram.",
                            Modifier::empty().test_tag("bot-url-auth-wallet-unsupported"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("bot-url-auth-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    if prompt.request_write_access {
                        let allowed = write_allowed.get();
                        PillButton(
                            if allowed {
                                "Allow bot to send me messages: YES"
                            } else {
                                "Allow bot to send me messages: NO"
                            }
                            .to_owned(),
                            if allowed {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            palette.text_primary,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("bot-url-auth-write"),
                            move || write_allowed.set(!allowed),
                        );
                    }

                    if prompt.request_phone_number {
                        let share = share_phone.get();
                        PillButton(
                            if share {
                                "Share my phone number: YES"
                            } else {
                                "Share my phone number: NO"
                            }
                            .to_owned(),
                            if share {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            palette.text_primary,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("bot-url-auth-phone"),
                            move || share_phone.set(!share),
                        );
                    }

                    if prompt.match_codes_first && !prompt.match_codes.is_empty() {
                        let codes = prompt.match_codes.clone();
                        FlowRow(
                            Modifier::empty().fill_max_width(),
                            FlowSpec::new()
                                .main_axis_spacing(8.0)
                                .cross_axis_spacing(6.0),
                            move || {
                                for code in &codes {
                                    let active = selected_code.get().as_deref() == Some(code);
                                    let c = code.clone();
                                    PillButton(
                                        c.clone(),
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
                                        Modifier::empty().test_tag(format!("bot-url-code-{c}")),
                                        move || selected_code.set(Some(c.clone())),
                                    );
                                }
                            },
                        );
                    }

                    let busy = state.url_auth_loading;
                    let wallet_blocked = prompt.request_wallet;
                    let needs_code = prompt.match_codes_first && selected_code.get().is_none();
                    let chosen_code = selected_code.get();
                    let w = write_allowed.get();
                    let p = share_phone.get();
                    let cancel_cb = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            let cancel = cancel_cb.clone();
                            let code_send = chosen_code.clone();
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-url-auth-cancel"),
                                move || cancel.call(),
                            );
                            PillButtonEnabled(
                                if busy {
                                    "Authorizing…"
                                } else {
                                    "Authorize Login"
                                }
                                .to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !busy && !wallet_blocked && !needs_code,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-url-auth-accept"),
                                move || {
                                    vm.get().on_accept_url_auth(UrlAuthDecision {
                                        write_allowed: w,
                                        share_phone_number: p,
                                        match_code: code_send.clone(),
                                    });
                                },
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn BotLoginAcceptedDialog(
    state: Arc<BotExtensionsState>,
    url: String,
    vm: Handle<BotExtensionsViewModel>,
    palette: CrangramPalette,
) {
    let on_close = Callback::new(move || vm.get().on_cancel_url_auth());
    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let url = url.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let url = url.clone();
            let close_btn = on_close.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 420.0).fill_max_width(),
                    20.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .padding(16.0)
                .test_tag("bot-url-auth-accepted-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    Text(
                        state
                            .status_message
                            .clone()
                            .unwrap_or_else(|| "Bot login confirmed.".to_owned()),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                    );
                    TextWithOptions(
                        url.clone(),
                        Modifier::empty().fill_max_width(),
                        text_style(12.5, FontWeight::NORMAL, palette.accent_text),
                        single_line_options(),
                    );
                    let open_url = url.clone();
                    let close_row = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            let u = open_url.clone();
                            let c = close_row.clone();
                            PillButton(
                                "Open Link".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-url-auth-open-accepted"),
                                move || {
                                    vm.get().on_open_url(u.clone());
                                    vm.get().on_cancel_url_auth();
                                },
                            );
                            PillButton(
                                "Dismiss".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-url-auth-accepted-close"),
                                move || c.call(),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn RequestedPeerPickerDialog(
    state: Arc<BotExtensionsState>,
    request: RequestedPeerRequest,
    vm: Handle<BotExtensionsViewModel>,
    palette: CrangramPalette,
) {
    let selected = rememberMutableStateOf(Vec::<ChatId>::new);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let on_close = Callback::new(move || vm.get().on_close_requested_peer_picker());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let request = request.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let request = request.clone();
            let close_btn = on_close.clone();
            let max_qty = request.max_quantity;

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 460.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .height_in(280.0, 560.0)
                .padding(16.0)
                .test_tag("bot-peer-picker-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    let btn_title = request.button_text.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                btn_title.clone(),
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("bot-peer-picker-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    let current_sel = selected.get();
                    Text(
                        format!(
                            "{} ({}/{max_qty} selected)",
                            request.filter.summary(),
                            current_sel.len()
                        ),
                        Modifier::empty().test_tag("bot-peer-picker-summary"),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );

                    if let Some(err) = state.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("bot-peer-picker-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    let candidates = state.peer_candidates.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let list = candidates.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    if list.is_empty() {
                                        Text(
                                            "No eligible chats match the bot's criteria.",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    } else {
                                        for cand in &list {
                                            RequestedPeerCandidateRow(
                                                cand.clone(),
                                                selected,
                                                max_qty,
                                                palette,
                                            );
                                        }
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

                    let busy = state.submitting_peers;
                    let chosen = selected.get();
                    let cancel_cb = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            let cancel = cancel_cb.clone();
                            let to_send = chosen.clone();
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-peer-picker-cancel"),
                                move || cancel.call(),
                            );
                            PillButtonEnabled(
                                if busy { "Sharing…" } else { "Share Selected" }.to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !busy && !to_send.is_empty(),
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-peer-picker-submit"),
                                move || vm.get().on_submit_requested_peers(to_send.clone()),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn RequestedPeerCandidateRow(
    cand: RequestedPeerCandidate,
    selected: cranpose::prelude::MutableState<Vec<ChatId>>,
    max_qty: usize,
    palette: CrangramPalette,
) {
    let chat = cand.chat;
    let is_selected = selected.get().contains(&chat);
    let label = match &cand.username {
        Some(uname) => format!("{} (@{uname})", cand.title),
        None => cand.title.clone(),
    };
    let display = if is_selected {
        format!("✓ {label}")
    } else {
        label
    };
    let tag = format!("bot-peer-cand-{}", chat.stable_key());
    PillButton(
        display,
        if is_selected {
            palette.accent_soft
        } else {
            palette.surface
        },
        if is_selected {
            palette.accent_text
        } else {
            palette.text_primary
        },
        Modifier::empty().fill_max_width().test_tag(tag),
        move || {
            let mut next = selected.get();
            if let Some(idx) = next.iter().position(|id| *id == chat) {
                next.remove(idx);
            } else if max_qty == 1 {
                next.clear();
                next.push(chat);
            } else if next.len() < max_qty {
                next.push(chat);
            }
            selected.set(next);
        },
    );
}

#[composable]
fn GameLeaderboardDialog(
    state: Arc<BotExtensionsState>,
    game: ActiveGameSession,
    vm: Handle<BotExtensionsViewModel>,
    palette: CrangramPalette,
) {
    let score_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let local_error = rememberMutableStateOf(|| Option::<String>::None);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let on_close = Callback::new(move || vm.get().on_close_game());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let game = game.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let game = game.clone();
            let close_btn = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 480.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .height_in(320.0, 620.0)
                .padding(16.0)
                .test_tag("bot-game-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    let title = game.title.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                title.clone(),
                                Modifier::empty().test_tag("bot-game-title"),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("bot-game-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if !game.description.is_empty() {
                        Text(
                            game.description.clone(),
                            Modifier::empty(),
                            text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }

                    if let Some(err) = local_error.get().or_else(|| state.error.clone()) {
                        Text(
                            err,
                            Modifier::empty().test_tag("bot-game-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    } else if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("bot-game-status"),
                            text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    let launch_url = game.launch_url.clone();
                    let game_chat = game.chat;
                    let loading = game.loading;
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            if let Some(url) = launch_url.clone() {
                                PillButton(
                                    "Play Game".to_owned(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty().test_tag("bot-game-play"),
                                    move || vm.get().on_open_url(url.clone()),
                                );
                            }
                            PillButton(
                                "Share Score".to_owned(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().test_tag("bot-game-share"),
                                move || vm.get().on_share_game_score(game_chat),
                            );
                            PillButtonEnabled(
                                "Refresh".to_owned(),
                                palette.surface,
                                palette.text_primary,
                                !loading,
                                Modifier::empty().test_tag("bot-game-refresh"),
                                move || vm.get().on_refresh_game_scores(),
                            );
                        },
                    );

                    let scores = game.scores.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let rows = scores.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    if loading && rows.is_empty() {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(20.0, 20.0),
                                            palette.accent,
                                            2.0,
                                        );
                                    } else if rows.is_empty() {
                                        Text(
                                            "No high scores recorded yet.",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    } else {
                                        for row in &rows {
                                            let who = if row.is_self {
                                                format!("#{} {} (You)", row.pos, row.display_name)
                                            } else {
                                                format!("#{} {}", row.pos, row.display_name)
                                            };
                                            let pts = format!("{} pts", row.score);
                                            let tag = format!("bot-game-score-{}", row.pos);
                                            Row(
                                                Modifier::empty()
                                                    .fill_max_width()
                                                    .rounded_corners(10.0)
                                                    .background(if row.is_self {
                                                        palette.accent_soft
                                                    } else {
                                                        palette.surface
                                                    })
                                                    .padding_symmetric(10.0, 6.0)
                                                    .test_tag(tag),
                                                RowSpec::new()
                                                    .horizontal_arrangement(
                                                        LinearArrangement::SpaceBetween,
                                                    )
                                                    .vertical_alignment(
                                                        VerticalAlignment::CenterVertically,
                                                    ),
                                                move || {
                                                    TextWithOptions(
                                                        who.clone(),
                                                        Modifier::empty().weight(1.0),
                                                        text_style(
                                                            13.0,
                                                            FontWeight::SEMI_BOLD,
                                                            palette.text_primary,
                                                        ),
                                                        single_line_options(),
                                                    );
                                                    Text(
                                                        pts.clone(),
                                                        Modifier::empty(),
                                                        text_style(
                                                            13.0,
                                                            FontWeight::BOLD,
                                                            palette.accent_text,
                                                        ),
                                                    );
                                                },
                                            );
                                        }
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

                    GlassHairline(palette, 0.0, 0.0);
                    let submitting = game.submitting_score;
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            StyledTextField(
                                score_field,
                                InputFieldSpec::single_line("New score…"),
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("bot-game-score-input"),
                                palette,
                            );
                            PillButtonEnabled(
                                if submitting {
                                    "Saving…"
                                } else {
                                    "Update Score"
                                }
                                .to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !submitting,
                                Modifier::empty().test_tag("bot-game-submit-score"),
                                move || match score_field.text().trim().parse::<i32>() {
                                    Ok(score) if score >= 0 => {
                                        local_error.set(None);
                                        vm.get().on_submit_game_score(GameScoreUpdate {
                                            score,
                                            edit_message: true,
                                            force: false,
                                        });
                                    }
                                    _ => {
                                        local_error.set(Some(
                                            "Enter a non-negative integer score.".into(),
                                        ));
                                    }
                                },
                            );
                        },
                    );
                },
            );
        });
    });
}

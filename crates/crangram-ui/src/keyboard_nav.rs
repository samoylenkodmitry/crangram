// Full keyboard navigation coordinator: deterministic pane focus order, Ctrl+/ / F1
// shortcut hints overlay, F6 / Alt+Arrow pane switching, and Escape focus restoration (L1038).

use cranpose::{
    MutableState,
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, Key, KeyEvent, KeyEventType, LinearArrangement, Modifier, Row, RowSpec,
        Text, VerticalAlignment, composable,
    },
    text::FontWeight,
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, GlassHairline, PillButton, glass_modal_modifier},
};

// Ordered keyboard focus regions across the root CranGram workspace (L1038).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum KeyboardFocusRegion {
    #[default]
    ChatList,
    SearchBar,
    ActiveChat,
    Composer,
}

impl KeyboardFocusRegion {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::ChatList => "Chat List",
            Self::SearchBar => "Search Bar",
            Self::ActiveChat => "Conversation",
            Self::Composer => "Message Composer",
        }
    }

    pub(crate) const fn next(self) -> Self {
        match self {
            Self::ChatList => Self::SearchBar,
            Self::SearchBar => Self::ActiveChat,
            Self::ActiveChat => Self::Composer,
            Self::Composer => Self::ChatList,
        }
    }

    pub(crate) const fn previous(self) -> Self {
        match self {
            Self::ChatList => Self::Composer,
            Self::SearchBar => Self::ChatList,
            Self::ActiveChat => Self::SearchBar,
            Self::Composer => Self::ActiveChat,
        }
    }
}

// Direction to move keyboard focus between top-level workspace panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusCycleDirection {
    Forward,
    Backward,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyboardNavState {
    pub(crate) active_region: KeyboardFocusRegion,
    pub(crate) restored_region: Option<KeyboardFocusRegion>,
    pub(crate) show_hints: bool,
    pub(crate) focus_indicator_visible: bool,
}

pub(crate) fn is_shortcut_hints_key(event: &KeyEvent) -> bool {
    if event.type_() != KeyEventType::KeyDown {
        return false;
    }
    if event.key() == Key::F1 {
        return true;
    }
    event.key() == Key::Slash
        && (event.is_ctrl_pressed() || event.is_meta_pressed())
        && !event.is_alt_pressed()
}

pub(crate) fn focus_cycle_direction(event: &KeyEvent) -> Option<FocusCycleDirection> {
    if event.type_() != KeyEventType::KeyDown {
        return None;
    }
    if event.key() == Key::F6 {
        return Some(if event.is_shift_pressed() {
            FocusCycleDirection::Backward
        } else {
            FocusCycleDirection::Forward
        });
    }
    if event.is_alt_pressed() && !event.is_ctrl_pressed() && !event.is_meta_pressed() {
        if event.key() == Key::DirectionRight {
            return Some(FocusCycleDirection::Forward);
        }
        if event.key() == Key::DirectionLeft {
            return Some(FocusCycleDirection::Backward);
        }
    }
    None
}

pub(crate) fn cycle_keyboard_focus(
    nav_state: MutableState<KeyboardNavState>,
    direction: FocusCycleDirection,
) -> KeyboardFocusRegion {
    let mut current = nav_state.get_non_reactive();
    current.active_region = match direction {
        FocusCycleDirection::Forward => current.active_region.next(),
        FocusCycleDirection::Backward => current.active_region.previous(),
    };
    current.focus_indicator_visible = true;
    nav_state.set(current);
    current.active_region
}

pub(crate) fn toggle_shortcut_hints(nav_state: MutableState<KeyboardNavState>) {
    let mut current = nav_state.get_non_reactive();
    if current.show_hints {
        current.show_hints = false;
        if let Some(prev) = current.restored_region.take() {
            current.active_region = prev;
        }
    } else {
        current.restored_region = Some(current.active_region);
        current.show_hints = true;
    }
    nav_state.set(current);
}

pub(crate) fn restore_focus_after_dismiss(nav_state: MutableState<KeyboardNavState>) {
    let mut current = nav_state.get_non_reactive();
    current.show_hints = false;
    if let Some(prev) = current.restored_region.take() {
        current.active_region = prev;
    }
    current.focus_indicator_visible = true;
    nav_state.set(current);
}

const KEYBOARD_SHORTCUT_HINTS: &[(&str, &str)] = &[
    ("Ctrl / Cmd + K", "Jump to chat & message search"),
    (
        "F6 / Shift+F6",
        "Move focus across Chat List, Search, Chat, and Composer",
    ),
    ("Alt + Left / Right", "Switch active workspace pane"),
    ("Escape", "Close top modal / panel and restore prior focus"),
    (
        "Ctrl / Cmd + / or F1",
        "Open or close this keyboard shortcuts guide",
    ),
    ("Ctrl / Cmd + B / I / U", "Format selected composer text"),
];

#[composable]
pub(crate) fn KeyboardNavigationSlot(
    nav_state: MutableState<KeyboardNavState>,
    on_cycle_forward: Callback,
    on_restore_focus: Callback,
    palette: CrangramPalette,
) {
    let st = nav_state.get();

    if st.focus_indicator_visible && !st.show_hints {
        Row(
            glass_modal_modifier(Modifier::empty().padding(8.0), 14.0, palette)
                .padding_symmetric(10.0, 5.0)
                .test_tag("keyboard-focus-indicator"),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                Text(
                    format!("Focus: {}", st.active_region.label()),
                    Modifier::empty().test_tag("keyboard-focus-region-label"),
                    text_style(11.0, FontWeight::SEMI_BOLD, palette.accent_text),
                );
                let cycle = on_cycle_forward.clone();
                PillButton(
                    "Next Pane (F6)".to_owned(),
                    palette.surface_elevated,
                    palette.text_primary,
                    Modifier::empty().test_tag("keyboard-focus-next-btn"),
                    move || cycle.call(),
                );
                PillButton(
                    "Shortcuts (F1)".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag("keyboard-hints-open-btn"),
                    move || toggle_shortcut_hints(nav_state),
                );
            },
        );
    }

    if !st.show_hints {
        return;
    }

    let dismiss_cb = Callback::new(move || {
        restore_focus_after_dismiss(nav_state);
        on_restore_focus.call();
    });

    crate::list_actions::ActionDialog(dismiss_cb.clone(), move |place| {
        let close_hdr = dismiss_cb.clone();
        let region_label = st.active_region.label();
        let restored_label = st.restored_region.unwrap_or(st.active_region).label();
        LiquidTheme(palette.liquid_theme(), move || {
            let close_btn = close_hdr.clone();
            let close_footer = close_hdr.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 460.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .padding(16.0)
                .test_tag("keyboard-shortcuts-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let c = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    VectorIcon(IconKind::Menu, palette.accent_text, 16.0);
                                    Text(
                                        "Keyboard Navigation & Shortcuts",
                                        Modifier::empty().test_tag("keyboard-shortcuts-title"),
                                        text_style(15.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                },
                            );
                            let c2 = c.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("keyboard-shortcuts-close"),
                                move || c2.call(),
                            );
                        },
                    );

                    Text(
                        format!(
                            "Active pane: {region_label} · Escape restores focus to {restored_label}"
                        ),
                        Modifier::empty().test_tag("keyboard-shortcuts-focus-summary"),
                        text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                    );

                    GlassHairline(palette, 2.0, 2.0);

                    for (keys, desc) in KEYBOARD_SHORTCUT_HINTS {
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    *keys,
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::BOLD, palette.accent_text),
                                );
                                Text(
                                    *desc,
                                    Modifier::empty()
                                        .weight(1.0)
                                        .padding_each(12.0, 0.0, 0.0, 0.0),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_primary),
                                );
                            },
                        );
                    }

                    let c3 = close_footer.clone();
                    PillButton(
                        format!("Close & Restore Focus ({restored_label})"),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("keyboard-shortcuts-restore-btn"),
                        move || c3.call(),
                    );
                },
            );
        });
    });
}

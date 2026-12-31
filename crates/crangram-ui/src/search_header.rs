// The header of the chat list. Its round search button opens into the search field.

use crangram_client::model::ConnectionStatus;
use cranpose::{
    MutableState, State,
    liquid::LiquidMotion,
    prelude::{
        Alignment, BackHandler, Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope, Color,
        Constraints, GraphicsLayer, Key, KeyEventType, LaunchedEffect, LayoutModifierMeasureResult,
        Modifier, Row, RowSpec, Size, Spacer, TextFieldBuffer, TextWithOptions, VerticalAlignment,
        composable, derivedStateOf, local_focus_manager, mutableStateOf,
    },
    text::FontWeight,
};
use cranpose_animation::animateFloatAsState;
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton, VectorIconButtonWithModifier},
    presentation::{DialogListViewModel, SearchStep},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, ConnectionDot, FocusRef, SearchInput, StyledSearchField, single_line_options,
    },
};

/// The height of the header without the inset of the screen.
pub(crate) const HEADER_HEIGHT: f32 = HEIGHT + 2.0 * AROUND;

const HEIGHT: f32 = 44.0;
const AROUND: f32 = 5.0;
const BUTTON: f32 = 42.0;
const EDGE: f32 = 8.0;
// The search button stands after the menu button.
const SEARCH_AT: f32 = EDGE + HEIGHT;
const GAP: f32 = 4.0;
// The narrow header gives up the lock first.
const ROOM_FOR_LOCK: f32 = 330.0;

/// The search of the chat list: its text, its focus and whether its field is open.
#[derive(Clone)]
pub(crate) struct SearchField {
    pub(crate) input: SearchInput,
    pub(crate) focus: FocusRef,
    pub(crate) open: MutableState<bool>,
    /// The field takes the focus as soon as it is on screen.
    pub(crate) wants_focus: MutableState<bool>,
}

impl PartialEq for SearchField {
    fn eq(&self, other: &Self) -> bool {
        self.focus == other.focus && self.open == other.open
    }
}

impl SearchField {
    /// A field that holds `query`. It is open when there is one.
    pub(crate) fn new(query: &str) -> Self {
        Self {
            input: SearchInput::new(query),
            focus: FocusRef::new(),
            open: mutableStateOf(!query.is_empty()),
            wants_focus: mutableStateOf(false),
        }
    }

    /// Opens the field and gives it the focus.
    pub(crate) fn start(&self) {
        self.open.set(true);
        self.wants_focus.set(true);
    }

    pub(crate) fn clear(&self, vm: Handle<DialogListViewModel>) {
        self.input.field.edit(TextFieldBuffer::clear);
        vm.get().on_query_changed(String::new());
    }

    /// Clears the search and folds the field into its button.
    pub(crate) fn close(&self, vm: Handle<DialogListViewModel>) {
        self.input.cancel();
        self.clear(vm);
        vm.get()
            .on_filters(crangram_client::GlobalFilters::default());
        self.open.set(false);
        self.wants_focus.set(false);
    }
}

#[composable]
pub(crate) fn DialogListHeader(
    connection: ConnectionStatus,
    search: SearchField,
    can_submit: bool,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let open = search.open.get();
    let shown = animateFloatAsState(
        if open { 1.0 } else { 0.0 },
        LiquidMotion::snappy(),
        "search opens",
    );
    let has_field = derivedStateOf(move || shown.get() > 0.01).get();
    let has_header = derivedStateOf(move || shown.get() < 0.99).get();
    let on_back = search.clone();
    BackHandler(open, move || on_back.close(vm));
    BoxWithConstraints(
        Modifier::empty()
            .fill_max_width()
            .height(HEADER_HEIGHT)
            .padding_symmetric(0.0, AROUND),
        move |scope| {
            let width = scope.max_width().0;
            if has_header {
                let connection = connection.clone();
                let search = search.clone();
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .graphics_layer(move || GraphicsLayer {
                            alpha: (1.0 - 1.6 * shown.get()).clamp(0.0, 1.0),
                            ..Default::default()
                        }),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        DialogListTitle(width, connection.clone(), palette);
                        HeaderButtons(
                            search.clone(),
                            width >= ROOM_FOR_LOCK,
                            has_field,
                            palette,
                            vm,
                        );
                    },
                );
            }
            if has_field || open {
                let search = search.clone();
                Box(
                    Modifier::empty().fill_max_size(),
                    BoxSpec::new(),
                    move || {
                        OpenSearch(search.clone(), shown, can_submit, palette, vm);
                    },
                );
            }
        },
    );
}

#[composable]
fn HeaderButtons(
    search: SearchField,
    has_lock: bool,
    has_field: bool,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(EDGE, 0.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let round = |fill: Color| IconButtonSpec::round(fill, palette.text_primary, BUTTON);
            VectorIconButtonWithModifier(
                IconKind::Menu,
                round(palette.surface),
                Modifier::empty().test_tag("open-settings-btn"),
                move || vm.get().on_open_settings(),
            );
            if has_field {
                // The field that opens or closes stands for the button.
                Spacer(Modifier::empty().size_points(HEIGHT, HEIGHT));
            } else {
                let search = search.clone();
                VectorIconButtonWithModifier(
                    IconKind::Search,
                    round(palette.surface),
                    Modifier::empty().test_tag("open-search-btn"),
                    move || search.start(),
                );
            }
            Spacer(Modifier::empty().weight(1.0));
            if has_lock {
                if let Some(lock) = crate::device_lock::local_lock().current()
                    && lock.get().state().collectAsState().get() == crangram_client::LockState::Open
                {
                    VectorIconButtonWithModifier(
                        IconKind::LockApp,
                        round(palette.surface),
                        Modifier::empty().test_tag("lock-app-btn"),
                        move || lock.get().on_lock_now(),
                    );
                } else {
                    VectorIconButton(
                        IconKind::Lock,
                        IconButtonSpec::round(Color::TRANSPARENT, palette.text_primary, 30.0),
                        move || vm.get().on_open_new_chat(true),
                    );
                }
            }
            VectorIconButtonWithModifier(
                IconKind::Compose,
                round(palette.accent_soft),
                Modifier::empty().test_tag("open-new-chat-btn"),
                move || vm.get().on_open_new_chat(false),
            );
        },
    );
}

// The field grows out of the round button to the width of the header. The button that closes it
// comes in beside it.
#[composable]
fn OpenSearch(
    search: SearchField,
    shown: State<f32>,
    can_submit: bool,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let wants_focus = search.wants_focus;
    let focus = search.focus.clone();
    LaunchedEffect(wants_focus.get(), async move |_| {
        if wants_focus.get_non_reactive() {
            focus.request_focus();
            wants_focus.set(false);
        }
    });
    let on_clear = search.clone();
    let on_close = search.clone();
    let focus_manager = local_focus_manager().current();
    Box(
        Modifier::empty().layout(move |_, field, constraints| {
            let shown = shown.get().clamp(0.0, 1.0);
            let left = SEARCH_AT + (EDGE - SEARCH_AT) * shown;
            let whole = constraints.max_width - 2.0 * EDGE - HEIGHT - GAP;
            let width = HEIGHT + (whole - HEIGHT) * shown;
            field.measure(Constraints::tight(width.max(HEIGHT), HEIGHT));
            LayoutModifierMeasureResult::new(Size::new(width, HEIGHT), left, 0.0)
        }),
        BoxSpec::new(),
        move || {
            let on_clear = on_clear.clone();
            StyledSearchField(
                search.input,
                "Search chats".to_string(),
                Some(search.focus.clone()),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("dialog-search-input")
                    .on_preview_key_event(move |event| {
                        if !can_submit
                            || event.type_() != KeyEventType::KeyDown
                            || event.is_ctrl_pressed()
                            || event.is_alt_pressed()
                            || event.is_meta_pressed()
                            || event.is_shift_pressed()
                        {
                            return false;
                        }
                        let step = match event.key() {
                            Key::DirectionDown => SearchStep::Next,
                            Key::DirectionUp => SearchStep::Previous,
                            _ => return false,
                        };
                        search
                            .input
                            .field
                            .with_text(|text| vm.get().on_move_search(text, step))
                    }),
                palette,
                Some(Callback::new(move || on_clear.clear(vm))),
                can_submit.then(|| {
                    Callback::new(move || {
                        search
                            .input
                            .field
                            .with_text(|text| vm.get().on_submit_search(text));
                    })
                }),
            );
        },
    );
    Box(
        Modifier::empty()
            .align(Alignment::CENTER_END)
            .padding_each(0.0, 0.0, EDGE, 0.0)
            .graphics_layer(move || {
                let shown = shown.get();
                GraphicsLayer {
                    alpha: (2.0 * shown - 1.0).clamp(0.0, 1.0),
                    scale_x: 0.6 + 0.4 * shown,
                    scale_y: 0.6 + 0.4 * shown,
                    ..Default::default()
                }
            }),
        BoxSpec::new(),
        move || {
            let search = on_close.clone();
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON),
                Modifier::empty().test_tag("close-search-btn"),
                move || {
                    let _ = focus_manager.clear_focus();
                    search.close(vm);
                },
            );
        },
    );
}

// The title stays centered between the widest pair of touch targets.
#[composable]
fn DialogListTitle(width: f32, connection: ConnectionStatus, palette: CrangramPalette) {
    const TITLE: &str = "CranGram";
    const TITLE_SIZE: f32 = 21.0;
    const DOT_ROOM: f32 = 14.0;
    let hit = IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON).hit_size;
    let dot = if connection == ConnectionStatus::Connected {
        0.0
    } else {
        DOT_ROOM
    };
    let room = width - 2.0 * (EDGE + 2.0 * hit + GAP + dot);
    if room < hit {
        return;
    }
    let natural = cranpose::text::measure_text(
        &cranpose::text::AnnotatedString::from(TITLE),
        &text_style(TITLE_SIZE, FontWeight::BOLD, palette.text_primary),
    )
    .width
    .ceil();
    let size = TITLE_SIZE * (room / natural.max(room));
    Row(
        Modifier::empty(),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Spacer(Modifier::empty().width(dot));
            TextWithOptions(
                TITLE,
                Modifier::empty()
                    .width_in(0.0, room)
                    .test_tag("dialog-list-title"),
                text_style(size, FontWeight::BOLD, palette.text_primary),
                single_line_options(),
            );
            let connection = connection.clone();
            Box(
                Modifier::empty().width(dot),
                BoxSpec::new().content_alignment(Alignment::CENTER_END),
                move || {
                    if connection != ConnectionStatus::Connected {
                        ConnectionDot(connection.clone(), palette);
                    }
                },
            );
        },
    );
}

// The header of the chat list. Its round search button opens into the search field.

use crangram_client::model::ConnectionStatus;
use cranpose::{
    MutableState, State,
    liquid::LiquidMotion,
    prelude::{
        Alignment, BackHandler, Box, BoxSpec, Constraints, GraphicsLayer, Key, KeyEventType,
        LaunchedEffect, LayoutModifierMeasureResult, Modifier, Row, RowSpec, Size, Spacer,
        TextFieldBuffer, VerticalAlignment, composable, derivedStateOf, local_focus_manager,
        mutableStateOf,
    },
};
use cranpose_animation::animateFloatAsState;
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::{DialogListViewModel, SearchStep},
    theme::CrangramPalette,
    widgets::{Callback, ConnectionDot, FocusRef, SearchInput, StyledSearchField},
};

/// The height of the header without the inset of the screen.
pub(crate) const HEADER_HEIGHT: f32 = HEIGHT + 2.0 * AROUND;

const HEIGHT: f32 = 44.0;
const AROUND: f32 = 5.0;
const BUTTON: f32 = 42.0;
const EDGE: f32 = 8.0;
/// The room of one button at either end of the header.
pub(crate) const BESIDE_BUTTON: f32 = EDGE + HEIGHT + 2.0;
const GAP: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchFocus {
    Field,
    Button,
}

/// The search of the chat list and the control that should receive focus.
#[derive(Clone)]
pub(crate) struct SearchField {
    pub(crate) input: SearchInput,
    pub(crate) focus: FocusRef,
    pub(crate) open: MutableState<bool>,
    button: FocusRef,
    pending_focus: MutableState<Option<SearchFocus>>,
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
            button: FocusRef::new(),
            pending_focus: mutableStateOf(None),
        }
    }

    /// Opens the field and gives it the focus.
    pub(crate) fn start(&self) {
        self.open.set(true);
        self.pending_focus.set(Some(SearchFocus::Field));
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
        self.pending_focus.set(Some(SearchFocus::Button));
    }
}

// Request focus only once the destination exists. Reduced motion can skip the
// intermediate animation frames entirely.
#[composable]
fn FocusSearchControl(search: &SearchField, target: SearchFocus) {
    let pending = search.pending_focus;
    let focus = match target {
        SearchFocus::Field => search.focus.clone(),
        SearchFocus::Button => search.button.clone(),
    };
    LaunchedEffect(pending.get() == Some(target), async move |_| {
        if pending.get_non_reactive() == Some(target) {
            focus.request_focus();
            pending.set(None);
        }
    });
}

/// The header holds the menu, `tabs` and the search.
#[composable]
pub(crate) fn DialogListHeader(
    connection: ConnectionStatus,
    search: SearchField,
    can_submit: bool,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
    menu: Callback,
    tabs: impl Fn() + 'static,
) {
    let tabs = Callback::new(tabs);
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
    Box(
        Modifier::empty()
            .fill_max_width()
            .height(HEADER_HEIGHT)
            .padding_symmetric(0.0, AROUND),
        BoxSpec::new(),
        move || {
            if has_header {
                let connection = connection.clone();
                let search = search.clone();
                let (tabs, menu) = (tabs.clone(), menu.clone());
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .graphics_layer(move || GraphicsLayer {
                            alpha: (1.0 - 1.6 * shown.get()).clamp(0.0, 1.0),
                            ..Default::default()
                        }),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        HeaderButtons(
                            connection.clone(),
                            search.clone(),
                            has_field,
                            palette,
                            menu.clone(),
                            tabs.clone(),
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
    connection: ConnectionStatus,
    search: SearchField,
    has_field: bool,
    palette: CrangramPalette,
    menu: Callback,
    tabs: Callback,
) {
    // The names pass under the two buttons, whose glass bends them.
    tabs.call();
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(EDGE, 0.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let round = IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON);
            let (connection, menu) = (connection.clone(), menu.clone());
            Box(Modifier::empty(), BoxSpec::new(), move || {
                let menu = menu.clone();
                VectorIconButtonWithModifier(
                    IconKind::Menu,
                    round,
                    Modifier::empty().test_tag("open-menu-btn"),
                    move || menu.call(),
                );
                if connection != ConnectionStatus::Connected {
                    let connection = connection.clone();
                    Box(
                        Modifier::empty()
                            .align(Alignment::TOP_END)
                            .padding_each(0.0, 4.0, 4.0, 0.0)
                            .test_tag("connection-dot"),
                        BoxSpec::new(),
                        move || ConnectionDot(connection.clone(), palette),
                    );
                }
            });
            Spacer(Modifier::empty().weight(1.0));
            if has_field {
                // The field that opens or closes stands for the button.
                Spacer(Modifier::empty().size_points(HEIGHT, HEIGHT));
            } else {
                let search = search.clone();
                FocusSearchControl(&search, SearchFocus::Button);
                VectorIconButtonWithModifier(
                    IconKind::Search,
                    round,
                    Modifier::empty()
                        .focus_requester(search.button.as_requester())
                        .content_description("Search chats")
                        .test_tag("open-search-btn"),
                    move || search.start(),
                );
            }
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
    let open = search.open.get();
    if open {
        FocusSearchControl(&search, SearchFocus::Field);
    }
    let on_clear = search.clone();
    let on_close = search.clone();
    let focus_manager = local_focus_manager().current();
    Box(
        Modifier::empty().layout(move |_, field, constraints| {
            let shown = shown.get().clamp(0.0, 1.0);
            let button_at = constraints.max_width - EDGE - HEIGHT;
            let left = button_at + (EDGE - button_at) * shown;
            let whole = constraints.max_width - 2.0 * EDGE - HEIGHT - GAP;
            let width = HEIGHT + (whole - HEIGHT) * shown;
            field.measure(Constraints::tight(width.max(HEIGHT), HEIGHT));
            LayoutModifierMeasureResult::new(Size::new(width, HEIGHT), left, 0.0)
        }),
        BoxSpec::new(),
        move || {
            if !open {
                // Retire the IME and microphone as soon as the user closes
                // search. Only the glass and magnifier finish the animation.
                Box(
                    crate::glass::field(Modifier::empty().fill_max_size(), palette.surface)
                        .padding_symmetric(12.0, 0.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER_START),
                    move || VectorIcon(IconKind::Search, palette.text_muted, 15.0),
                );
                return;
            }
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
            if !open {
                return;
            }
            let search = on_close.clone();
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON),
                Modifier::empty()
                    .content_description("Close chat search")
                    .test_tag("close-search-btn"),
                move || {
                    let _ = focus_manager.clear_focus();
                    search.close(vm);
                },
            );
        },
    );
}

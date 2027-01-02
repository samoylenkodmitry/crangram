// The sign-in form for a phone number: the country, the number and the other ways to sign in.

use crangram_mtproto::Environment;
use cranpose::{prelude::*, text::FontWeight};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    country_picker::CountryPicker,
    data::Country,
    icons::{IconKind, VectorIcon},
    large_button::{LargeButton, LargeButtonSpec},
    motion::rememberPresence,
    passkey_panel::PasskeyPanel,
    presentation::{AuthViewModel, PhoneNumber},
    theme::{CrangramPalette, centered_text_style, text_style},
    widgets::{Callback, GlassHairline, GlassVerticalDivider, PillButton, single_line_options},
};

// The rows and the smaller buttons stand in from the main button.
const INSET: f32 = 20.0;
const ROW_HEIGHT: f32 = 58.0;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PhoneFormState {
    pub(crate) env: Environment,
    pub(crate) busy: bool,
    pub(crate) waiting: bool,
}

#[composable]
pub(crate) fn PhoneForm(
    state: PhoneFormState,
    field: TextFieldState,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let PhoneFormState { env, busy, waiting } = state;
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let picking = rememberMutableStateOf(|| false);
    let country = vm.get().country().collectAsStateWithLifecycle().get();
    let passkeys = vm.get().passkeys().collectAsStateWithLifecycle().get();
    let submit = Callback::new(move || {
        if busy {
            return;
        }
        let chosen = vm.get().country().value();
        let number = field.with_text(|typed| PhoneNumber { chosen, typed }.whole());
        let Some(number) = number else {
            error_msg.set(Some(
                "Enter your full phone number with the country code.".to_string(),
            ));
            return;
        };
        error_msg.set(None);
        vm.get().on_submit_phone(number);
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Text(
                "Sign in with your phone number",
                Modifier::empty().padding_each(0.0, 0.0, 0.0, 14.0),
                centered_text_style(18.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let shown = field.with_text(|typed| {
                PhoneNumber {
                    chosen: country,
                    typed,
                }
                .country()
            });
            CountryRow(shown, palette, move || picking.set(true));
            GlassHairline(palette, INSET, INSET);
            let code = field.with_text(|typed| {
                PhoneNumber {
                    chosen: country,
                    typed,
                }
                .code()
            });
            NumberRow(code, field, submit.clone(), palette);
            if env == Environment::Test {
                Note(
                    "Telegram test servers use separate accounts.".into(),
                    palette.text_muted,
                );
            }
            if let Some(message) = error_msg.get() {
                crate::auth_view::FieldError(message, palette);
            }
            if busy {
                let progress = if waiting {
                    "Waiting for a connection…"
                } else {
                    "Signing in…"
                };
                Note(progress.into(), palette.text_secondary);
            }
            Gap(8.0);
            let send = submit.clone();
            LargeButton(
                LargeButtonSpec::main("Send code", IconKind::ArrowRight),
                !busy,
                palette,
                Modifier::empty(),
                move || send.call(),
            );
            OtherWay(palette);
            LargeButton(
                LargeButtonSpec::with_icon("Sign in with QR code", IconKind::QrCode),
                !busy,
                palette,
                Modifier::empty().padding_symmetric(INSET, 0.0),
                move || vm.get().on_start_qr(),
            );
            Gap(10.0);
            match passkeys.pending_login.clone() {
                Some(challenge) => PasskeyPanel(challenge, busy, error_msg, palette, vm),
                None => LargeButton(
                    LargeButtonSpec::with_icon("Use a passkey", IconKind::Passkey),
                    !busy,
                    palette,
                    Modifier::empty()
                        .padding_symmetric(INSET, 0.0)
                        .test_tag("auth-passkey-login"),
                    move || {
                        error_msg.set(None);
                        vm.get().on_init_passkey_login();
                    },
                ),
            }
            Gap(10.0);
            if waiting {
                PillButton(
                    "Cancel".to_string(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().fill_max_width(),
                    move || vm.get().on_back(),
                );
            } else {
                AdvancedSettings(!busy, palette, move || vm.get().on_reconfigure_api());
            }
        },
    );
    if picking.get() {
        CountryPicker(
            palette,
            move |country: &'static Country| {
                let national = field.with_text(|typed| {
                    PhoneNumber {
                        chosen: None,
                        typed,
                    }
                    .within()
                });
                if let Some(national) = national {
                    field.set_text(national);
                }
                vm.get().on_choose_country(country);
                picking.set(false);
            },
            move || picking.set(false),
        );
    }
}

#[composable]
fn Gap(height: f32) {
    Spacer(Modifier::empty().height(height));
}

#[composable]
fn Note(message: String, colour: Color) {
    Text(
        message,
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(INSET, 3.0),
        text_style(13.0, FontWeight::MEDIUM, colour),
    );
}

#[composable]
fn CountryRow(
    country: Option<&'static Country>,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .height(ROW_HEIGHT)
            .clickable(move |_: Point| on_click())
            .padding_symmetric(INSET, 0.0)
            .test_tag("sign-in-country"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(14.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if let Some(country) = country {
                Text(
                    country.flag(),
                    Modifier::empty().hide_from_accessibility(),
                    text_style(42.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            TextWithOptions(
                country.map_or("Choose your country", |country| country.name),
                Modifier::empty().weight(1.0),
                text_style(19.0, FontWeight::SEMI_BOLD, palette.text_primary),
                single_line_options(),
            );
            VectorIcon(IconKind::ChevronRight, palette.text_primary, 24.0);
        },
    );
}

// The code of the country, a line and the number. The line under the row lights up with the focus.
#[composable]
fn NumberRow(
    code: Option<&'static str>,
    field: TextFieldState,
    submit: Callback,
    palette: CrangramPalette,
) {
    let focused = rememberMutableStateOf(|| false);
    let presence = rememberPresence(focused.get());
    let accent = palette.accent_text;
    Row(
        Modifier::empty()
            .fill_max_width()
            .height(ROW_HEIGHT)
            .draw_behind(move |scope| {
                let shown = presence.get();
                let Size { width, height } = scope.size();
                let long = (width - 2.0 * INSET) * shown;
                scope.draw_rect_at(
                    Rect {
                        x: (width - long) * 0.5,
                        y: height - 1.5,
                        width: long,
                        height: 1.5,
                    },
                    Brush::solid(accent.with_alpha(shown)),
                );
            })
            .padding_symmetric(INSET, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(24.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if let Some(code) = code {
                Text(
                    format!("+{code}"),
                    Modifier::empty().width_in(54.0, f32::INFINITY),
                    centered_text_style(19.0, FontWeight::SEMI_BOLD, palette.text_primary),
                );
                GlassVerticalDivider(palette, 28.0);
            }
            NumberField(field, focused, submit.clone(), palette);
        },
    );
}

#[composable]
fn NumberField(
    field: TextFieldState,
    focused: MutableState<bool>,
    submit: Callback,
    palette: CrangramPalette,
) {
    let options = BasicTextFieldOptions {
        text_style: text_style(19.0, FontWeight::SEMI_BOLD, palette.text_primary),
        cursor_color: palette.accent_text,
        line_limits: TextFieldLineLimits::SingleLine,
        keyboard_options: KeyboardOptions {
            keyboard_type: KeyboardType::Phone,
            ime_action: ImeAction::Send,
            auto_correct: false,
            ..KeyboardOptions::default()
        },
        on_keyboard_action: Some(KeyboardActionHandler::new(move |_| submit.call())),
        ..BasicTextFieldOptions::default()
    };
    BasicTextFieldDecorated(
        field,
        Modifier::empty()
            .weight(1.0)
            .height(ROW_HEIGHT)
            .on_focus_changed(move |state| focused.set(state.has_focus()))
            .test_tag("sign-in-phone"),
        options,
        move |scope| {
            Box(
                Modifier::empty().fill_max_width().height(ROW_HEIGHT),
                BoxSpec::new().content_alignment(Alignment::CENTER_START),
                move || {
                    if field.with_text(str::is_empty) {
                        TextWithOptions(
                            "Phone number",
                            Modifier::empty(),
                            text_style(19.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                            single_line_options(),
                        );
                    }
                    scope.inner_text_field();
                },
            );
        },
    );
}

#[composable]
fn OtherWay(palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width().height(44.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(22.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let line = move || {
                Box(
                    Modifier::empty()
                        .weight(1.0)
                        .height(0.65)
                        .background(palette.divider),
                    BoxSpec::new(),
                    || {},
                );
            };
            line();
            Text(
                "or",
                Modifier::empty(),
                text_style(18.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            line();
        },
    );
}

#[composable]
fn AdvancedSettings(enabled: bool, palette: CrangramPalette, on_click: impl Fn() + 'static) {
    let ink = if enabled {
        palette.text_secondary
    } else {
        palette.text_muted.with_alpha(0.6)
    };
    let mut row = Modifier::empty().semantics(move |config| {
        config.role = Some(SemanticsWidgetRole::Button);
        config.enabled = enabled;
    });
    if enabled {
        row = row.clickable(move |_: Point| on_click());
    }
    Row(
        row.height(48.0).padding_symmetric(16.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(14.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Gear, ink, 26.0);
            Text(
                "Advanced settings",
                Modifier::empty(),
                text_style(17.0, FontWeight::SEMI_BOLD, ink),
            );
        },
    );
}

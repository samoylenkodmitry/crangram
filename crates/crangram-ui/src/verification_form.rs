//! A single challenge renders Telegram's current prompt and optional next method.
use crangram_client::{AuthStage, CodeDelivery, ConnectionStatus, ResendMethod, ResendOption};
use cranpose::{
    prelude::{
        ImeAction, KeyboardOptions, KeyboardType, Modifier, Text, TextFieldState, composable,
        local_uri_handler, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    auth_view::rememberCountdown,
    presentation::{AuthViewModel, AuthViewState},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField},
};

fn instructions(method: &CodeDelivery, phone: &str) -> String {
    match method{
        CodeDelivery::App(n)=>format!("Check Telegram on another device for the {n}-digit code for {phone}."),
        CodeDelivery::Sms(n)=>format!("Enter the {n}-digit SMS code sent to {phone}."),
        CodeDelivery::Call(n)=>format!("Enter the {n}-digit code from the call to {phone}."),
        CodeDelivery::FlashCall(pattern)=>format!("Enter the phone number of the incoming call matching {pattern}."),
        CodeDelivery::MissedCall(prefix,n)=>format!("Enter the last {n} digits of the missed call from {prefix}…"),
        CodeDelivery::Email(pattern,n)|CodeDelivery::ConfirmEmail(pattern,n)=>format!("Enter the {n}-digit code sent to {pattern}."),
        CodeDelivery::SetUpEmail=>"Choose an email address for Telegram login codes.".into(),
        CodeDelivery::Fragment(_,n)=>format!("Open Fragment to find your {n}-digit login code."),
        CodeDelivery::Firebase=>"This device cannot verify the SMS request. Use another offered method or sign in with a QR code.".into(),
        CodeDelivery::Word(start)|CodeDelivery::Phrase(start)=>{
            let kind=if matches!(method,CodeDelivery::Word(_)){"word"}else{"phrase"};
            let mut text=format!("Enter the {kind} from the SMS sent to {phone}.");
            if let Some(prefix)=start.as_ref().filter(|s|!s.is_empty()){
                text.push_str(" It starts with “");
                text.push_str(prefix);
                text.push_str("”.");
            }
            text
        }
    }
}

#[composable]
pub(crate) fn CodeForm(state: AuthViewState, palette: CrangramPalette, vm: Handle<AuthViewModel>) {
    let AuthStage::EnterCode {
        ref phone,
        ref delivery,
        resend,
        ..
    } = state.auth
    else {
        return;
    };
    let online = state.connection == ConnectionStatus::Connected;
    let provider_status = rememberMutableStateOf(|| None::<String>);
    let provider_error = rememberMutableStateOf(|| None::<String>);
    Text(
        instructions(delivery, phone),
        Modifier::empty().test_tag("verification-instructions"),
        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
    );
    if let CodeDelivery::Fragment(url, _) = delivery
        && url.starts_with("https://fragment.com/")
    {
        let uri = local_uri_handler().current();
        let link = url.clone();
        PillButton(
            "Open Fragment".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty()
                .fill_max_width()
                .test_tag("verification-open-provider"),
            move || match uri.open_uri(&link) {
                Ok(()) => {
                    provider_error.set(None);
                    provider_status.set(Some(
                        "Opened Fragment in your browser — enter the code below, switch method, or cancel."
                            .into(),
                    ));
                }
                Err(err) => {
                    provider_status.set(None);
                    provider_error.set(Some(format!("Could not open Fragment: {err}")));
                }
            },
        );
    }
    if let Some(status) = provider_status.get() {
        Text(
            status,
            Modifier::empty().test_tag("verification-provider-status"),
            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
        );
    }
    if let Some(err) = provider_error.get() {
        Text(
            err,
            Modifier::empty().test_tag("verification-provider-error"),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    if !matches!(delivery, CodeDelivery::Firebase) {
        let needs_connection = matches!(
            delivery,
            CodeDelivery::SetUpEmail | CodeDelivery::ConfirmEmail(..)
        );
        VerificationField(
            delivery.clone(),
            !state.auth_busy && (online || !needs_connection),
            palette,
            vm,
        );
    }
    if matches!(delivery, CodeDelivery::ConfirmEmail(..)) {
        PillButtonEnabled(
            "Change email".into(),
            palette.surface,
            palette.accent_text,
            !state.auth_busy,
            Modifier::empty().fill_max_width().test_tag("change-email"),
            move || vm.get().on_change_email(),
        );
    }
    if let Some(option) = resend {
        NextMethod(option, online, state.auth_busy, palette, vm);
    }
    if matches!(
        delivery,
        CodeDelivery::Fragment(..) | CodeDelivery::Firebase
    ) {
        PillButtonEnabled(
            "Sign in with QR code".into(),
            palette.surface_elevated,
            palette.accent_text,
            !state.auth_busy,
            Modifier::empty()
                .fill_max_width()
                .test_tag("verification-qr-fallback"),
            move || vm.get().on_start_qr(),
        );
    }
    PillButtonEnabled(
        "Back to phone".into(),
        palette.surface,
        palette.text_secondary,
        state.can_go_back(),
        Modifier::empty()
            .fill_max_width()
            .test_tag("verification-back"),
        move || vm.get().on_back(),
    );
}

#[composable]
fn VerificationField(
    delivery: CodeDelivery,
    enabled: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    let error = rememberMutableStateOf(|| None::<String>);
    let (label, keyboard_type) = match delivery {
        CodeDelivery::Word(_) => ("SMS word", KeyboardType::Text),
        CodeDelivery::Phrase(_) => ("SMS phrase", KeyboardType::Text),
        CodeDelivery::SetUpEmail => ("Email address", KeyboardType::Email),
        CodeDelivery::FlashCall(_) => ("Caller number", KeyboardType::Phone),
        _ => ("Verification code", KeyboardType::Number),
    };
    let send_email = matches!(delivery, CodeDelivery::SetUpEmail);
    let submit = Callback::new(move || {
        if !enabled {
            return;
        }
        let value = field.text();
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        let code = if matches!(keyboard_type, KeyboardType::Number | KeyboardType::Phone) {
            let digits: String = value
                .chars()
                .filter(|c| !matches!(c, ' ' | '-' | '(' | ')'))
                .collect();
            let digits = digits.strip_prefix('+').unwrap_or(&digits);
            if digits.is_empty() || !digits.bytes().all(|d| d.is_ascii_digit()) {
                error.set(Some("Enter digits only.".into()));
                return;
            }
            digits.to_owned()
        } else {
            value.to_owned()
        };
        error.set(None);
        vm.get().on_submit_code(code);
    });
    StyledTextField(
        field,
        InputFieldSpec::single_line(label)
            .with_keyboard(KeyboardOptions {
                keyboard_type,
                ime_action: ImeAction::Done,
                auto_correct: false,
                ..KeyboardOptions::default()
            })
            .with_submit(submit.clone()),
        Modifier::empty()
            .fill_max_width()
            .test_tag("verification-input"),
        palette,
    );
    if let Some(err) = error.get() {
        Text(
            err,
            Modifier::empty(),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    }
    PillButtonEnabled(
        if send_email {
            "Send email code"
        } else {
            "Verify"
        }
        .into(),
        palette.accent,
        palette.text_on_accent,
        enabled && !field.text().trim().is_empty(),
        Modifier::empty()
            .fill_max_width()
            .test_tag("verification-submit"),
        move || submit.call(),
    );
}

#[composable]
fn NextMethod(
    option: ResendOption,
    online: bool,
    busy: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let seconds = rememberCountdown(option.available_at_ms, || {});
    let action = match option.method {
        ResendMethod::Sms => "Send SMS",
        ResendMethod::Call => "Call me",
        ResendMethod::MissedCall => "Request missed call",
        ResendMethod::FlashCall => "Request flash call",
        ResendMethod::Fragment => "Send via Fragment",
    };
    PillButtonEnabled(
        if seconds == 0 {
            action.to_owned()
        } else {
            format!("{action} in {seconds}s")
        },
        palette.surface,
        palette.accent_text,
        online && !busy && seconds == 0,
        Modifier::empty()
            .fill_max_width()
            .test_tag("verification-resend"),
        move || vm.get().on_resend_code(),
    );
}

//! Onboarding after Telegram has verified a new phone number.
use std::sync::Arc;

use crangram_client::{JoinNotification, RegistrationTerms, TextStyleKind};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Column, ColumnSpec, ImeAction, LinearArrangement, LinkAnnotation, LinkedText, Modifier,
        ScrollState, Text, TextFieldState, composable, local_uri_handler, remember,
        rememberMutableStateOf,
    },
    text::{AnnotatedString, FontWeight},
};
use cranpose_coroflow::{Handle, ViewModelStoreOwner};

use crate::{
    presentation::AuthViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CheckOption as Choice, FocusRef, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn RegistrationForm(
    terms: Option<Arc<RegistrationTerms>>,
    busy: bool,
    connected: bool,
    palette: CrangramPalette,
    vm: Handle<AuthViewModel>,
) {
    let first = remember(|| TextFieldState::new("")).with(|s| *s);
    let last = remember(|| TextFieldState::new("")).with(|s| *s);
    let notify = rememberMutableStateOf(|| false);
    let accepted = rememberMutableStateOf(|| false);
    let reviewing = rememberMutableStateOf(|| terms.as_ref().is_some_and(|t| t.popup));
    let first_focus = remember(FocusRef::new).with(Clone::clone);
    let last_focus = remember(FocusRef::new).with(Clone::clone);
    let review_focus = remember(FocusRef::new).with(Clone::clone);
    let create_focus = remember(FocusRef::new).with(Clone::clone);
    let needs_terms = terms.is_some() && !accepted.get();
    let missing_name = rememberMutableStateOf(|| false);
    let can_register =
        !busy && connected && first.with_text(|text| !text.trim().is_empty()) && !needs_terms;
    let advance = |destination: FocusRef| {
        let required = first_focus.clone();
        Callback::new(move || {
            if busy || reviewing.get() {
                return;
            }
            let empty = first.with_text(|text| text.trim().is_empty());
            missing_name.set(empty);
            if empty {
                required.request_focus();
            } else {
                destination.request_focus();
            }
        })
    };
    Text(
        "Create your account",
        Modifier::empty(),
        text_style(19.0, FontWeight::BOLD, palette.text_primary),
    );
    StyledTextField(
        first,
        InputFieldSpec::single_line("First name")
            .with_focus(first_focus.clone())
            .with_ime_action(ImeAction::Next)
            .with_submit(advance(last_focus.clone())),
        Modifier::empty()
            .fill_max_width()
            .content_description("First name, required")
            .test_tag("registration-first"),
        palette,
    );
    if missing_name.get() && first.with_text(|text| text.trim().is_empty()) {
        super::auth_view::FieldError("Enter your first name.".into(), palette);
    }
    // A keyboard action only moves focus. Creating the account still needs its own action.
    let next = if needs_terms {
        review_focus.clone()
    } else if connected {
        create_focus.clone()
    } else {
        first_focus.clone()
    };
    StyledTextField(
        last,
        InputFieldSpec::single_line("Last name (optional)")
            .with_focus(last_focus)
            .with_ime_action(ImeAction::Next)
            .with_submit(advance(next)),
        Modifier::empty()
            .fill_max_width()
            .content_description("Last name, optional")
            .test_tag("registration-last"),
        palette,
    );
    LiquidTheme(palette.liquid_theme(), move || {
        Choice(
            "Notify my contacts when I join".into(),
            "registration-notify",
            notify.get(),
            palette,
            move |value| {
                if !busy {
                    notify.set(value);
                }
            },
        );
    });
    if let Some(terms) = terms.as_ref() {
        PillButtonEnabled(
            if accepted.get() {
                "Review accepted terms"
            } else {
                "Review terms of service"
            }
            .into(),
            palette.surface,
            palette.accent_text,
            !busy,
            Modifier::empty()
                .fill_max_width()
                .focus_requester(review_focus.as_requester())
                .test_tag("registration-review"),
            move || reviewing.set(true),
        );
        if reviewing.get() {
            TermsPrompt(
                Arc::clone(terms),
                palette,
                move || {
                    accepted.set(true);
                    reviewing.set(false);
                },
                move || reviewing.set(false),
            );
        }
    }
    PillButtonEnabled(
        if busy {
            "Creating account…"
        } else if !connected {
            "Waiting for connection"
        } else {
            "Create account"
        }
        .into(),
        palette.accent,
        palette.text_on_accent,
        can_register,
        Modifier::empty()
            .fill_max_width()
            .focus_requester(create_focus.as_requester())
            .test_tag("registration-submit"),
        move || {
            let revision = terms.as_ref().filter(|_| accepted.get()).cloned();
            vm.get().on_register(
                first.text(),
                last.text(),
                if notify.get() {
                    JoinNotification::Notify
                } else {
                    JoinNotification::Silent
                },
                revision,
            );
        },
    );
    PillButtonEnabled(
        "Back to phone".into(),
        palette.surface,
        palette.text_secondary,
        !busy,
        Modifier::empty().fill_max_width(),
        move || vm.get().on_back(),
    );
}

#[composable]
fn TermsPrompt(
    terms: Arc<RegistrationTerms>,
    palette: CrangramPalette,
    agree: impl Fn() + Copy + 'static,
    close: impl Fn() + Copy + 'static,
) {
    ViewModelStoreOwner(move || {
        let terms = Arc::clone(&terms);
        crate::list_actions::ActionDialog(Callback::new(close), move |place| {
            let terms = Arc::clone(&terms);
            LiquidTheme(palette.liquid_theme(), move || {
                let age = rememberMutableStateOf(|| false);
                let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
                let terms = Arc::clone(&terms);
                Column(
                    glass_modal_modifier(
                        place.padding(12.0).width_in(0.0, 440.0).fill_max_width(),
                        24.0,
                        palette,
                    )
                    // Taps on text or a disabled action must stay inside the dialog.
                    .keep_taps()
                    .vertical_scroll(scroll, false)
                    .padding(16.0)
                    .test_tag("registration-terms"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                    move || {
                        Text(
                            "Terms of service",
                            Modifier::empty().heading(),
                            text_style(18.0, FontWeight::BOLD, palette.text_primary),
                        );
                        let uri = local_uri_handler().current();
                        LinkedText(
                            terms_text(&terms, palette),
                            Modifier::empty().fill_max_width(),
                            text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                            move |url| {
                                if url.starts_with("https://") || url.starts_with("http://") {
                                    let _ = uri.open_uri(url);
                                }
                            },
                        );
                        if let Some(minimum) = terms.min_age {
                            Choice(
                                format!("I am at least {minimum} years old"),
                                "registration-age",
                                age.get(),
                                palette,
                                move |checked| age.set(checked),
                            );
                        }
                        PillButtonEnabled(
                            "I agree".into(),
                            palette.accent,
                            palette.text_on_accent,
                            terms.min_age.is_none() || age.get(),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("registration-agree"),
                            agree,
                        );
                        PillButton(
                            "Cancel".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().fill_max_width(),
                            close,
                        );
                    },
                );
            });
        });
    });
}

fn terms_text(terms: &RegistrationTerms, palette: CrangramPalette) -> AnnotatedString {
    let mut builder = AnnotatedString::builder();
    let mut cursor = 0;
    let text = &terms.text;
    for span in &terms.entities {
        if let TextStyleKind::Link(url) = &span.kind
            && let Some(lead) = text.get(cursor..span.start)
            && let Some(label) = text.get(span.start..span.end)
        {
            builder = builder
                .append(lead)
                .with_link(LinkAnnotation::Url(url.clone()), |b| b.append(label));
            cursor = span.end;
        }
    }
    builder = builder.append(&text[cursor..]);
    for span in &terms.entities {
        if text.get(span.start..span.end).is_some() {
            builder = builder.add_style(
                crate::message_content::document_entity_style(&span.kind, palette),
                span.start..span.end,
            );
        }
    }
    builder.to_annotated_string()
}

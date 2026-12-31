//! Username resolution, explicit audience selection and a separate review.
use crangram_client::{
    BusinessBotGrant, BusinessBotPermission as Permission, BusinessBots, ChatId,
};
use cranpose::prelude::{
    Modifier, TextFieldState, composable, key, remember, rememberMutableStateOf,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use super::{
    business_audience::{Audience, Owner},
    business_fields::Hint,
};
use crate::{
    payment_receipt::InvoiceDialog,
    presentation::{BusinessGrantEditor, SettingsViewModel},
    theme::CrangramPalette,
    widgets::{
        Callback, CheckPill, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
    },
};

#[composable]
pub(super) fn Grant(vm: Handle<SettingsViewModel>, page: &BusinessBots, p: CrangramPalette) {
    let revision = page.revision;
    let Some(candidate) = &page.candidate else {
        let field = remember(|| TextFieldState::new("")).with(|s| *s);
        StyledTextField(
            field,
            InputFieldSpec::single_line("@bot_username"),
            Modifier::empty()
                .fill_max_width()
                .test_tag("business-bot-username"),
            p,
        );
        PillButtonEnabled(
            "Find bot".into(),
            p.accent,
            p.text_on_accent,
            !field.text().trim().is_empty(),
            Modifier::empty().test_tag("business-bot-find"),
            move || vm.get().on_find_business_bot(field.text(), revision),
        );
        return;
    };
    let bot = candidate.id;
    let name = candidate.name.clone();
    key((bot, revision), move || {
        ViewModelStoreOwner(move || {
            let editor = viewModel("bot-grant", move |scope| {
                vm.get().business_grant_editor(scope, bot, revision, None)
            });
            Editor(vm, editor, &name, p, None);
        });
    });
}

#[composable]
pub(super) fn EditGrant(
    vm: Handle<SettingsViewModel>,
    bot: &crangram_client::BusinessBot,
    palette: CrangramPalette,
    cancel: Callback,
) {
    let initial = bot.grant.clone();
    let name = bot.name.clone();
    let excluded = bot
        .exceptions
        .iter()
        .map(|(_, label)| label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    ViewModelStoreOwner(move || {
        let seed = initial.clone();
        let editor = viewModel("bot-edit", move |scope| {
            vm.get()
                .business_grant_editor(scope, seed.bot, seed.revision, Some(seed))
        });
        Editor(
            vm,
            editor,
            &name,
            palette,
            Some((cancel.clone(), &excluded)),
        );
    });
}

#[composable]
fn Editor(
    vm: Handle<SettingsViewModel>,
    editor: Handle<BusinessGrantEditor>,
    name: &str,
    p: CrangramPalette,
    edit: Option<(Callback, &str)>,
) {
    let editing = edit.is_some();
    let form = editor.get().form().collectAsStateWithLifecycle().get();
    let permissions = rememberMutableStateOf(|| false);
    let review = rememberMutableStateOf(|| None::<BusinessBotGrant>);
    Hint(
        if editing {
            format!("Edit access for {name}")
        } else {
            format!("Connect {name}")
        },
        p,
    );
    let exceptions = edit.as_ref().and_then(|(_, names)| {
        (!names.is_empty()).then(|| format!("The bot cannot access {names}."))
    });
    if let Some(line) = &exceptions {
        Hint(line.clone(), p);
    }
    Hint(
        "The bot will receive messages in the selected private chats.",
        p,
    );
    Audience(vm, Owner::Grant(editor), p);
    PillButton(
        format!("Additional permissions · {}", form.permissions.len()),
        p.surface,
        p.accent_text,
        Modifier::empty().test_tag("bot-grant-permissions"),
        move || permissions.set(!permissions.get()),
    );
    if permissions.get() {
        for &right in Permission::ALL {
            key(right, || {
                CheckPill(
                    right.label().into(),
                    form.permissions.contains(&right),
                    p.surface,
                    p.text_primary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("bot-grant-{right:?}")),
                    move || editor.get().on_permission(right),
                );
            });
        }
    }
    PillButtonEnabled(
        "Review access".into(),
        p.accent,
        p.text_on_accent,
        editor.get().changed(&form),
        Modifier::empty().test_tag("bot-grant-review"),
        move || review.set(Some(form.clone())),
    );
    PillButton(
        if editing {
            "Cancel changes"
        } else {
            "Choose another bot"
        }
        .into(),
        p.surface,
        p.accent_text,
        Modifier::empty().test_tag("bot-grant-reset"),
        {
            let close = edit.map(|(callback, _)| callback);
            move || {
                if let Some(callback) = &close {
                    callback.call();
                } else {
                    vm.get().on_open_business_bots();
                }
            }
        },
    );
    if let Some(selection) = review.get() {
        let name = name.to_owned();
        InvoiceDialog(
            "bot-grant-dialog",
            p,
            Callback::new(move || review.set(None)),
            move || {
                Hint(
                    if editing {
                        format!("Update access for {name}?")
                    } else {
                        format!("Grant access to {name}?")
                    },
                    p,
                );
                if let Some(line) = &exceptions {
                    Hint(line.clone(), p);
                }
                let valid = Summary(vm, &selection, p);
                let request = selection.clone();
                PillButtonEnabled(
                    if editing {
                        "Save changes"
                    } else {
                        "Connect bot"
                    }
                    .into(),
                    p.accent,
                    p.text_on_accent,
                    valid,
                    Modifier::empty().test_tag("bot-grant-connect"),
                    move || {
                        review.set(None);
                        editor.get().on_confirm(request.clone());
                    },
                );
                PillButton(
                    "Cancel".into(),
                    p.surface,
                    p.text_primary,
                    Modifier::empty().test_tag("bot-grant-cancel"),
                    move || review.set(None),
                );
            },
        );
    }
}

#[composable]
fn Summary(vm: Handle<SettingsViewModel>, form: &BusinessBotGrant, p: CrangramPalette) -> bool {
    let filter = &form.audience;
    let dialogs = vm
        .get()
        .dialogs()
        .collectAsStateWithLifecycle()
        .read(|s| std::sync::Arc::clone(&s.dialogs));
    let mut names = Vec::new();
    for (selected, label) in [
        (filter.existing_chats, "existing chats"),
        (filter.new_chats, "new chats"),
        (filter.contacts, "chats with contacts"),
        (filter.non_contacts, "chats with non-contacts"),
    ] {
        if selected {
            names.push(label);
        }
    }
    for &uid in &filter.users {
        let Some(d) = dialogs.iter().find(|d| d.id == ChatId::User(uid)) else {
            Hint("A chat is unavailable. Review the audience again.", p);
            return false;
        };
        names.push(&d.title);
    }
    let target = match (filter.exclude_selected, names.is_empty()) {
        (true, true) => "all private chats".into(),
        (true, false) => format!("all private chats except {}", names.join(", ")),
        (false, _) => names.join(", "),
    };
    Hint(format!("The bot will receive messages in {target}."), p);
    if form.permissions.is_empty() {
        Hint("No additional permissions", p);
    }
    for right in &form.permissions {
        Hint(right.label(), p);
    }
    !filter.is_empty()
}

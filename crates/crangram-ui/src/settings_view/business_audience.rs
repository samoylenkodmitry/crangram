//! Shared chat picker for automatic replies and business bot permissions.
use crangram_client::{BusinessAudience, ChatId};
use cranpose::prelude::{
    Modifier, TextFieldState, composable, key, remember, rememberMutableStateOf,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use super::business_fields::Choice;
use crate::{
    presentation::{BusinessGrantEditor, BusinessReplyEditor, SettingsViewModel},
    tab_lens::SegmentedChoice,
    theme::CrangramPalette,
    widgets::{InputFieldSpec, StyledTextField},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Owner {
    Reply(Handle<BusinessReplyEditor>),
    Grant(Handle<BusinessGrantEditor>),
}
impl Owner {
    fn edit(self, change: impl FnOnce(&mut BusinessAudience)) {
        match self {
            Self::Reply(editor) => editor.get().edit(|f| change(&mut f.audience)),
            Self::Grant(editor) => editor.get().edit(|f| change(&mut f.audience)),
        }
    }
    fn on_user(self, uid: i64) {
        self.edit(|f| {
            if f.users.contains(&uid) {
                f.users.retain(|id| *id != uid);
            } else {
                f.users.push(uid);
            }
        });
    }
}

#[composable]
pub(super) fn Audience(vm: Handle<SettingsViewModel>, editor: Owner, p: CrangramPalette) {
    let filter = match editor {
        Owner::Reply(h) => h.get().form().collectAsStateWithLifecycle().get().audience,
        Owner::Grant(h) => h.get().form().collectAsStateWithLifecycle().get().audience,
    };
    let expanded = rememberMutableStateOf(|| false);
    let label = if filter.exclude_selected {
        "Everyone except"
    } else {
        "Only selected"
    };
    let count = filter.filter_count();
    let title = match (filter.exclude_selected, count) {
        (true, 0) => "All private chats".into(),
        (false, 0) => "Choose recipients".into(),
        (_, 1) => format!("{label} · 1 filter"),
        _ => format!("{label} · {count} filters"),
    };
    Choice(title, "automatic-audience", false, p, move || {
        expanded.set(!expanded.get());
    });
    if !expanded.get() {
        return;
    }
    SegmentedChoice(
        vec!["Only selected".into(), "All except".into()],
        Some(usize::from(filter.exclude_selected)),
        p,
        move |i| editor.edit(|f| f.exclude_selected = i == 1),
    );
    Choice(
        "New chats".into(),
        "automatic-new",
        filter.new_chats,
        p,
        move || {
            editor.edit(|f| f.new_chats = !f.new_chats);
        },
    );
    Choice(
        "Existing chats".into(),
        "automatic-existing",
        filter.existing_chats,
        p,
        move || {
            editor.edit(|f| f.existing_chats = !f.existing_chats);
        },
    );
    Choice(
        "Contacts".into(),
        "automatic-contacts",
        filter.contacts,
        p,
        move || {
            editor.edit(|f| f.contacts = !f.contacts);
        },
    );
    Choice(
        "Non-contacts".into(),
        "automatic-others",
        filter.non_contacts,
        p,
        move || {
            editor.edit(|f| f.non_contacts = !f.non_contacts);
        },
    );
    let dialogs = vm
        .get()
        .dialogs()
        .collectAsStateWithLifecycle()
        .read(|s| std::sync::Arc::clone(&s.dialogs));
    let own = vm
        .get()
        .ui_state()
        .collectAsStateWithLifecycle()
        .read(|s| s.profile.as_ref().map(|a| a.user_id));
    let search = remember(|| TextFieldState::new("")).with(|s| *s);
    StyledTextField(
        search,
        InputFieldSpec::single_line("Find a private chat"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("automatic-search"),
        p,
    );
    let query = search.text().to_lowercase();
    for &uid in &filter.users {
        let name = dialogs
            .iter()
            .find(|d| d.id == ChatId::User(uid))
            .map_or("Unavailable chat", |d| d.title.as_str());
        key(uid, || {
            Choice(
                format!("Remove {name}"),
                "automatic-remove",
                true,
                p,
                move || editor.on_user(uid),
            );
        });
    }
    if !query.trim().is_empty() {
        for d in dialogs.iter().filter(|d| d.matches_search(query.trim())) {
            if let ChatId::User(uid) = d.id
                && Some(uid) != own
                && !filter.users.contains(&uid)
            {
                key(uid, || {
                    Choice(d.title.clone(), "automatic-add", false, p, move || {
                        editor.on_user(uid);
                    });
                });
            }
        }
    }
}

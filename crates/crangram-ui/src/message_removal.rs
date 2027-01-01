//! One review of the entire selection before a deletion leaves the conversation.

use crangram_client::{ChatId, ChatMessage, HistoryDeleteAudience, MessageDeletionRights};
use cranpose::prelude::{Modifier, MutableState, composable};
use cranpose_coroflow::Handle;

use crate::{
    list_actions::QuickMenu,
    message_selection::{MessageSelection, SelectedIds},
    presentation::ChatViewModel,
    theme::CrangramPalette,
    widgets::{Callback, PillButton},
};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Removal {
    pub(crate) chat: ChatId,
    pub(crate) ids: Vec<i64>,
    account: Option<ChatId>,
    rights: MessageDeletionRights,
    everyone: bool,
}

impl Removal {
    pub(crate) fn prepare<'a>(
        chat: ChatId,
        vm: Handle<ChatViewModel>,
        rights: MessageDeletionRights,
        rows: impl Iterator<Item = &'a ChatMessage>,
    ) -> Option<Self> {
        let mut everyone = true;
        let mut ids = Vec::new();
        for row in rows {
            everyone &= rights.permits(chat, HistoryDeleteAudience::Everyone, row);
            if !everyone && !rights.permits(chat, HistoryDeleteAudience::SelfOnly, row) {
                return None;
            }
            ids.push(row.id);
        }
        if ids.is_empty() {
            return None;
        }
        Some(Self {
            chat,
            ids,
            account: vm.get().account_id(),
            rights,
            everyone,
        })
    }
}

#[composable]
pub(crate) fn RemovalDialog(
    review: Removal,
    rights: MessageDeletionRights,
    menu: MutableState<Option<MessageSelection>>,
    selected: MutableState<SelectedIds>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let current = review.rights == rights && review.account == vm.get().account_id();
    let title = if !current {
        "Permissions changed".to_owned()
    } else if review.ids.len() == 1 {
        "Delete this message?".to_owned()
    } else {
        format!("Delete {} messages?", review.ids.len())
    };
    QuickMenu(
        title,
        palette,
        Callback::new(move || menu.set(None)),
        move || {
            if current {
                for (audience, label, tag) in [
                    (
                        HistoryDeleteAudience::SelfOnly,
                        "Delete for me",
                        "delete-for-me",
                    ),
                    (
                        HistoryDeleteAudience::Everyone,
                        "Delete for everyone",
                        "delete-for-everyone",
                    ),
                ] {
                    let allowed = match audience {
                        HistoryDeleteAudience::SelfOnly => rights.for_me,
                        HistoryDeleteAudience::Everyone => review.everyone,
                    };
                    if allowed {
                        let request = review.clone();
                        PillButton(
                            label.into(),
                            palette.surface,
                            palette.danger_red,
                            Modifier::empty().fill_max_width().test_tag(tag),
                            move || {
                                let Some(MessageSelection::Delete(current)) =
                                    menu.get_non_reactive()
                                else {
                                    return;
                                };
                                if current != request {
                                    return;
                                }
                                menu.set(None);
                                selected.set(SelectedIds::default());
                                vm.get().on_delete_messages(
                                    request.chat,
                                    request.account,
                                    current.ids,
                                    audience,
                                );
                            },
                        );
                    }
                }
            }
            PillButton(
                "Cancel".into(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().fill_max_width().test_tag("delete-cancel"),
                move || menu.set(None),
            );
        },
    );
}

// Channel posts and linked group replies have independent message ID spaces.
use std::collections::BTreeSet;

use crangram_client::{ChatId, ChatMessage};
use cranpose::{LaunchedEffect, MutableState, prelude::*};

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum MessageSelection {
    Actions(ChatId, i64),
    Delete(crate::message_removal::Removal),
    Forward(ChatId, Vec<i32>),
}

impl MessageSelection {
    pub(crate) fn chat(&self) -> ChatId {
        match self {
            Self::Actions(chat, _) | Self::Forward(chat, _) => *chat,
            Self::Delete(review) => review.chat,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct SelectedIds {
    pub(crate) chat: Option<ChatId>,
    pub(crate) ids: BTreeSet<i64>,
}

impl SelectedIds {
    pub(crate) fn contains(&self, chat: ChatId, id: i64) -> bool {
        self.chat == Some(chat) && self.ids.contains(&id)
    }

    pub(crate) fn single(chat: ChatId, id: i64) -> Self {
        Self {
            chat: Some(chat),
            ids: BTreeSet::from([id]),
        }
    }
}

pub(crate) fn toggle_selected_id(state: MutableState<SelectedIds>, chat: ChatId, id: i64) {
    let mut selected = state.get_non_reactive();
    if selected.chat != Some(chat) {
        // A batch always belongs to one source peer.
        state.set(SelectedIds::single(chat, id));
        return;
    }
    if !selected.ids.remove(&id) {
        selected.ids.insert(id);
    }
    if selected.ids.is_empty() {
        selected.chat = None;
    }
    state.set(selected);
}

// Drop missing rows and revoke an open picker as soon as its source changes.
#[composable]
pub(crate) fn currentSelection(
    pending: MutableState<Option<MessageSelection>>,
    checked: MutableState<SelectedIds>,
    chat: ChatId,
    rows: &[ChatMessage],
) -> Option<MessageSelection> {
    let mut selected = checked.get();
    if !selected.ids.is_empty() {
        let previous = selected.ids.len();
        selected
            .ids
            .retain(|id| selected.chat == Some(chat) && rows.iter().any(|m| m.id == *id));
        if selected.ids.len() != previous {
            if selected.ids.is_empty() {
                selected.chat = None;
            }
            LaunchedEffect((chat, selected.ids.clone()), async move |_| {
                checked.set(selected);
            });
        }
    }
    let selection = pending.get()?;
    let valid = selection.chat() == chat
        && match &selection {
            MessageSelection::Actions(_, id) => rows.iter().any(|m| m.id == *id),
            MessageSelection::Delete(review) => {
                review.ids.iter().all(|id| rows.iter().any(|m| m.id == *id))
            }
            MessageSelection::Forward(_, ids) => {
                !ids.is_empty()
                    && ids.iter().all(|id| {
                        rows.iter()
                            .any(|m| m.id == i64::from(*id) && m.forward_id(chat) == Some(*id))
                    })
            }
        };
    if valid {
        Some(selection)
    } else {
        LaunchedEffect(chat, async move |_| pending.set(None));
        None
    }
}

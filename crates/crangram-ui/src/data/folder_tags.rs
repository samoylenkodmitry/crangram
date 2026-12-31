//! Build the label index once for a dialog change. Scrolling only reads the current chat.
use std::{collections::HashMap, sync::Arc};

use crangram_client::{AppSnapshot, ChatId};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FolderLabel {
    pub(crate) id: i32,
    pub(crate) title: Arc<str>,
    pub(crate) accent: u8,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct FolderTags(Arc<HashMap<ChatId, Arc<Vec<FolderLabel>>>>);

impl FolderTags {
    pub(crate) fn from_snapshot(snapshot: &AppSnapshot) -> Self {
        if !snapshot.folder_editor.tags_enabled {
            return Self::default();
        }
        let mut tags: HashMap<ChatId, Arc<Vec<FolderLabel>>> = HashMap::new();
        for rule in &snapshot.folder_rules {
            // The active page lives in dialogs. The other pages follow the folder order.
            let rows = if snapshot.active_folder_id == rule.id {
                snapshot.dialogs.as_slice()
            } else if let Some(page) = snapshot
                .folder_pages
                .iter()
                .find(|p| p.folder_id == rule.id)
            {
                &page.dialogs
            } else {
                continue;
            };
            let Some(accent) = rule
                .appearance
                .tag()
                .and_then(crangram_client::FolderTagColor::accent_index)
            else {
                continue;
            };
            let label = FolderLabel {
                id: rule.id,
                title: Arc::from(rule.title.as_str()),
                accent,
            };
            for row in rows {
                Arc::make_mut(tags.entry(row.id).or_default()).push(label.clone());
            }
        }
        Self(Arc::new(tags))
    }

    pub(crate) fn labels(&self, chat: ChatId) -> Option<Arc<Vec<FolderLabel>>> {
        self.0.get(&chat).map(Arc::clone)
    }
}

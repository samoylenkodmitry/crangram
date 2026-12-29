use std::collections::{HashMap, HashSet};

use crangram_client::{ChatId, ChatMessage};

pub(crate) struct SearchAuthor {
    pub(crate) id: ChatId,
    pub(crate) label: String,
}

impl SearchAuthor {
    pub(super) fn recent(messages: &[ChatMessage], me: Option<ChatId>) -> Vec<Self> {
        let mut seen = HashSet::new();
        let mut counts = HashMap::new();
        let mut authors = Vec::new();
        let own = me.into_iter().map(|id| (id, "Me"));
        let recent = messages
            .iter()
            .rev()
            .filter(|m| !m.is_service)
            .filter_map(|m| Some((m.sender_id?, m.sender_name.trim())));
        for (id, name) in own.chain(recent) {
            if !matches!(id, ChatId::User(_) | ChatId::Channel(_)) || !seen.insert(id) {
                continue;
            }
            *counts.entry(name).or_insert(0_usize) += 1;
            authors.push((id, name));
        }
        authors
            .into_iter()
            .map(|(id, name)| {
                let label = if name.is_empty() {
                    format!("Peer {}", id.stable_key())
                } else if counts.get(name).is_some_and(|count| *count > 1) {
                    format!("{name} · {}", id.stable_key())
                } else {
                    name.to_owned()
                };
                Self { id, label }
            })
            .collect()
    }
}

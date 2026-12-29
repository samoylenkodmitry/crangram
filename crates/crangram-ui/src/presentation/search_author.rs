use std::collections::{HashMap, HashSet};

use crangram_client::{ChatId, ChatMessage, MemberDirectory};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SearchAuthor {
    pub(crate) id: ChatId,
    pub(crate) label: String,
}

impl SearchAuthor {
    pub(crate) fn matching(
        messages: &[ChatMessage],
        me: Option<ChatId>,
        page: Option<&MemberDirectory>,
        text: &str,
    ) -> Vec<Self> {
        let term = text.trim().trim_start_matches('@').to_lowercase();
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
            if !matches!(id, ChatId::User(_) | ChatId::Channel(_))
                || (!term.is_empty() && !name.to_lowercase().contains(&term))
                || !seen.insert(id)
            {
                continue;
            }
            *counts.entry(name).or_insert(0_usize) += 1;
            authors.push((id, name));
        }
        if let Some(page) = page {
            for member in page.members.iter() {
                let id = ChatId::User(member.user_id);
                let name = member.name.as_str();
                if matches!(page.chat, ChatId::Group(_))
                    && !term.is_empty()
                    && !name.to_lowercase().contains(&term)
                    && !member
                        .username
                        .as_ref()
                        .is_some_and(|handle| handle.to_lowercase().contains(&term))
                {
                    continue;
                }
                if seen.insert(id) {
                    *counts.entry(name).or_insert(0_usize) += 1;
                    authors.push((id, name));
                }
            }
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

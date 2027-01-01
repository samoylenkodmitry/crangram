// The picker reads the open folder without changing the active chat or its draft,
// supports multiple destinations, album grouping, optional comments, and attribution options.

use std::{sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow};
use crangram_client::{
    ForwardBatch, ForwardOptions, can_hide_author, expand_album_ids, message_has_media_caption,
    model::{ChatId, ClientCommand},
};

use crate::data::{DialogsSlice, TelegramRepository};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Recipient {
    pub(crate) id: ChatId,
    pub(crate) name: String,
}

fn recipients(dialogs: &DialogsSlice, query: &str, excluded: Option<ChatId>) -> Arc<[Recipient]> {
    let needle = query.trim().trim_start_matches('@').to_lowercase();
    dialogs
        .dialogs
        .iter()
        .filter(|d| d.accepts_forwards() && Some(d.id) != excluded)
        .filter(|d| {
            needle.is_empty()
                || d.title.to_lowercase().contains(&needle)
                || d.username
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
        })
        .map(|d| Recipient {
            id: d.id,
            name: d.username.as_ref().map_or_else(
                || d.title.clone(),
                |username| format!("{} (@{username})", d.title),
            ),
        })
        .collect()
}

pub(crate) struct ForwardViewModel {
    telegram: TelegramRepository,
    source: ChatId,
    selection: Option<crangram_client::SelectedQuote>,
    message_ids: Vec<i32>,
    album_expanded: bool,
    allow_hide_author: bool,
    allow_hide_captions: bool,
    query: MutableStateFlow<String>,
    all_recipients: StateFlow<Arc<[Recipient]>>,
    recipients: StateFlow<Arc<[Recipient]>>,
    _scope: MainScope,
}

impl ForwardViewModel {
    pub(crate) fn new(
        scope: MainScope,
        source: ChatId,
        message_ids: Vec<i32>,
        telegram: TelegramRepository,
    ) -> Self {
        Self::picker(scope, source, message_ids, None, telegram)
    }

    pub(crate) fn for_quote(
        scope: MainScope,
        selection: crangram_client::SelectedQuote,
        telegram: TelegramRepository,
    ) -> Self {
        Self::picker(
            scope,
            selection.source,
            Vec::new(),
            Some(selection),
            telegram,
        )
    }

    fn picker(
        scope: MainScope,
        source: ChatId,
        message_ids: Vec<i32>,
        selection: Option<crangram_client::SelectedQuote>,
        telegram: TelegramRepository,
    ) -> Self {
        let excluded = selection.as_ref().map(|q| q.source);
        let same_chat = selection.is_none() && telegram.active_chat().value() == Some(source);
        let active_msgs = if same_chat {
            telegram.messages().value().active_messages
        } else {
            Arc::from([])
        };
        let mut input_ids = message_ids;
        input_ids.sort_unstable();
        input_ids.dedup();
        let mut resolved_ids = input_ids.clone();
        if !active_msgs.is_empty() {
            resolved_ids.extend(expand_album_ids(&active_msgs, source, &input_ids));
            resolved_ids.sort_unstable();
            resolved_ids.dedup();
        }
        let album_expanded = resolved_ids.len() > input_ids.len();
        let matched: Vec<_> = resolved_ids
            .iter()
            .filter_map(|id| active_msgs.iter().find(|m| m.id == i64::from(*id)))
            .collect();
        let allow_hide_author =
            selection.is_none() && (matched.is_empty() || can_hide_author(&matched));
        let allow_hide_captions = matched.iter().any(|msg| message_has_media_caption(msg));

        let query = MutableStateFlow::new(String::new());
        let dialogs = telegram.dialogs();
        let initial_all = recipients(&dialogs.value(), "", excluded);
        let all_recipients = dialogs
            .clone()
            .map(move |dialogs| recipients(&dialogs, "", excluded))
            .state_in(
                &scope,
                SharingStarted::while_subscribed(Duration::ZERO),
                Arc::clone(&initial_all),
            );
        let filtered = dialogs
            .combine(query.as_state_flow(), move |dialogs, text| {
                recipients(dialogs, text, excluded)
            })
            .state_in(
                &scope,
                SharingStarted::while_subscribed(Duration::ZERO),
                initial_all,
            );
        Self {
            telegram,
            source,
            selection,
            message_ids: resolved_ids,
            album_expanded,
            allow_hide_author,
            allow_hide_captions,
            query,
            all_recipients,
            recipients: filtered,
            _scope: scope,
        }
    }

    pub(crate) fn is_quoting(&self) -> bool {
        self.selection.is_some()
    }

    pub(crate) fn quote_preview(&self) -> Option<std::borrow::Cow<'_, str>> {
        self.selection.as_ref().map(|q| q.excerpt.preview())
    }

    pub(crate) fn can_compose_quote(&self) -> bool {
        self.telegram.active_chat().value() == Some(self.source)
            || self.selection.as_ref().is_some_and(|selection| {
                self.telegram
                    .discussion()
                    .value()
                    .as_ref()
                    .is_some_and(|discussion| discussion.contains_quote(selection))
            })
    }

    pub(crate) fn on_quote(&self, destination: ChatId, text: Option<&str>) -> Result<(), String> {
        let Some(selection) = &self.selection else {
            return Err("Select a passage to reply.".into());
        };
        if !self
            .all_recipients
            .value()
            .iter()
            .any(|row| row.id == destination)
        {
            return Err("Choose another chat.".into());
        }
        let command = if let Some(text) = text {
            let response = crangram_client::parse_markdown(text.trim());
            if response.text.trim().is_empty() {
                return Err("Enter a reply.".into());
            }
            ClientCommand::ReplyInChat {
                selection: selection.clone(),
                destination,
                response,
            }
        } else {
            ClientCommand::ComposeQuotedReply {
                selection: selection.clone(),
                destination,
            }
        };
        let result = self.telegram.dispatch_with_feedback(command);
        if result == crangram_client::client::DispatchFeedback::Handled {
            Ok(())
        } else {
            Err(self
                .telegram
                .banner()
                .value()
                .unwrap_or_else(|| "Could not send this reply.".into()))
        }
    }

    pub(crate) fn message_count(&self) -> usize {
        self.message_ids.len()
    }

    pub(crate) fn album_expanded(&self) -> bool {
        self.album_expanded
    }

    pub(crate) fn allow_hide_author(&self) -> bool {
        self.allow_hide_author
    }

    pub(crate) fn allow_hide_captions(&self) -> bool {
        self.allow_hide_author && self.allow_hide_captions
    }

    pub(crate) fn all_recipients(&self) -> StateFlow<Arc<[Recipient]>> {
        self.all_recipients.clone()
    }

    pub(crate) fn recipients(&self) -> StateFlow<Arc<[Recipient]>> {
        self.recipients.clone()
    }

    pub(crate) fn on_search(&self, query: String) {
        self.query.set(query);
    }

    pub(crate) fn on_confirm_batch(
        &self,
        destinations: Vec<ChatId>,
        comment: String,
        options: ForwardOptions,
    ) {
        let valid_pool = self.all_recipients.value();
        let mut valid_destinations = Vec::new();
        for dest in destinations {
            if !valid_destinations.contains(&dest) && valid_pool.iter().any(|row| row.id == dest) {
                valid_destinations.push(dest);
            }
        }
        if valid_destinations.is_empty() || self.message_ids.is_empty() {
            return;
        }
        let normalized = options.normalized();
        let drop_media_captions = self.allow_hide_captions() && normalized.drop_media_captions;
        let drop_author = self.allow_hide_author && (normalized.drop_author || drop_media_captions);
        let effective = ForwardOptions {
            drop_author,
            drop_media_captions,
            preserve_albums: normalized.preserve_albums,
        };
        let has_comment = !comment.trim().is_empty();
        if valid_destinations.len() == 1
            && !has_comment
            && !effective.drop_author
            && !effective.drop_media_captions
            && !self.album_expanded
        {
            let destination = valid_destinations[0];
            match self.message_ids.as_slice() {
                [] => {}
                [single] => self.telegram.dispatch(ClientCommand::ForwardMessage {
                    source: self.source,
                    message_id: *single,
                    destination,
                }),
                many => self.telegram.dispatch(ClientCommand::ForwardMessages {
                    source: self.source,
                    message_ids: many.to_vec(),
                    destination,
                }),
            }
            return;
        }
        self.telegram
            .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
                source: self.source,
                message_ids: self.message_ids.clone(),
                destinations: valid_destinations,
                comment,
                options: effective,
            }));
    }
}

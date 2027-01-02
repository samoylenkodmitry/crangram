// ViewModel for an active conversation pane: timeline state, composer mode, highlight timer, and commands.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use coroflow::{FlowExt, MainScope, MutableStateFlow, SharingStarted, StateFlow, combine4};
use crangram_client::{
    ChatQuery, ConnectionStatus, DiscussionAction, DiscussionTarget, EffectsDiceEmojiState,
    EphemeralMediaMode, EphemeralMediaViewer, Posting, RichText, ScheduledAction, ScheduledSend,
    SearchFilters,
    client::{DispatchFeedback, DraftTarget},
    model::{
        ChatId, ClientCommand, DialogSummary, ExpressionPickerState, FileProgress, GalleryPhoto,
        MessagePinAction, PhotoDestination, SendDeliveryMode, SharedBytes,
    },
    parse_markdown, rebase_spans, schedule_now, scheduled_timestamp,
};
use crangram_voip::protocol::CallMedia;

use super::{
    app_messages::{AppEvent, AppMessages, AttachmentKind, AttachmentTarget},
    link_editor::{ComposerTarget, LinkEditor},
    topic_view::TopicView,
};
use crate::data::{DialogsSlice, MessagesSlice, RecordingSlice, TelegramRepository};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const TYPING_THROTTLE_SECS: i64 = 4;
const HIGHLIGHT_DURATION: Duration = Duration::from_millis(1200);

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ReplyPreview {
    Message(String),
    Quote(crangram_client::MessageQuote),
}

impl From<String> for ReplyPreview {
    fn from(text: String) -> Self {
        Self::Message(text)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ComposerMode {
    External(crangram_client::SelectedQuote),
    Normal,
    Reply {
        message_id: i64,
        preview: ReplyPreview,
    },
    Edit {
        message_id: i64,
        original: String,
        has_replaceable_media: bool,
    },
}

impl ComposerMode {
    fn into_reply(self) -> Option<crangram_client::AttachmentReply> {
        match self {
            Self::Reply {
                message_id,
                preview,
            } => {
                let quote = match preview {
                    ReplyPreview::Message(_) => None,
                    ReplyPreview::Quote(quote) => Some(quote),
                };
                Some(crangram_client::AttachmentReply { message_id, quote })
            }
            _ => None,
        }
    }
}

/// What the pane of a forum shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForumPage {
    Topics,
    Messages,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ChatUiState {
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) dialog: Option<DialogSummary>,
    pub(crate) messages: MessagesSlice,
    pub(crate) recording: RecordingSlice,
}

impl ChatUiState {
    pub(crate) fn slow_mode_until(
        &self,
        chat: ChatId,
        mode: &ComposerMode,
        delivery: SendDeliveryMode,
    ) -> Option<u64> {
        if self.active_chat != Some(chat)
            || self.messages.source != Some(chat)
            || matches!(mode, ComposerMode::Edit { .. })
            || delivery.schedule_date().is_some()
        {
            return None;
        }
        self.messages.slow_mode_until_ms
    }

    pub(crate) fn contact_policy(&self, chat: ChatId) -> crangram_client::ContactPolicy {
        if self.active_chat == Some(chat) && matches!(chat, ChatId::User(_)) {
            self.messages.active_contact_policy
        } else {
            crangram_client::ContactPolicy::Free
        }
    }

    pub(crate) fn draft_target(&self, chat: ChatId) -> DraftTarget {
        let topic_id = self
            .messages
            .active_forum_topic_id
            .filter(|_| self.active_chat == Some(chat));
        DraftTarget { chat, topic_id }
    }

    // The topic and the message that the open chat was sent to.
    fn destination(&self, chat: ChatId) -> Option<(Option<i32>, Option<i64>)> {
        (self.active_chat == Some(chat)).then_some((
            self.messages.active_forum_topic_id,
            self.messages.jump_target_message_id,
        ))
    }

    // A missing row has not loaded. A loaded row without a draft clears the field.
    pub(crate) fn draft_text(&self, target: DraftTarget) -> Option<&str> {
        let draft = match target.topic_id {
            Some(id) => {
                &self
                    .messages
                    .forum_topics
                    .iter()
                    .find(|t| t.id == id)?
                    .draft
            }
            None => &self.dialog.as_ref()?.draft,
        };
        Some(draft.as_deref().unwrap_or_default())
    }
}

fn find_dialog(dialogs: &DialogsSlice, chat_id: ChatId) -> Option<DialogSummary> {
    dialogs.find_dialog(chat_id).cloned()
}

fn build_chat_state(
    active_chat: &Option<ChatId>,
    messages: &MessagesSlice,
    dialog: &Option<DialogSummary>,
    recording: &RecordingSlice,
) -> ChatUiState {
    ChatUiState {
        active_chat: *active_chat,
        dialog: dialog.clone(),
        messages: messages.clone(),
        recording: recording.clone(),
    }
}

#[derive(Clone, Copy)]
struct PendingText {
    target: DraftTarget,
    editor: Option<(u64, u64)>,
    delivery: SendDeliveryMode,
}

pub(crate) struct ChatViewModel {
    chat: ChatId,
    // The pane can enter composition again before the client publishes its next snapshot.
    requested_effect: Cell<Option<u64>>,
    finished_effect: Cell<Option<u64>>,
    pending_tag: MutableStateFlow<Option<String>>,
    pending_quote: MutableStateFlow<Option<crangram_client::SelectedQuote>>,
    telegram: TelegramRepository,
    messages: Rc<AppMessages>,
    discussion_target: Option<DiscussionTarget>,
    ui_state: StateFlow<ChatUiState>,
    pub(crate) links: LinkEditor,
    pub(crate) star_approval: super::star_approval::StarApproval,
    composer_mode: MutableStateFlow<ComposerMode>,
    delivery_mode: MutableStateFlow<SendDeliveryMode>,
    forum_page: MutableStateFlow<ForumPage>,
    topic_view: MutableStateFlow<TopicView>,
    topic_layouts_open: MutableStateFlow<bool>,
    history_calendar: MutableStateFlow<Option<crangram_client::HistoryDay>>,
    pinned_list_open: MutableStateFlow<bool>,
    search_open: MutableStateFlow<bool>,
    applied_search: MutableStateFlow<ChatQuery>,
    pending_text: Cell<Option<PendingText>>,
    highlighted_msg_id: MutableStateFlow<Option<i64>>,
    has_pasted_rich: MutableStateFlow<bool>,
    last_typing_sent: RefCell<Option<(ChatId, i64)>>,
    pasted_rich: RefCell<Option<RichText>>,
    ephemeral_mode: MutableStateFlow<EphemeralMediaMode>,
    voice_expiry: MutableStateFlow<EphemeralMediaMode>,
    _scope: MainScope,
}

impl ChatViewModel {
    pub(crate) fn new(
        scope: MainScope,
        chat_id: ChatId,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        Self::new_inner(scope, chat_id, None, telegram, messages)
    }

    pub(crate) fn new_for_discussion(
        scope: MainScope,
        target: DiscussionTarget,
        chat_id: ChatId,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        Self::new_inner(scope, chat_id, Some(target), telegram, messages)
    }

    fn new_inner(
        scope: MainScope,
        chat_id: ChatId,
        discussion_target: Option<DiscussionTarget>,
        telegram: TelegramRepository,
        messages: Rc<AppMessages>,
    ) -> Self {
        let initial_dialog = find_dialog(&telegram.dialogs().value(), chat_id);
        let initial = build_chat_state(
            &telegram.active_chat().value(),
            &telegram.messages().value(),
            &initial_dialog,
            &telegram.recording().value(),
        );
        let destination = initial.destination(chat_id);
        // Scope dialog observation to this chat_id so unrelated sidebar updates never wake this pane.
        let scoped_dialog = telegram
            .dialogs()
            .map(move |slice| find_dialog(&slice, chat_id))
            .distinct_until_changed();
        let ui_state = combine4(
            telegram.active_chat(),
            telegram.messages(),
            scoped_dialog,
            telegram.recording(),
            build_chat_state,
        )
        .state_in(
            &scope,
            SharingStarted::while_subscribed(STOP_TIMEOUT),
            initial,
        );

        // A forum opens on its topics. A link into a topic or to a message opens the messages.
        let forum_page = MutableStateFlow::new(match destination {
            Some((None, None)) | None => ForumPage::Topics,
            Some(_) => ForumPage::Messages,
        });
        let destinations =
            telegram
                .active_chat()
                .combine(telegram.messages(), move |active, messages| {
                    (*active == Some(chat_id)).then_some((
                        messages.active_forum_topic_id,
                        messages.jump_target_message_id,
                    ))
                });
        let page = forum_page.clone();
        scope.launch(async move {
            let mut last = destination.unwrap_or_default();
            destinations
                .distinct_until_changed()
                .collect(|destination| {
                    let Some(next) = destination else { return };
                    let (topic, message) = std::mem::replace(&mut last, next);
                    if (next.0.is_some() && next.0 != topic)
                        || (next.1.is_some() && next.1 != message)
                    {
                        page.set(ForumPage::Messages);
                    }
                })
                .await;
        });

        let composer_mode = MutableStateFlow::new(ComposerMode::Normal);
        let highlighted_msg_id = MutableStateFlow::new(None::<i64>);

        let highlight_flow = highlighted_msg_id.as_state_flow();
        let highlight_target = highlighted_msg_id.clone();
        scope.launch(async move {
            highlight_flow
                .collect_latest(async move |msg_id| {
                    if msg_id.is_some() {
                        coroflow::delay(HIGHLIGHT_DURATION).await;
                        highlight_target.set(None);
                    }
                })
                .await;
        });

        Self {
            chat: chat_id,
            requested_effect: Cell::default(),
            finished_effect: Cell::default(),
            pending_tag: MutableStateFlow::new(None),
            pending_quote: MutableStateFlow::new(None),
            links: LinkEditor::new(&scope, telegram.clone(), discussion_target),
            star_approval: super::star_approval::StarApproval::new(&scope, telegram.clone()),
            telegram,
            messages,
            discussion_target,
            ui_state,
            composer_mode,
            delivery_mode: MutableStateFlow::new(SendDeliveryMode::Normal),
            forum_page,
            topic_view: MutableStateFlow::new(TopicView::default()),
            topic_layouts_open: MutableStateFlow::new(false),
            history_calendar: MutableStateFlow::new(None),
            pinned_list_open: MutableStateFlow::new(false),
            search_open: MutableStateFlow::new(false),
            applied_search: MutableStateFlow::new(ChatQuery::default()),
            pending_text: Cell::new(None),
            highlighted_msg_id,
            has_pasted_rich: MutableStateFlow::new(false),
            last_typing_sent: RefCell::new(None),
            pasted_rich: RefCell::new(None),
            ephemeral_mode: MutableStateFlow::new(EphemeralMediaMode::Standard),
            voice_expiry: MutableStateFlow::new(EphemeralMediaMode::Standard),
            _scope: scope,
        }
    }

    pub(crate) fn ui_state(&self) -> StateFlow<ChatUiState> {
        self.ui_state.clone()
    }

    pub(crate) fn localization(&self) -> StateFlow<crangram_client::LocalizationState> {
        self.telegram.localization()
    }

    pub(crate) fn connection(&self) -> StateFlow<ConnectionStatus> {
        self.telegram.connection()
    }

    pub(crate) fn dialogs_slice(&self) -> StateFlow<DialogsSlice> {
        self.telegram.dialogs()
    }

    pub(crate) fn composer_mode(&self) -> StateFlow<ComposerMode> {
        self.composer_mode.as_state_flow()
    }

    pub(crate) fn delivery_mode(&self) -> StateFlow<SendDeliveryMode> {
        self.delivery_mode.as_state_flow()
    }

    pub(crate) fn account(&self) -> StateFlow<Option<crangram_client::AccountProfile>> {
        self.telegram.profile()
    }

    pub(crate) fn on_repeat(&self, every: Option<crangram_client::ScheduleRepeat>) {
        if every.is_some() && !self.account().value().is_some_and(|user| user.premium) {
            return;
        }
        if let Some(crangram_client::ScheduleDate::At(at)) =
            self.delivery_mode.value().schedule_date()
            && self.scheduled_send().value() != ScheduledSend::Pending
        {
            self.on_set_delivery_mode(SendDeliveryMode::scheduled(at, every));
        }
    }

    pub(crate) fn on_toggle_silent_send(&self) {
        let next = match self.delivery_mode.value() {
            SendDeliveryMode::Silent => SendDeliveryMode::Normal,
            SendDeliveryMode::Normal
            | SendDeliveryMode::Recurring { .. }
            | SendDeliveryMode::Scheduled(_)
            | SendDeliveryMode::WhenOnline => SendDeliveryMode::Silent,
        };
        self.delivery_mode.set(next);
    }

    pub(crate) fn on_set_delivery_mode(&self, mode: SendDeliveryMode) {
        self.delivery_mode.set(mode);
    }

    pub(crate) fn on_load_mention_candidates(&self, chat: ChatId, query: String) {
        if matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
            self.telegram
                .dispatch(ClientCommand::LoadMentionCandidates { chat, query });
        }
    }

    pub(crate) fn active_chat(&self) -> Option<ChatId> {
        self.telegram.active_chat().value()
    }

    pub(crate) fn mention_candidates(&self, query: &str) -> Vec<(String, String)> {
        let dialogs_state = self.telegram.dialogs().value();
        let messages_state = self.telegram.messages().value();
        let mut seen_users = std::collections::HashSet::new();
        let mut seen_handles = std::collections::HashSet::new();
        let mut out = Vec::new();

        let mut push_candidate = |user_id: i64, username: Option<&str>, label: &str| -> bool {
            if out.len() >= 8 {
                return true;
            }
            let username = username.filter(|u| !u.is_empty());
            let label = label.trim();
            if username.is_none() && (user_id <= 0 || label.is_empty()) {
                return false;
            }
            let handle_match = username.is_some_and(|u| u.to_ascii_lowercase().contains(query));
            let name_match = label.to_lowercase().contains(query);
            if !query.is_empty() && !handle_match && !name_match {
                return false;
            }
            if user_id > 0 && !seen_users.insert(user_id) {
                return false;
            }
            if let Some(u) = username {
                if !seen_handles.insert(u.to_ascii_lowercase()) {
                    return false;
                }
                let handle = format!("@{u}");
                let display = if label.is_empty() || label.eq_ignore_ascii_case(u) {
                    handle.clone()
                } else {
                    format!("{handle} · {label}")
                };
                out.push((display, handle));
            } else {
                let insertion = crangram_client::format_mention_markdown(label, user_id);
                out.push((format!("{label} · mention"), insertion));
            }
            out.len() >= 8
        };

        // 1. Current chat participants outside the contact list first.
        for participant in messages_state.active_chat_participants.iter() {
            if push_candidate(
                participant.user_id,
                participant.username.as_deref(),
                &participant.display_name,
            ) {
                return out;
            }
        }
        // 2. Account contacts (both with and without public usernames).
        for contact in dialogs_state.contacts.iter() {
            if push_candidate(contact.user_id, contact.username.as_deref(), &contact.name) {
                return out;
            }
        }
        // 3. Recent user and public channel dialogs.
        for dialog in dialogs_state.dialogs.iter() {
            let full = match dialog.id {
                ChatId::User(uid) => push_candidate(uid, dialog.username.as_deref(), &dialog.title),
                ChatId::Channel(_) if dialog.username.is_some() => {
                    push_candidate(0, dialog.username.as_deref(), &dialog.title)
                }
                _ => false,
            };
            if full {
                return out;
            }
        }
        out
    }

    pub(crate) fn highlighted_msg_id(&self) -> StateFlow<Option<i64>> {
        self.highlighted_msg_id.as_state_flow()
    }

    pub(crate) fn has_pasted_rich(&self) -> StateFlow<bool> {
        self.has_pasted_rich.as_state_flow()
    }

    pub(crate) fn is_recording_voice(&self) -> bool {
        self.telegram.recording().value().recording_voice
    }

    pub(crate) fn quote_picker(&self) -> StateFlow<Option<crangram_client::SelectedQuote>> {
        self.pending_quote.as_state_flow()
    }

    pub(crate) fn on_quote_picker(&self, selection: Option<crangram_client::SelectedQuote>) {
        self.pending_quote.set(selection);
    }

    pub(crate) fn quote_target(&self, chat: ChatId, id: i64) -> Option<i64> {
        if chat.is_secret() || id <= 0 || i32::try_from(id).is_err() {
            return None;
        }
        if let Some(target) = self.discussion_target {
            let discussion = self.telegram.discussion().value()?;
            if discussion.target != target || discussion.posting != Posting::Allowed {
                return None;
            }
            if discussion.root_chat == Some(chat)
                && discussion.root_messages.iter().any(|msg| msg.id == id)
            {
                return discussion.root_id.map(i64::from);
            }
            return (discussion.group_chat == Some(chat)).then_some(id);
        }
        let state = self.ui_state.value();
        (state.active_chat == Some(chat) && state.dialog.is_none_or(|d| d.can_post)).then_some(id)
    }

    pub(crate) fn on_quote(&self, message_id: i64, quote: crangram_client::MessageQuote) {
        self.on_set_composer_mode(ComposerMode::Reply {
            message_id,
            preview: ReplyPreview::Quote(quote),
        });
    }

    pub(crate) fn on_resume_edit(&self, message_id: i64) {
        let state = self.ui_state.value();
        if self.can_write_cloud_text(&state)
            && !matches!(self.composer_mode.value(), ComposerMode::Edit { .. })
            && let Some(edit) = state
                .messages
                .interrupted_edits
                .iter()
                .find(|e| e.message_id == message_id && !e.original_changed)
        {
            self.on_set_composer_mode(ComposerMode::Edit {
                message_id,
                original: edit.text.to_string(),
                has_replaceable_media: false,
            });
        }
    }

    pub(crate) fn on_discard_edit(&self, message_id: i64) {
        let state = self.ui_state.value();
        if self.discussion_target.is_none()
            && state.active_chat == Some(self.chat)
            && state
                .messages
                .interrupted_edits
                .iter()
                .any(|e| e.message_id == message_id)
        {
            self.telegram.dispatch(ClientCommand::DiscardEdit {
                chat: self.chat,
                message_id,
            });
        }
    }

    pub(crate) fn on_set_composer_mode(&self, mode: ComposerMode) {
        let save = matches!(mode, ComposerMode::Reply { .. });
        self.composer_mode.set(mode);
        if save {
            self.save_reply(self.composer_mode.value().into_reply());
        }
    }

    fn can_write_cloud_text(&self, state: &ChatUiState) -> bool {
        self.discussion_target.is_none()
            && !self.chat.is_secret()
            && state.active_chat == Some(self.chat)
            && state.dialog.as_ref().is_none_or(|d| d.can_post)
    }

    fn save_reply(&self, reply: Option<crangram_client::AttachmentReply>) {
        let state = self.ui_state.value();
        if self.can_write_cloud_text(&state) {
            self.telegram.dispatch(ClientCommand::SetDraftReply {
                target: state.draft_target(self.chat),
                reply,
            });
        }
    }

    pub(crate) fn on_draft_reply_changed(&self, target: DraftTarget) {
        let state = self.ui_state.value();
        if state.active_chat == Some(target.chat)
            && state.draft_target(target.chat) == target
            && !matches!(self.composer_mode.value(), ComposerMode::Edit { .. })
        {
            self.restore_reply(state);
        }
    }

    fn restore_reply(&self, state: ChatUiState) {
        let can_sync = self.can_write_cloud_text(&state);
        if can_sync && let Some(quote) = state.messages.active_draft_external {
            self.composer_mode.set(ComposerMode::External(quote));
            return;
        }
        let mode = match state.messages.active_draft_reply {
            Some(reply) if can_sync => {
                let message_id = reply.message_id;
                let preview = match reply.quote {
                    Some(quote) => ReplyPreview::Quote(quote),
                    None => ReplyPreview::Message(
                        state
                            .messages
                            .active_messages
                            .iter()
                            .find(|msg| msg.id == message_id)
                            .map_or_else(|| "Message".to_owned(), |msg| msg.reply_label()),
                    ),
                };
                ComposerMode::Reply {
                    message_id,
                    preview,
                }
            }
            _ => ComposerMode::Normal,
        };
        self.composer_mode.set(mode);
    }

    pub(crate) fn on_reveal_restricted(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::RevealRestricted { chat, message_id });
    }

    pub(crate) fn on_open_draft_quote(&self) {
        if let ComposerMode::External(selection) = self.composer_mode.value() {
            self.telegram.dispatch(ClientCommand::OpenDraftQuote {
                target: self.ui_state.value().draft_target(self.chat),
                selection,
            });
        }
    }

    pub(crate) fn on_clear_composer_mode(&self) {
        self.links.cancel_edit();
        match self.composer_mode.value() {
            ComposerMode::Edit { .. } => self.restore_reply(self.ui_state.value()),
            ComposerMode::Reply { .. } | ComposerMode::External(_) => {
                self.composer_mode.set(ComposerMode::Normal);
                self.save_reply(None);
            }
            ComposerMode::Normal => {}
        }
    }

    pub(crate) fn on_set_pasted_rich(&self, rich: RichText) {
        if matches!(self.composer_mode.value(), ComposerMode::Edit { .. }) {
            return;
        }
        let active = !rich.text.is_empty() && !rich.entities.is_empty();
        *self.pasted_rich.borrow_mut() = active.then_some(rich);
        self.has_pasted_rich.set(active);
    }

    pub(crate) fn on_clear_pasted_rich(&self) {
        *self.pasted_rich.borrow_mut() = None;
        self.has_pasted_rich.set(false);
    }

    pub(crate) fn on_highlight_message(&self, message_id: i64) {
        if self.highlighted_msg_id.value() == Some(message_id) {
            self.highlighted_msg_id.set(None);
        }
        self.highlighted_msg_id.set(Some(message_id));
    }

    pub(crate) fn on_composer_edited(&self, chat: ChatId, text: &str, now_unix_secs: i64) {
        if text.trim().is_empty() {
            return;
        }
        let should_send = {
            let mut last = self.last_typing_sent.borrow_mut();
            let due = match *last {
                Some((prev_chat, prev_t)) if prev_chat == chat => {
                    now_unix_secs - prev_t >= TYPING_THROTTLE_SECS
                }
                _ => true,
            };
            if due {
                *last = Some((chat, now_unix_secs));
            }
            due
        };
        if should_send {
            self.telegram.dispatch(ClientCommand::SendTyping(chat));
        }
    }

    pub(crate) fn on_open_outbox(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::Scheduled(chat, ScheduledAction::Open));
    }

    pub(crate) fn can_send_when_online(&self) -> StateFlow<bool> {
        self.telegram.can_send_when_online()
    }

    pub(crate) fn scheduled_send(&self) -> StateFlow<ScheduledSend> {
        self.telegram.scheduled_send()
    }

    pub(crate) fn on_schedule_at(&self, seconds: i64) {
        if let Some(at) = scheduled_timestamp(seconds, schedule_now()) {
            self.on_delivery_time(at);
        }
    }

    pub(crate) fn on_delivery_time(&self, at: i32) {
        self.on_set_delivery_mode(SendDeliveryMode::scheduled(
            at,
            self.delivery_mode.value().repeat(),
        ));
    }

    pub(crate) fn on_schedule_result(
        &self,
        target: DraftTarget,
        result: ScheduledSend,
        editor: (u64, u64),
    ) -> bool {
        if result == ScheduledSend::Pending {
            return false;
        }
        let Some(pending) = self.pending_text.take() else {
            return false;
        };
        if target != pending.target
            || !matches!(
                result,
                ScheduledSend::Confirmed | ScheduledSend::ConfirmedWithNewDraft
            )
        {
            return false;
        }
        if self.delivery_mode.value() == pending.delivery {
            self.delivery_mode.set(SendDeliveryMode::Normal);
        }
        if result != ScheduledSend::Confirmed || pending.editor != Some(editor) {
            return false;
        }
        self.links.clear(ComposerTarget {
            draft: target,
            edit: None,
        });
        self.on_clear_pasted_rich();
        self.on_clear_composer_mode();
        true
    }

    fn preview_target(&self, chat: ChatId) -> ComposerTarget {
        let edit = match self.composer_mode.value() {
            ComposerMode::Edit { message_id, .. } => Some(message_id),
            _ => None,
        };
        ComposerTarget {
            draft: self.ui_state.value().draft_target(chat),
            edit,
        }
    }

    fn composed_text(&self, text: String) -> RichText {
        let pasted_entities = self.pasted_rich.borrow().as_ref().and_then(|rich| {
            if rich.text.is_empty() || rich.entities.is_empty() {
                return None;
            }
            let start = text.find(&rich.text)?;
            Some(rebase_spans(&rich.entities, start, text.len()))
        });
        if let Some(entities) = pasted_entities {
            RichText { text, entities }
        } else {
            let parsed = parse_markdown(&text);
            if parsed.text.trim().is_empty() {
                RichText {
                    text,
                    entities: Vec::new(),
                }
            } else {
                parsed
            }
        }
    }

    pub(crate) fn on_preview_input(
        &self,
        chat: ChatId,
        raw: &str,
        preference: crangram_client::DraftPreviewPreference,
    ) {
        use crangram_client::{LinkPreview, MessageAttachment, preview_links};
        let target = self.preview_target(chat);
        let mut initial = LinkPreview::Automatic;
        let text = raw.trim();
        let links = if chat.is_secret()
            || !text.contains('.')
                && !text.contains("://")
                && target.edit.is_none()
                && !self.has_pasted_rich.value()
        {
            Vec::new()
        } else if let Some(id) = target.edit {
            let state = self.ui_state.value();
            let discussion = self.telegram.discussion().value();
            let message = if let Some(thread) = self.discussion_target {
                discussion
                    .as_ref()
                    .filter(|d| d.target == thread)
                    .and_then(|d| d.messages.iter().find(|msg| msg.id == id))
            } else {
                state
                    .messages
                    .active_messages
                    .iter()
                    .find(|msg| msg.id == id)
            };
            let mut edited = parse_markdown(text);
            if let Some(msg) = message {
                edited.preserve_links(&msg.text, &msg.entities);
                match &msg.attachment {
                    Some(MessageAttachment::WebPage { url, layout, .. }) => {
                        initial = LinkPreview::Selected {
                            url: url.clone(),
                            layout: *layout,
                        };
                    }
                    None => {
                        if !preview_links(&msg.text, &msg.entities).is_empty() {
                            initial = LinkPreview::Hidden;
                        }
                    }
                    Some(_) => {
                        self.links.on_input(target, Vec::new(), initial, preference);
                        return;
                    }
                }
            }
            if self.discussion_target.is_none()
                && let Some(edit) = state.messages.interrupted_edits.iter().find(|edit| {
                    edit.message_id == id && !edit.original_changed && edit.text.as_ref() == text
                })
            {
                initial = edit.preview.clone();
            }
            preview_links(&edited.text, &edited.entities)
        } else {
            let body = self.composed_text(text.to_owned());
            preview_links(&body.text, &body.entities)
        };
        self.links.on_input(target, links, initial, preference);
    }

    pub(crate) fn on_recover_message(
        &self,
        chat: ChatId,
        random_id: i64,
        action: crangram_client::MessageRecovery,
    ) {
        let state = self.ui_state.value();
        if state.active_chat == Some(chat)
            && (action == crangram_client::MessageRecovery::Dismiss
                || (state.messages.forum_manage.posting_restriction.is_none()
                    && state.dialog.is_none_or(|d| d.can_post)
                    && self.connection().value().can_submit_message()))
            && state
                .messages
                .active_messages
                .iter()
                .any(|m| m.outgoing && m.id == random_id && m.delivery.can_recover())
        {
            self.telegram.dispatch(ClientCommand::RecoverMessage {
                chat,
                random_id,
                action,
            });
        }
    }

    pub(crate) fn on_confirm_private_text(
        &self,
        quote: crangram_client::PrivateTextQuote,
        text: &str,
    ) -> bool {
        let state = self.ui_state.value();
        if state.active_chat != Some(quote.recipient)
            || state.messages.private_text.quote != Some(quote)
            || !matches!(self.composer_mode.value(), ComposerMode::Normal)
            || !self.connection().value().can_submit_message()
        {
            return false;
        }
        self.telegram
            .dispatch_with_feedback(ClientCommand::ConfirmPrivateText {
                quote,
                text: text.to_owned(),
            })
            == DispatchFeedback::Handled
    }

    pub(crate) fn on_refresh_contact_policy(&self) {
        self.telegram
            .dispatch(ClientCommand::RefreshContactPolicy(self.chat));
    }

    pub(crate) fn on_submit_composer(
        &self,
        chat: ChatId,
        raw_text: &str,
        editor: Option<(u64, u64)>,
    ) -> bool {
        let state = self.ui_state.value();
        if !self.connection().value().can_submit_message()
            || !state.contact_policy(chat).can_send()
            || state
                .slow_mode_until(
                    chat,
                    &self.composer_mode.value(),
                    self.delivery_mode.value(),
                )
                .is_some()
            || self.scheduled_send().value() == ScheduledSend::Pending
            || self.pending_text.get().is_some()
        {
            return false;
        }
        let text = raw_text.trim().to_string();
        if text.is_empty() {
            return false;
        }
        let target = self.preview_target(chat);
        let preview = self.links.choice(target);
        match self.composer_mode.value() {
            ComposerMode::Edit { message_id, .. } => {
                if self
                    .telegram
                    .dispatch_with_feedback(ClientCommand::EditMessage {
                        preview,
                        chat,
                        message_id,
                        text,
                    })
                    == DispatchFeedback::KeepDraft
                {
                    return false;
                }
            }
            mode => {
                let (external, local) = match mode {
                    ComposerMode::External(selection) => (Some(selection), None),
                    mode => (None, mode.into_reply()),
                };
                let (reply_to_id, quote) =
                    local.map_or((None, None), |reply| (Some(reply.message_id), reply.quote));
                let RichText {
                    text: final_text,
                    entities,
                } = self.composed_text(text);
                let delivery_mode = self.delivery_mode.value();
                if let Some(target) = self.discussion_target {
                    let action = if preview == crangram_client::LinkPreview::Automatic
                        && reply_to_id.is_none()
                        && entities.is_empty()
                        && delivery_mode == SendDeliveryMode::Normal
                        && final_text == raw_text.trim()
                    {
                        DiscussionAction::Send(final_text)
                    } else {
                        DiscussionAction::SendRich {
                            preview,
                            text: final_text,
                            entities,
                            reply_to_id,
                            quote,
                            delivery_mode,
                        }
                    };
                    // The thread clears this exact draft only on a matching receipt.
                    self.telegram
                        .dispatch(ClientCommand::Discussion(target, action));
                    return false;
                }
                if delivery_mode.schedule_date().is_some() && editor.is_some() {
                    // Persist the submitted text before a pause can interrupt the debounce.
                    self.on_save_draft(target.draft, raw_text.to_owned());
                }
                let command = match external {
                    Some(selection) => ClientCommand::SendDraftQuote {
                        target: self.ui_state.value().draft_target(chat),
                        selection,
                        response: RichText {
                            text: final_text,
                            entities,
                        },
                        preview,
                        delivery_mode,
                    },
                    None => ClientCommand::SendText {
                        preview,
                        chat,
                        text: final_text,
                        entities,
                        reply_to_id,
                        quote,
                        delivery_mode,
                    },
                };
                if self.telegram.dispatch_with_feedback(command) == DispatchFeedback::KeepDraft {
                    return false;
                }
                if delivery_mode.schedule_date().is_some() {
                    match self.scheduled_send().value() {
                        ScheduledSend::Pending => {
                            self.pending_text.set(Some(PendingText {
                                target: target.draft,
                                editor,
                                delivery: delivery_mode,
                            }));
                            return false;
                        }
                        ScheduledSend::Failed | ScheduledSend::Idle => return false,
                        ScheduledSend::ConfirmedWithNewDraft => {
                            self.delivery_mode.set(SendDeliveryMode::Normal);
                            return false;
                        }
                        ScheduledSend::Confirmed => {}
                    }
                }
                self.on_clear_pasted_rich();
                self.delivery_mode.set(SendDeliveryMode::Normal);
            }
        }
        self.links.clear(target);
        if target.edit.is_some() {
            self.restore_reply(self.ui_state.value());
        } else {
            self.composer_mode.set(ComposerMode::Normal);
        }
        true
    }

    pub(crate) fn on_comment_confirmed(
        &self,
        chat: ChatId,
        submitted: &ComposerMode,
        delivery: SendDeliveryMode,
    ) -> bool {
        if self.discussion_target.is_none()
            || self.composer_mode.value() != *submitted
            || self.delivery_mode.value() != delivery
        {
            return false;
        }
        self.links.clear(self.preview_target(chat));
        self.on_clear_pasted_rich();
        self.delivery_mode.set(SendDeliveryMode::Normal);
        self.composer_mode.set(ComposerMode::Normal);
        true
    }

    pub(crate) fn on_view_in_chat(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenInboxReply { chat, message_id });
    }

    pub(crate) fn on_open_discussion(&self, channel_id: i64, post_id: Option<i32>) {
        self.telegram.dispatch(ClientCommand::Discussion(
            DiscussionTarget {
                channel_id,
                post_id,
            },
            DiscussionAction::Open,
        ));
    }

    pub(crate) fn chat_dialog_open(&self) -> bool {
        self.history_calendar.value().is_some()
            || self.pinned_list_open.value()
            || self.telegram.chat_dialog_open()
    }

    pub(crate) fn chat_info_open(&self) -> bool {
        self.telegram.chat_info().value().is_some()
    }

    pub(crate) fn on_open_chat_info(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::OpenChatInfo(chat));
    }

    pub(crate) fn on_repost_channel_post_to_story(&self, chat: ChatId, msg_id: i32) {
        self.telegram
            .dispatch(ClientCommand::OpenRepostChannelPost { chat, msg_id });
    }

    pub(crate) fn bot_management(&self) -> StateFlow<Arc<crangram_client::BotManagementState>> {
        self.telegram.bot_management()
    }

    pub(crate) fn on_open_ai_editor(&self, text: String) {
        self.telegram
            .dispatch(ClientCommand::OpenAiTextEditor { text });
    }

    pub(crate) fn on_open_post_summary(
        &self,
        chat: ChatId,
        message_id: i32,
        title: String,
        original_text: String,
    ) {
        self.telegram.dispatch(ClientCommand::OpenTextSummary {
            target: crangram_client::SummaryTarget::Message {
                chat,
                message_id,
                title,
            },
            original_text,
        });
    }

    pub(crate) fn on_open_external_link(&self, url: String, chat: ChatId, chat_title: String) {
        self.messages.send(AppEvent::OpenExternalLink {
            url,
            title: None,
            source: crangram_client::BrowserTabSource::Chat { chat, chat_title },
        });
    }

    pub(crate) fn on_popout_chat(&self, chat: ChatId) {
        let base_title = self
            .telegram
            .dialogs()
            .value()
            .dialogs
            .iter()
            .find(|dialog| dialog.id == chat)
            .map_or_else(|| "Chat".to_owned(), |dialog| dialog.title.clone());
        let topic_id = self.ui_state.value().draft_target(chat).topic_id;
        let title = match topic_id {
            Some(tid) => self
                .telegram
                .messages()
                .value()
                .forum_topics
                .iter()
                .find(|topic| topic.id == tid)
                .map_or_else(
                    || base_title.clone(),
                    |topic| format!("{base_title} · {}", topic.title),
                ),
            None => base_title,
        };
        self.messages.send(AppEvent::PopoutChat {
            chat,
            topic_id,
            title,
        });
    }

    fn attachment(
        &self,
        chat: ChatId,
        kind: AttachmentKind,
    ) -> (AttachmentTarget, crangram_client::AttachmentOptions) {
        let target = match self.discussion_target {
            Some(target) => AttachmentTarget::Discussion(target),
            None => AttachmentTarget::Chat(self.ui_state.value().draft_target(chat)),
        };
        let mode = self.composer_mode.value();
        let delivery = if chat.is_secret() || matches!(mode, ComposerMode::Edit { .. }) {
            SendDeliveryMode::Normal
        } else {
            self.delivery_mode.value()
        };
        let (target, reply) = match (target, mode) {
            (AttachmentTarget::Chat(draft), ComposerMode::External(selection)) => {
                (AttachmentTarget::Quoted(draft, selection), None)
            }
            (target, _) if chat.is_secret() => (target, None),
            (target, mode) => (target, mode.into_reply()),
        };
        (
            target,
            crangram_client::AttachmentOptions {
                kind,
                reply,
                delivery,
            },
        )
    }

    fn picked_attachment(
        &self,
        chat: ChatId,
        kind: AttachmentKind,
    ) -> (AttachmentTarget, crangram_client::AttachmentOptions) {
        let (target, options) = self.attachment(chat, kind);
        let mode = self.ephemeral_mode.value();
        if mode.is_ephemeral()
            && matches!(target, AttachmentTarget::Chat(_))
            && matches!(chat, ChatId::User(_))
        {
            return (AttachmentTarget::Disappearing(chat, mode), options);
        }
        (target, options)
    }

    pub(crate) fn on_pick_attachment(&self, chat: ChatId, kind: AttachmentKind) {
        // The launcher can outlive this pane. Capture expiry before it suspends.
        let (target, options) = self.picked_attachment(chat, kind);
        self.messages.pick(target, options);
    }

    pub(crate) fn on_replace_message_media(
        &self,
        chat: ChatId,
        message_id: i64,
        caption: Option<String>,
        kind: Option<AttachmentKind>,
    ) {
        let resolved_kind = kind.unwrap_or_else(|| {
            let messages = self.telegram.messages().value();
            let attachment = (self.telegram.active_chat().value() == Some(chat))
                .then(|| messages.active_messages.iter().find(|m| m.id == message_id))
                .flatten()
                .and_then(|m| m.attachment.as_ref());
            attachment.map_or(
                AttachmentKind::File,
                crangram_client::MessageAttachment::replacement_kind,
            )
        });
        self.messages.pick(
            AttachmentTarget::ReplaceMessageMedia {
                chat,
                message_id,
                caption,
            },
            crangram_client::AttachmentOptions {
                kind: resolved_kind,
                ..crangram_client::AttachmentOptions::default()
            },
        );
    }

    fn editor_target(
        &self,
        chat: ChatId,
    ) -> Option<(
        super::app_messages::EditorTarget,
        crangram_client::AttachmentOptions,
    )> {
        let (target, mut options) = self.attachment(chat, AttachmentKind::Media);
        let (draft, reply) = match target {
            AttachmentTarget::Quoted(draft, selection) => (
                draft,
                Some(crangram_client::DraftReply::External(selection)),
            ),
            AttachmentTarget::Chat(draft) => (
                draft,
                options.reply.take().map(crangram_client::DraftReply::Local),
            ),
            AttachmentTarget::Discussion(_) => (
                self.ui_state.value().draft_target(chat),
                options.reply.take().map(crangram_client::DraftReply::Local),
            ),
            _ => return None,
        };
        let editor = super::app_messages::EditorTarget {
            draft,
            reply,
            delivery: options.delivery,
        };
        Some((editor, options))
    }

    pub(crate) fn on_pick_edited_media(&self, chat: ChatId) {
        let Some((editor, options)) = self.editor_target(chat) else {
            return;
        };
        self.messages
            .pick(AttachmentTarget::MediaEditor(editor), options);
    }

    pub(crate) fn can_edit_gif(&self, chat: ChatId) -> bool {
        !chat.is_secret() && self.discussion_target.is_none()
    }

    pub(crate) fn on_edit_gif(&self, chat: ChatId, gif: super::GifPreview) {
        if self.can_edit_gif(chat)
            && let Some((target, _)) = self.editor_target(chat)
        {
            self.messages.edit_gif(target, gif);
        }
    }

    pub(crate) fn round_video_destination(
        &self,
        chat: ChatId,
    ) -> Option<(
        super::app_messages::RoundVideoTarget,
        crangram_client::AttachmentOptions,
    )> {
        use super::app_messages::RoundVideoTarget;
        let (target, options) = self.attachment(chat, AttachmentKind::Media);
        let target = match target {
            AttachmentTarget::Chat(draft) => RoundVideoTarget::Chat(draft),
            AttachmentTarget::Quoted(draft, selection) => {
                RoundVideoTarget::Quoted(draft, selection)
            }
            AttachmentTarget::Discussion(thread) => RoundVideoTarget::Discussion(thread),
            _ => return None,
        };
        Some((target, options))
    }

    pub(crate) fn on_pick_round_video(&self, chat: ChatId) {
        if let Some((target, options)) = self.round_video_destination(chat) {
            self.messages
                .pick(AttachmentTarget::RoundVideo(target), options);
        }
    }

    pub(crate) fn on_send_recorded_round_video(
        &self,
        chat: ChatId,
        destination: (
            super::app_messages::RoundVideoTarget,
            crangram_client::AttachmentOptions,
        ),
        video: crangram_client::EncodedCameraVideo,
    ) -> bool {
        if self.round_video_destination(chat).as_ref() != Some(&destination) {
            return false;
        }
        let (target, options) = destination;
        let upload = crangram_client::RoundVideoUpload {
            file_name: "video_note.mp4".to_owned(),
            mime_type: "video/mp4".to_owned(),
            bytes: video.bytes,
            duration_secs: video.duration_secs,
            width: i32::try_from(video.width).unwrap_or_default(),
            height: i32::try_from(video.height).unwrap_or_default(),
            delivery: options.delivery,
            reply: options.reply,
        };
        self.telegram.dispatch(target.command(upload));
        true
    }

    // A URI provider may finish after a different topic, reply or send mode is visible.
    pub(crate) fn dropped_files(
        &self,
        chat: ChatId,
    ) -> impl Fn(Result<crate::data::IncomingFile, &'static str>) -> bool + use<> {
        let (target, options) = self.picked_attachment(chat, AttachmentKind::Media);
        let telegram = self.telegram.clone();
        let access = crate::data::IncomingAccess::capture(&telegram);
        let ephemeral = self.ephemeral_mode.clone();
        move |result| {
            if !access.current(&telegram) {
                return false;
            }
            let ready = match &target {
                AttachmentTarget::Discussion(expected) => {
                    telegram.discussion().value().is_some_and(|d| {
                        d.target == *expected
                            && d.posting == Posting::Allowed
                            && d.group_chat == Some(chat)
                    })
                }
                _ => {
                    telegram.active_chat().value() == Some(chat)
                        && !telegram.chat_dialog_open()
                        && telegram
                            .dialogs()
                            .value()
                            .find_dialog(chat)
                            .is_none_or(super::share_available)
                }
            };
            if !ready {
                telegram.dispatch(ClientCommand::IncomingFileError(
                    "The destination changed. Drop or paste the file again.",
                ));
                return false;
            }
            let file = match result {
                Ok(file) => file,
                Err(reason) => {
                    telegram.dispatch(ClientCommand::IncomingFileError(reason));
                    return true;
                }
            };
            let command = target
                .clone()
                .send(options.clone(), file.name, file.mime, file.bytes);
            if telegram.dispatch_with_feedback(command) != DispatchFeedback::Handled {
                return false;
            }
            if let AttachmentTarget::Disappearing(_, mode) = &target
                && ephemeral.value() == *mode
            {
                ephemeral.set(EphemeralMediaMode::Standard);
            }
            true
        }
    }

    pub(crate) fn deletion_scopes(&self) -> StateFlow<crate::data::DeletionScopes> {
        self.telegram.deletion_scopes()
    }

    pub(crate) fn on_sponsored(
        &self,
        key: &crangram_client::SponsoredKey,
        action: crangram_client::SponsoredAction,
    ) {
        if self.chat == key.chat
            && self.discussion_target.is_none()
            && self.telegram.messages().value().offer(key).is_some()
        {
            self.telegram
                .dispatch(ClientCommand::Sponsored(key.clone(), action));
        }
    }

    pub(crate) fn on_sponsored_link(
        &self,
        card: &crangram_client::SponsoredCard,
        url: &str,
        target: crangram_client::SponsoredTarget,
    ) {
        if self.chat != card.key.chat
            || self.discussion_target.is_some()
            || self.telegram.messages().value().offer(&card.key) != Some(card)
        {
            return;
        }
        self.messages
            .sponsor_link(&self.telegram, card, url, target);
    }

    pub(crate) fn on_report_messages(&self, chat: ChatId, message_ids: Vec<i32>) {
        self.telegram
            .dispatch(ClientCommand::StartMessageReport { chat, message_ids });
    }

    pub(crate) fn on_delete_messages(
        &self,
        chat: ChatId,
        account: Option<ChatId>,
        message_ids: Vec<i64>,
        audience: crangram_client::HistoryDeleteAudience,
    ) {
        use crangram_client::HistoryDeleteAudience;
        if chat != self.chat || account != self.account_id() || message_ids.is_empty() {
            return;
        }
        let page = self.telegram.messages().value();
        let discussion = self.telegram.discussion().value();
        let rows: &[crangram_client::ChatMessage] = match self.discussion_target {
            Some(target) => {
                let Some(thread) = discussion
                    .as_ref()
                    .filter(|d| d.target == target && d.group_chat == Some(chat))
                else {
                    return;
                };
                thread.messages.as_ref()
            }
            None if page.source == Some(chat) => page.active_messages.as_ref(),
            _ => return,
        };
        let rights = self.deletion_scopes().value().for_chat(chat);
        if !message_ids.iter().all(|id| {
            rows.iter()
                .find(|row| row.id == *id)
                .is_some_and(|row| rights.permits(chat, audience, row))
        }) {
            return;
        }
        let command = match audience {
            HistoryDeleteAudience::SelfOnly => {
                ClientCommand::DeleteMessagesForMe { chat, message_ids }
            }
            HistoryDeleteAudience::Everyone => match message_ids.as_slice() {
                [single] => ClientCommand::DeleteMessage {
                    chat,
                    message_id: *single,
                },
                _ => ClientCommand::DeleteMessages { chat, message_ids },
            },
        };
        self.telegram.dispatch(command);
    }

    pub(crate) fn on_refresh_fact_check(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::RefreshFactCheck { chat, message_id });
    }

    pub(crate) fn reactions(&self) -> StateFlow<crate::data::ReactionsSlice> {
        self.telegram.reactions()
    }

    pub(crate) fn on_toggle_reaction(
        &self,
        chat: ChatId,
        message_id: i64,
        reaction: crangram_client::ReactionKind,
    ) {
        self.telegram.dispatch(ClientCommand::ToggleReaction {
            chat,
            message_id,
            reaction,
        });
    }

    pub(crate) fn on_load_reaction_catalog(&self) {
        self.telegram.dispatch(ClientCommand::LoadReactionCatalog);
    }

    pub(crate) fn on_load_message_reactions(
        &self,
        chat: ChatId,
        message_id: i64,
        filter: Option<crangram_client::ReactionKind>,
        offset: Option<String>,
    ) {
        self.telegram.dispatch(ClientCommand::LoadMessageReactions {
            chat,
            message_id,
            filter,
            offset,
        });
    }

    pub(crate) fn on_clear_message_reactions(&self) {
        self.telegram.dispatch(ClientCommand::ClearMessageReactions);
    }

    pub(crate) fn on_vote_poll(&self, chat: ChatId, message_id: i64, options: Vec<Vec<u8>>) {
        self.telegram.dispatch(ClientCommand::VotePoll {
            chat,
            message_id,
            options,
        });
    }

    pub(crate) fn file_accounts(&self) -> StateFlow<crangram_client::AccountsState> {
        self.telegram.accounts()
    }

    pub(crate) fn file_access(&self) -> Option<crate::data::PickerAccess> {
        crate::data::PickerAccess::capture(&self.telegram)
    }

    pub(crate) fn file_access_current(&self, access: &crate::data::PickerAccess) -> bool {
        access.current(&self.telegram)
    }

    pub(crate) fn file_unlocked(&self, access: &crate::data::PickerAccess) -> bool {
        access.unlocked(&self.telegram)
    }

    pub(crate) fn on_create_poll(&self, draft: crangram_client::PollDraft) -> bool {
        self.telegram
            .dispatch_with_feedback(ClientCommand::CreatePoll(Box::new(draft)))
            == DispatchFeedback::Handled
    }

    pub(crate) fn on_add_poll_answer(&self, chat: ChatId, message_id: i64, text: String) {
        self.telegram.dispatch(ClientCommand::AddPollAnswer {
            chat,
            message_id,
            text,
        });
    }

    pub(crate) fn on_send_contact(&self, draft: crangram_client::ContactShareDraft) {
        self.telegram.dispatch(ClientCommand::SendContact(draft));
    }

    pub(crate) fn venue_search(&self) -> StateFlow<Arc<crangram_client::VenueSearchState>> {
        self.telegram.venue_search()
    }

    pub(crate) fn on_send_location(&self, draft: crangram_client::LocationShareDraft) {
        self.telegram.dispatch(ClientCommand::SendLocation(draft));
    }

    pub(crate) fn on_send_venue(&self, draft: crangram_client::VenueShareDraft) {
        self.telegram.dispatch(ClientCommand::SendVenue(draft));
    }

    pub(crate) fn on_search_nearby_venues(&self, chat: ChatId, lat: f64, lon: f64, query: String) {
        self.telegram.dispatch(ClientCommand::SearchNearbyVenues {
            chat,
            lat,
            lon,
            query,
        });
    }

    pub(crate) fn on_clear_venue_search(&self) {
        self.telegram.dispatch(ClientCommand::ClearVenueSearch);
    }

    pub(crate) fn device_locations(&self) -> StateFlow<crangram_client::client::DeviceLocations> {
        self.telegram.device_locations()
    }

    pub(crate) fn on_update_live_location(
        &self,
        account: crangram_client::AccountKey,
        chat: ChatId,
        message_id: i64,
        action: crangram_client::LiveLocationAction,
    ) {
        self.telegram.dispatch(ClientCommand::UpdateLiveLocation {
            account,
            chat,
            message_id,
            action,
        });
    }

    pub(crate) fn on_accept_suggested_profile_photo(
        &self,
        chat: ChatId,
        message_id: i64,
        photo_id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
    ) {
        self.telegram
            .dispatch(ClientCommand::AcceptSuggestedProfilePhoto {
                chat,
                message_id,
                photo_id,
                access_hash,
                file_reference,
            });
    }

    pub(crate) fn on_close_poll(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::ClosePoll { chat, message_id });
    }

    pub(crate) fn on_refresh_poll_results(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::RefreshPollResults { chat, message_id });
    }

    pub(crate) fn on_open_poll_voters(
        &self,
        chat: ChatId,
        message_id: i64,
        option: Option<Vec<u8>>,
    ) {
        self.telegram.dispatch(ClientCommand::OpenPollVoters {
            chat,
            message_id,
            option,
        });
    }

    pub(crate) fn on_create_checklist(&self, draft: crangram_client::ChecklistDraft) {
        self.telegram
            .dispatch(ClientCommand::CreateChecklist(draft));
    }

    pub(crate) fn on_complete_checklist_item(&self, chat: ChatId, message_id: i64, item_id: i32) {
        self.telegram.dispatch(ClientCommand::ToggleChecklistItem {
            chat,
            message_id,
            item_id,
            completed: true,
        });
    }

    pub(crate) fn on_uncomplete_checklist_item(&self, chat: ChatId, message_id: i64, item_id: i32) {
        self.telegram.dispatch(ClientCommand::ToggleChecklistItem {
            chat,
            message_id,
            item_id,
            completed: false,
        });
    }

    pub(crate) fn on_append_checklist_items(
        &self,
        chat: ChatId,
        message_id: i64,
        items: Vec<String>,
    ) {
        self.telegram.dispatch(ClientCommand::AppendChecklistItems {
            chat,
            message_id,
            items,
        });
    }

    pub(crate) fn on_edit_checklist(&self, draft: crangram_client::ChecklistEditDraft) {
        self.telegram.dispatch(ClientCommand::EditChecklist(draft));
    }

    pub(crate) fn send_as(&self) -> StateFlow<Option<crangram_client::SendAsState>> {
        self.telegram.send_as()
    }

    pub(crate) fn on_select_send_as(&self, chat: ChatId, peer: ChatId) {
        self.telegram
            .dispatch(ClientCommand::SelectSendAs { chat, peer });
    }

    pub(crate) fn on_refresh_send_as(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::RefreshSendAs(chat));
    }

    pub(crate) fn on_open_instant_view(&self, url: String, page_id: Option<i64>) {
        self.telegram.dispatch(ClientCommand::OpenInstantView {
            url,
            page_id,
            anchor: None,
        });
    }

    pub(crate) fn on_toggle_mute(&self, chat: ChatId) {
        let currently_muted = self
            .ui_state
            .value()
            .dialog
            .as_ref()
            .is_some_and(|d| d.muted);
        self.telegram.dispatch(ClientCommand::MuteDialog {
            chat,
            muted: !currently_muted,
        });
    }

    pub(crate) fn transcribe_translate(
        &self,
    ) -> StateFlow<crangram_client::TranscribeTranslateState> {
        self.telegram.transcribe_translate()
    }

    pub(crate) fn on_transcribe_audio(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::TranscribeAudio { chat, message_id });
    }

    pub(crate) fn on_rate_transcription(
        &self,
        chat: ChatId,
        message_id: i64,
        rating: crangram_client::TranscriptionRating,
    ) {
        self.telegram.dispatch(ClientCommand::RateTranscription {
            chat,
            message_id,
            rating,
        });
    }

    pub(crate) fn on_dismiss_transcription(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DismissTranscription { chat, message_id });
    }

    pub(crate) fn on_translate_message(
        &self,
        chat: ChatId,
        message_id: i64,
        to_lang: Option<String>,
    ) {
        self.telegram.dispatch(ClientCommand::TranslateMessage {
            chat,
            message_id,
            to_lang,
        });
    }

    pub(crate) fn on_dismiss_translation(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DismissMessageTranslation { chat, message_id });
    }

    pub(crate) fn on_toggle_peer_translations(
        &self,
        chat: ChatId,
        action: crangram_client::PeerTranslationAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::TogglePeerTranslations { chat, action });
    }

    pub(crate) fn on_set_chat_auto_translate(
        &self,
        chat: ChatId,
        mode: crangram_client::ChatAutoTranslateMode,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetChatAutoTranslate { chat, mode });
    }

    pub(crate) fn on_translate_chat_messages(&self, chat: ChatId, message_ids: Vec<i64>) {
        if message_ids.is_empty() {
            return;
        }
        self.telegram
            .dispatch(ClientCommand::TranslateChatMessages {
                chat,
                message_ids,
                to_lang: None,
            });
    }

    pub(crate) fn on_search_tag(&self, tag: String) {
        if self.discussion_target.is_some() && !self.is_comment_thread() {
            self.messages.send(AppEvent::SearchQuery(tag));
            return;
        }
        if !self.is_comment_thread() && self.telegram.active_chat().value() != Some(self.chat) {
            return;
        }
        self.pending_tag.set(Some(tag.clone()));
        self.on_open_search(self.chat);
        self.on_search_filters(self.chat, tag, SearchFilters::default());
    }

    pub(crate) fn pending_tag(&self) -> StateFlow<Option<String>> {
        self.pending_tag.as_state_flow()
    }

    pub(crate) fn on_tag_shown(&self, tag: &str) {
        if self.pending_tag.value().as_deref() == Some(tag) {
            self.pending_tag.set(None);
        }
    }

    pub(crate) fn on_open_telegram_link(&self, link: String) {
        self.messages.open_link(&self.telegram, link);
    }

    pub(crate) fn on_prompt_mini_app(&self, request: crangram_client::MiniAppLaunchRequest) {
        self.telegram
            .dispatch(ClientCommand::PromptMiniAppLaunch(request));
    }

    pub(crate) fn expression_picker(&self) -> StateFlow<Arc<ExpressionPickerState>> {
        self.telegram.expression_picker()
    }

    pub(crate) fn emoji_suggestions(
        &self,
    ) -> StateFlow<Arc<crangram_client::EmojiSuggestionsState>> {
        self.telegram.emoji_suggestions()
    }

    pub(crate) fn on_load_emoji_suggestions_catalog(&self, lang_codes: Vec<String>) {
        self.telegram
            .dispatch(ClientCommand::LoadEmojiSuggestionsCatalog { lang_codes });
    }

    pub(crate) fn on_select_emoji_suggestion_language(&self, lang_code: String) {
        self.telegram
            .dispatch(ClientCommand::SelectEmojiSuggestionLanguage { lang_code });
    }

    pub(crate) fn on_search_emoji_and_stickers(&self, query: String) {
        self.telegram
            .dispatch(ClientCommand::SearchEmojiAndStickers { query });
    }

    pub(crate) fn on_select_emoji_category(
        &self,
        kind: crangram_client::EmojiSuggestionCategoryKind,
        title: String,
    ) {
        self.telegram
            .dispatch(ClientCommand::SelectEmojiCategory { kind, title });
    }

    pub(crate) fn on_clear_emoji_suggestions_filter(&self) {
        self.telegram
            .dispatch(ClientCommand::ClearEmojiSuggestionsFilter);
    }

    pub(crate) fn bot_chat(&self) -> StateFlow<Arc<crangram_client::BotChatState>> {
        self.telegram.bot_chat()
    }

    pub(crate) fn bot_inline_keyboards(
        &self,
    ) -> StateFlow<Arc<[(i64, crangram_client::MessageInlineKeyboard)]>> {
        self.telegram.bot_inline_keyboards()
    }

    pub(crate) fn rich_documents(&self) -> StateFlow<Arc<crangram_client::RichDocumentsState>> {
        self.telegram.rich_documents()
    }

    pub(crate) fn on_open_rich_document(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenRichDocument { chat, message_id });
    }

    pub(crate) fn on_open_rich_composer(&self, chat: ChatId, edit_message_id: Option<i64>) {
        self.telegram.dispatch(ClientCommand::OpenRichComposer {
            chat,
            edit_message_id,
        });
    }

    pub(crate) fn on_open_album_composer(&self, chat: ChatId) {
        let (target, options) = self.attachment(chat, AttachmentKind::Media);
        let reply = options.reply;
        let command = match target {
            AttachmentTarget::Chat(target) => ClientCommand::ComposeAlbum {
                target,
                reply: reply.map(crangram_client::DraftReply::Local),
            },
            AttachmentTarget::Quoted(target, selection) => ClientCommand::ComposeAlbum {
                target,
                reply: Some(crangram_client::DraftReply::External(selection)),
            },
            AttachmentTarget::Discussion(thread) => {
                ClientCommand::Discussion(thread, DiscussionAction::OpenAlbum { reply })
            }
            _ => return,
        };
        self.telegram.dispatch(command);
    }

    pub(crate) fn on_start_bot(
        &self,
        bot_user_id: i64,
        bot_access_hash: i64,
        chat: ChatId,
        start_param: String,
    ) {
        self.telegram.dispatch(ClientCommand::StartBot {
            bot_user_id,
            bot_access_hash,
            chat,
            start_param,
        });
    }

    pub(crate) fn on_invoke_inline_callback(&self, chat: ChatId, message_id: i64, data: Vec<u8>) {
        self.telegram.dispatch(ClientCommand::InvokeInlineCallback {
            chat,
            message_id,
            data,
            is_game: false,
        });
    }

    pub(crate) fn on_invoke_inline_game(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenBotGame { chat, message_id });
    }

    pub(crate) fn on_request_bot_url_auth(&self, target: crangram_client::UrlAuthTarget) {
        self.telegram
            .dispatch(ClientCommand::RequestBotUrlAuth(target));
    }

    pub(crate) fn on_open_bot_requested_peer_picker(
        &self,
        request: crangram_client::RequestedPeerRequest,
    ) {
        self.telegram
            .dispatch(ClientCommand::OpenBotRequestedPeerPicker(request));
    }

    pub(crate) fn can_review_post(&self, chat: ChatId) -> bool {
        matches!(chat, ChatId::User(_) | ChatId::Channel(_))
            && self.chat == chat
            && self.active_chat() == Some(chat)
    }

    pub(crate) fn can_check_giveaway(&self, chat: ChatId, source: i64) -> bool {
        self.discussion_target.is_none()
            && matches!(chat, ChatId::Channel(_))
            && self.can_review_post(chat)
            && source > 0
    }

    pub(crate) fn on_review_giveaway_gift(&self, source: i64) {
        if self.can_check_giveaway(self.chat, source) {
            self.telegram.dispatch(ClientCommand::ReviewGiveawayGift {
                chat: self.chat,
                source,
            });
        }
    }

    pub(crate) fn on_check_giveaway(&self, source: i64) {
        if self.can_check_giveaway(self.chat, source) {
            self.telegram.dispatch(ClientCommand::CheckGiveaway {
                chat: self.chat,
                source,
            });
        }
    }

    pub(crate) fn on_load_invoice_photo(&self, chat: ChatId, source: i64) {
        if self.chat == chat && self.active_chat() == Some(chat) && source > 0 {
            self.telegram
                .dispatch(ClientCommand::LoadInvoicePhoto { chat, source });
        }
    }

    pub(crate) fn on_review_invoice(&self, source: i64) {
        self.telegram.dispatch(ClientCommand::ReviewInvoice {
            chat: self.chat,
            source,
        });
    }

    pub(crate) fn on_check_order(&self, session: u64, details: crangram_client::OrderDetails) {
        self.telegram
            .dispatch(ClientCommand::CheckOrder { session, details });
    }

    pub(crate) fn on_choose_shipping(&self, session: u64, id: String) {
        self.telegram
            .dispatch(ClientCommand::ChooseShipping { session, id });
    }

    pub(crate) fn on_edit_order(&self, session: u64) {
        self.telegram.dispatch(ClientCommand::EditOrder(session));
    }

    pub(crate) fn on_payment_gateway(&self, session: u64, action: crangram_client::GatewayAction) {
        self.telegram
            .dispatch(ClientCommand::PaymentGateway { session, action });
    }

    pub(crate) fn on_review_saved_payment(&self, session: u64) {
        self.telegram
            .dispatch(ClientCommand::ReviewSavedPayment(session));
    }

    pub(crate) fn on_select_saved_payment(&self, session: u64, method: usize) {
        self.telegram
            .dispatch(ClientCommand::SelectSavedPayment { session, method });
    }

    pub(crate) fn on_confirm_saved_payment(
        &self,
        session: u64,
        password: crangram_client::SensitiveText,
    ) {
        self.telegram
            .dispatch(ClientCommand::ConfirmSavedPayment { session, password });
    }

    pub(crate) fn on_review_star_payment(&self, session: u64) {
        self.telegram
            .dispatch(ClientCommand::ReviewStarPayment(session));
    }

    pub(crate) fn on_confirm_star_payment(&self, session: u64) {
        self.telegram
            .dispatch(ClientCommand::ConfirmStarPayment(session));
    }

    pub(crate) fn on_acknowledge_giveaway_payment(&self, session: u64, order: i64) {
        self.telegram
            .dispatch(ClientCommand::AcknowledgeGiveawayPayment { session, order });
    }

    pub(crate) fn on_close_checkout(&self, session: u64) {
        self.telegram
            .dispatch(ClientCommand::CloseCheckout(session));
    }

    pub(crate) fn on_open_receipt(&self, chat: ChatId, source: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenPaymentReceipt { chat, source });
    }

    pub(crate) fn on_contact_seller(&self, bot_id: i64) {
        self.on_close_receipt();
        self.telegram
            .dispatch(ClientCommand::OpenChat(Some(ChatId::User(bot_id))));
    }

    pub(crate) fn on_close_receipt(&self) {
        self.telegram.dispatch(ClientCommand::ClosePaymentReceipt);
    }

    pub(crate) fn on_dismiss_bot_callback_feedback(&self) {
        self.telegram
            .dispatch(ClientCommand::DismissBotCallbackFeedback);
    }

    pub(crate) fn on_dismiss_reply_keyboard(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::DismissReplyKeyboard { chat });
    }

    pub(crate) fn on_query_inline_bot(
        &self,
        chat: ChatId,
        bot_username: String,
        query: String,
        offset: String,
    ) {
        self.telegram.dispatch(ClientCommand::QueryInlineBot {
            chat,
            bot_username,
            query,
            offset,
        });
    }

    pub(crate) fn on_send_inline_bot_result(&self, chat: ChatId, query_id: i64, result_id: String) {
        let reply_to_id = match self.composer_mode.value() {
            ComposerMode::Reply { message_id, .. } => Some(message_id),
            _ => None,
        };
        if reply_to_id.is_some() {
            self.composer_mode.set(ComposerMode::Normal);
        }
        self.telegram.dispatch(ClientCommand::SendInlineBotResult {
            chat,
            query_id,
            result_id,
            reply_to_id,
        });
    }

    pub(crate) fn on_clear_inline_bot_query(&self) {
        self.telegram.dispatch(ClientCommand::ClearInlineBotQuery);
    }

    pub(crate) fn sticker_gif_catalog(
        &self,
    ) -> StateFlow<Arc<crangram_client::StickerGifCatalogState>> {
        self.telegram.sticker_gif_catalog()
    }

    pub(crate) fn on_load_sticker_sets(&self) {
        self.telegram.dispatch(ClientCommand::LoadStickerSets);
        self.telegram
            .dispatch(ClientCommand::LoadFavedAndRecentStickers);
    }

    pub(crate) fn on_fave_sticker(
        &self,
        doc_id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
        action: crangram_client::StickerFavoriteAction,
    ) {
        self.telegram.dispatch(ClientCommand::FaveSticker {
            doc_id,
            access_hash,
            file_reference,
            action,
        });
    }

    pub(crate) fn on_clear_recent_stickers(&self) {
        self.telegram.dispatch(ClientCommand::ClearRecentStickers);
    }

    pub(crate) fn on_load_featured_stickers(&self) {
        self.telegram.dispatch(ClientCommand::LoadFeaturedStickers);
    }

    pub(crate) fn on_search_sticker_sets(&self, query: String) {
        self.telegram
            .dispatch(ClientCommand::SearchStickerSets(query));
    }

    pub(crate) fn on_install_sticker_set(&self, set_id: i64, access_hash: i64, short_name: String) {
        self.telegram.dispatch(ClientCommand::InstallStickerSet {
            set_id,
            access_hash,
            short_name,
        });
    }

    pub(crate) fn on_uninstall_sticker_set(&self, set_id: i64, access_hash: i64) {
        self.telegram.dispatch(ClientCommand::UninstallStickerSet {
            set_id,
            access_hash,
        });
    }

    pub(crate) fn on_move_sticker_set(
        &self,
        set_id: i64,
        direction: crangram_client::StickerSetMove,
    ) {
        self.telegram
            .dispatch(ClientCommand::MoveStickerSet { set_id, direction });
    }

    pub(crate) fn on_create_sticker_pack(&self, draft: crangram_client::CreateStickerPackDraft) {
        self.telegram
            .dispatch(ClientCommand::CreateStickerPack(draft));
    }

    pub(crate) fn on_save_gif(
        &self,
        doc_id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
        action: crangram_client::GifSaveAction,
    ) {
        self.telegram.dispatch(ClientCommand::SaveGif {
            doc_id,
            access_hash,
            file_reference,
            action,
        });
    }

    pub(crate) fn on_search_gifs(&self, chat: ChatId, query: String, offset: String) {
        self.telegram.dispatch(ClientCommand::SearchGifs {
            chat,
            query,
            offset,
        });
    }

    pub(crate) fn on_send_inline_gif(&self, chat: ChatId, query_id: i64, result_id: String) {
        let reply_to_id = match self.composer_mode.value() {
            ComposerMode::Reply { message_id, .. } => Some(message_id),
            _ => None,
        };
        if reply_to_id.is_some() {
            self.composer_mode.set(ComposerMode::Normal);
        }
        self.telegram.dispatch(ClientCommand::SendInlineGif {
            chat,
            query_id,
            result_id,
            reply_to_id,
        });
    }

    pub(crate) fn on_select_sticker_set(&self, set_id: i64, access_hash: i64) {
        self.telegram.dispatch(ClientCommand::SelectStickerSet {
            set_id,
            access_hash,
        });
    }

    pub(crate) fn on_load_saved_gifs(&self) {
        self.telegram.dispatch(ClientCommand::LoadSavedGifs);
    }

    pub(crate) fn on_send_existing_document(
        &self,
        chat: ChatId,
        doc_id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
    ) {
        let reply_to_id = match self.composer_mode.value() {
            ComposerMode::Reply { message_id, .. } => Some(message_id),
            _ => None,
        };
        if reply_to_id.is_some() {
            self.composer_mode.set(ComposerMode::Normal);
        }
        if let Some(target) = self.discussion_target {
            self.telegram.dispatch(ClientCommand::Discussion(
                target,
                DiscussionAction::SendExistingDocument {
                    doc_id,
                    access_hash,
                    file_reference,
                    reply_to_id,
                },
            ));
            return;
        }
        self.telegram.dispatch(ClientCommand::SendExistingDocument {
            chat,
            doc_id,
            access_hash,
            file_reference,
            reply_to_id,
        });
    }

    pub(crate) fn on_load_message_read_by(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::LoadMessageReadBy { chat, message_id });
    }

    pub(crate) fn on_clear_message_read_by(&self) {
        self.telegram.dispatch(ClientCommand::ClearMessageReadBy);
    }

    pub(crate) fn calendar(&self, scope: MainScope, chat: ChatId) -> super::CalendarViewModel {
        let topic = self.telegram.messages().value().active_forum_topic_id;
        super::CalendarViewModel::new(
            scope,
            crangram_client::CalendarSource::History(chat, topic),
            self.telegram.clone(),
        )
    }

    pub(crate) fn history_calendar(&self) -> StateFlow<Option<crangram_client::HistoryDay>> {
        self.history_calendar.as_state_flow()
    }

    pub(crate) fn on_history_calendar(&self, day: Option<crangram_client::HistoryDay>) {
        self.history_calendar.set(day);
    }

    pub(crate) fn on_open_history_calendar(&self) {
        self.on_history_calendar(crangram_client::HistoryDay::from_unix_seconds(
            schedule_now(),
        ));
    }

    pub(crate) fn on_jump_to_day(&self, chat: ChatId, day: crangram_client::HistoryDay) {
        self.on_close_search(chat);
        self.on_history_calendar(None);
        self.telegram
            .dispatch(ClientCommand::JumpToDate { chat, day });
    }

    pub(crate) fn forum_page(&self) -> StateFlow<ForumPage> {
        self.forum_page.as_state_flow()
    }

    pub(crate) fn pinned_list_open(&self) -> StateFlow<bool> {
        self.pinned_list_open.as_state_flow()
    }

    pub(crate) fn on_open_pinned_list(&self, chat: ChatId) {
        self.on_close_search(chat);
        self.on_history_calendar(None);
        self.pinned_list_open.set(true);
        let pinned_state = &self.telegram.messages().value().pinned_list;
        if matches!(
            pinned_state.phase,
            crangram_client::SearchPhase::Failed | crangram_client::SearchPhase::Offline
        ) {
            self.on_refresh_pinned_messages(chat);
        }
    }

    pub(crate) fn on_close_pinned_list(&self) {
        self.pinned_list_open.set(false);
    }

    pub(crate) fn on_show_topics(&self, chat: ChatId) {
        self.on_close_search(chat);
        self.on_history_calendar(None);
        self.on_close_pinned_list();
        self.telegram
            .dispatch(ClientCommand::CancelHistoryJump(chat));
        self.forum_page.set(ForumPage::Topics);
        self.telegram
            .dispatch(ClientCommand::RefreshForumTopics(chat));
    }

    pub(crate) fn on_load_more_topics(&self, chat: ChatId, expected: crangram_client::ForumPaging) {
        // A navigation transition can show two copies of the pane. Only the
        // first one can start the page that is still current in the repository.
        if self.forum_page.value() == ForumPage::Topics
            && self.telegram.active_chat().value() == Some(chat)
            && self.telegram.messages().value().forum_paging == expected
        {
            self.telegram
                .dispatch(ClientCommand::LoadMoreForumTopics(chat));
        }
    }

    pub(crate) fn on_show_messages(&self) {
        self.forum_page.set(ForumPage::Messages);
    }

    pub(crate) fn topic_link(&self, chat: ChatId, topic_id: i32) -> Option<String> {
        let state = self.ui_state.value();
        if state.active_chat != Some(chat)
            || !state
                .messages
                .forum_topics
                .iter()
                .any(|topic| topic.id == topic_id)
        {
            return None;
        }
        let name = state
            .dialog
            .as_ref()
            .filter(|dialog| dialog.id == chat)
            .and_then(|dialog| dialog.username.as_deref());
        crangram_client::TelegramDeepLink::forum_topic_url(chat, name, topic_id)
    }

    pub(crate) fn topic_alerts(&self) -> StateFlow<crangram_client::NotifySettingsState> {
        self.telegram.notify_settings()
    }

    pub(crate) fn on_open_topic_alerts(&self) {
        let state = self.telegram.notify_settings().value();
        if !state.ringtones_loaded && !state.ringtones_loading {
            self.telegram.dispatch(ClientCommand::LoadSavedRingtones);
        }
    }

    pub(crate) fn on_topic_action(
        &self,
        chat: ChatId,
        topic_id: i32,
        action: crangram_client::TopicAction,
    ) {
        self.telegram.dispatch(ClientCommand::TopicAction {
            chat,
            topic_id,
            action,
        });
    }

    pub(crate) fn on_create_forum_topic(&self, draft: crangram_client::CreateTopicDraft) {
        self.telegram
            .dispatch(ClientCommand::CreateForumTopic(draft));
    }

    pub(crate) fn on_edit_forum_topic(&self, draft: crangram_client::EditTopicDraft) {
        self.telegram.dispatch(ClientCommand::EditForumTopic(draft));
    }

    pub(crate) fn on_pin_forum_topic(
        &self,
        chat: ChatId,
        topic_id: i32,
        action: crangram_client::TopicPinAction,
    ) {
        self.telegram.dispatch(ClientCommand::PinForumTopic {
            chat,
            topic_id,
            action,
        });
    }

    pub(crate) fn on_move_pinned_forum_topic(
        &self,
        chat: ChatId,
        topic_id: i32,
        direction: crangram_client::PinnedTopicMove,
    ) {
        self.telegram.dispatch(ClientCommand::MovePinnedForumTopic {
            chat,
            topic_id,
            direction,
        });
    }

    pub(crate) fn on_delete_forum_topic(&self, chat: ChatId, topic_id: i32) {
        self.telegram
            .dispatch(ClientCommand::DeleteForumTopic { chat, topic_id });
    }

    pub(crate) fn on_select_forum_topic(&self, chat: ChatId, topic_id: Option<i32>) {
        self.forum_page.set(ForumPage::Messages);
        if self.ui_state.value().draft_target(chat).topic_id != topic_id {
            self.links.cancel_edit();
            self.composer_mode.set(ComposerMode::Normal);
            self.on_clear_pasted_rich();
            self.delivery_mode.set(SendDeliveryMode::Normal);
        }
        self.telegram
            .dispatch(ClientCommand::SelectForumTopic { chat, topic_id });
    }

    pub(crate) fn on_retry_history(&self) {
        self.telegram.dispatch(ClientCommand::RetryHistory);
    }

    pub(crate) fn on_dismiss_history_error(&self) {
        self.telegram.dispatch(ClientCommand::DismissHistoryError);
    }

    pub(crate) fn on_load_older(&self) {
        if let Some(target) = self.discussion_target {
            self.telegram
                .dispatch(ClientCommand::Discussion(target, DiscussionAction::Older));
            return;
        }
        self.telegram.dispatch(ClientCommand::LoadOlderHistory);
    }

    pub(crate) fn on_open_paid_photo(&self, request: crangram_client::PaidPhoto) {
        self.telegram
            .dispatch(ClientCommand::OpenPaidPhoto(request));
    }

    pub(crate) fn on_close_paid_photo(&self, request: crangram_client::PaidPhoto) {
        self.telegram
            .dispatch(ClientCommand::ClosePaidPhoto(request));
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_paid_video(
        &self,
        item: crangram_client::PaidItem,
        stream: crangram_client::MediaStream,
    ) {
        self.telegram
            .dispatch(ClientCommand::PlayPaidVideo { item, stream });
    }

    pub(crate) fn on_paid_previews_visible(&self, visible: Vec<i64>) {
        self.telegram.dispatch(ClientCommand::RefreshPaidPreviews {
            chat: self.chat,
            visible,
        });
    }

    pub(crate) fn on_mark_read(&self, chat: ChatId, max_id: i64) {
        self.telegram
            .dispatch(ClientCommand::MarkRead { chat, max_id });
    }

    pub(crate) fn on_resolve_draft(
        &self,
        draft: Arc<crangram_client::client::DraftConflict>,
        current: String,
        choice: crangram_client::client::DraftChoice,
    ) {
        self.telegram.dispatch(ClientCommand::ResolveDraft {
            draft,
            current,
            choice,
        });
    }

    pub(crate) fn on_retry_draft(&self, target: DraftTarget, text: String) {
        self.telegram
            .dispatch(ClientCommand::RetryDraft { target, text });
    }

    pub(crate) fn on_save_draft(&self, target: DraftTarget, text: String) {
        self.telegram.dispatch(target.command(text));
    }

    pub(crate) fn on_start_voice_recording(&self) {
        self.telegram.dispatch(ClientCommand::StartVoiceRecording);
    }

    pub(crate) fn on_cancel_voice_recording(&self) {
        self.voice_expiry.set(EphemeralMediaMode::Standard);
        self.telegram.dispatch(ClientCommand::CancelVoiceRecording);
    }

    pub(crate) fn foreground_visits(&self) -> Option<StateFlow<(u64, bool)>> {
        self.telegram.app_lock().map(|gate| gate.visits())
    }

    pub(crate) fn on_lock_voice_recording(&self) {
        self.telegram.dispatch(ClientCommand::LockVoiceRecording);
    }

    pub(crate) fn on_pause_voice_recording(&self) {
        self.telegram.dispatch(ClientCommand::PauseVoiceRecording);
    }

    pub(crate) fn on_resume_voice_recording(&self) {
        self.telegram.dispatch(ClientCommand::ResumeVoiceRecording);
    }

    pub(crate) fn on_toggle_voice_recording_preview(&self) {
        self.telegram
            .dispatch(ClientCommand::ToggleVoiceRecordingPreview);
    }

    pub(crate) fn on_seek_voice_recording_preview(&self, fraction: f32) {
        self.telegram
            .dispatch(ClientCommand::SeekVoiceRecordingPreview { fraction });
    }

    pub(crate) fn on_reset_voice_recording_trim(&self) {
        self.telegram
            .dispatch(ClientCommand::ResetVoiceRecordingTrim);
    }

    pub(crate) fn on_set_voice_recording_trim(&self, start: f32, end: f32) {
        self.telegram
            .dispatch(ClientCommand::SetVoiceRecordingTrim { start, end });
    }

    pub(crate) fn topic_view(&self) -> StateFlow<TopicView> {
        self.topic_view.as_state_flow()
    }

    pub(crate) fn on_view_topics(&self, view: TopicView) {
        self.topic_view.set(view);
    }

    pub(crate) fn topic_layouts_open(&self) -> StateFlow<bool> {
        self.topic_layouts_open.as_state_flow()
    }

    pub(crate) fn on_open_topic_layouts(&self) {
        self.topic_layouts_open.set(true);
    }

    pub(crate) fn on_close_topic_layouts(&self) {
        self.topic_layouts_open.set(false);
    }

    pub(crate) fn on_set_forum_topic_layout(&self, layout: crangram_client::ForumTopicLayout) {
        self.telegram
            .dispatch(ClientCommand::SetForumTopicLayout(layout));
    }

    pub(crate) fn on_toggle_private_no_forwards(
        &self,
        chat: ChatId,
        action: crate::private_no_forwards_ui::PrivateSharingAction,
        request_msg_id: Option<i32>,
    ) {
        self.telegram
            .dispatch(ClientCommand::TogglePrivateNoForwards {
                chat,
                enabled: action == crate::private_no_forwards_ui::PrivateSharingAction::Restrict,
                request_msg_id,
            });
    }

    pub(crate) fn on_assign_checklist_item(
        &self,
        chat: ChatId,
        message_id: i64,
        item_id: i32,
        assignee_name: Option<String>,
    ) {
        self.telegram.dispatch(ClientCommand::AssignChecklistItem {
            chat,
            message_id,
            item_id,
            assignee_name,
        });
    }

    pub(crate) fn on_send_checklist_item_reply(
        &self,
        chat: ChatId,
        reply_to_msg_id: i64,
        todo_item_id: i32,
        text: String,
        delivery: SendDeliveryMode,
    ) {
        self.telegram
            .dispatch(ClientCommand::SendChecklistItemReply {
                chat,
                reply_to_msg_id,
                todo_item_id,
                text,
                delivery,
            });
    }

    pub(crate) fn on_trigger_interactive_emoji(
        &self,
        chat: ChatId,
        message_id: i64,
        emoticon: String,
    ) {
        self.telegram
            .dispatch(ClientCommand::TriggerInteractiveEmoji {
                chat,
                message_id,
                emoticon,
            });
    }

    pub(crate) fn group_ephemeral(&self) -> StateFlow<Arc<crangram_client::GroupEphemeralState>> {
        self.telegram.group_ephemeral()
    }

    pub(crate) fn on_delete_temporary_ephemeral_post(
        &self,
        chat: ChatId,
        msg_id: i32,
        receiver_user_id: Option<i64>,
    ) {
        self.telegram
            .dispatch(ClientCommand::DeleteTemporaryEphemeralPost {
                chat,
                msg_id,
                receiver_user_id,
            });
    }

    pub(crate) fn on_invoke_ephemeral_callback(&self, chat: ChatId, msg_id: i32, data: Vec<u8>) {
        self.telegram
            .dispatch(ClientCommand::InvokeEphemeralCallback { chat, msg_id, data });
    }

    pub(crate) fn can_schedule_voice(&self) -> bool {
        self.discussion_target.is_none() && !self.chat.is_secret()
    }

    pub(crate) fn on_stop_and_send_voice_recording(&self, chat: ChatId) {
        let mode = self.voice_expiry.value();
        let command = if let Some(target) = self.discussion_target {
            let (_, options) = self.attachment(chat, AttachmentKind::Media);
            ClientCommand::Discussion(target, DiscussionAction::SendVoiceWithOptions(options))
        } else if mode.is_ephemeral() {
            if self.delivery_mode.value() != SendDeliveryMode::Normal
                || !matches!(self.composer_mode.value(), ComposerMode::Normal)
            {
                self.on_pause_voice_recording();
                return;
            }
            ClientCommand::StopAndSendEphemeralVoiceRecording { chat, mode }
        } else {
            let Some((destination, _)) = self.editor_target(chat) else {
                return;
            };
            ClientCommand::SendVoiceRecording {
                target: destination.draft,
                reply: destination.reply,
                delivery: destination.delivery,
            }
        };
        if self.telegram.dispatch_with_feedback(command) == DispatchFeedback::Handled {
            self.voice_expiry.set(EphemeralMediaMode::Standard);
            self.delivery_mode.set(SendDeliveryMode::Normal);
            if self.discussion_target.is_some() {
                self.composer_mode.set(ComposerMode::Normal);
            }
        }
    }

    pub(crate) fn on_seek_voice_playback(&self, chat: ChatId, message_id: i64, fraction: f32) {
        self.telegram.dispatch(ClientCommand::SeekVoicePlayback {
            chat,
            message_id,
            fraction,
        });
    }

    pub(crate) fn on_set_voice_playback_speed(&self, speed: f32) {
        self.telegram
            .dispatch(ClientCommand::SetVoicePlaybackSpeed(speed));
    }

    pub(crate) fn on_update_message_pin(
        &self,
        chat: ChatId,
        message_id: i64,
        action: MessagePinAction,
    ) {
        self.telegram.dispatch(ClientCommand::UpdateMessagePin {
            chat,
            message_id,
            action,
        });
    }

    pub(crate) fn on_refresh_pinned_messages(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::RefreshPinnedMessages { chat });
    }

    pub(crate) fn on_load_older_pinned(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadOlderPinnedMessages { chat });
    }

    pub(crate) fn on_unpin_all_messages(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::UnpinAllMessages { chat });
    }

    pub(crate) fn on_dismiss_pinned_banner(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::DismissPinnedBanner { chat });
    }

    pub(crate) fn on_restore_pinned_banner(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::RestorePinnedBanner { chat });
    }

    pub(crate) fn search_open(&self) -> StateFlow<bool> {
        self.search_open.as_state_flow()
    }

    pub(crate) fn is_comment_thread(&self) -> bool {
        self.discussion_target.is_some_and(|t| t.post_id.is_some())
    }

    pub(crate) fn on_open_search(&self, chat: ChatId) {
        if self.is_comment_thread() {
            self.search_open.set(true);
            return;
        }
        self.on_close_pinned_list();
        // Back keeps the previous topic and its draft alive. A search from
        // the topics list belongs to All messages, even after that back step.
        if self.forum_page.value() == ForumPage::Topics {
            let messages = self.telegram.messages().value();
            if messages.active_forum_topic_id.is_some() {
                self.on_select_forum_topic(chat, None);
            } else if !messages.forum_topics.is_empty()
                || messages.forum_paging != crangram_client::ForumPaging::Complete
            {
                self.on_show_messages();
            }
        }
        self.search_open.set(true);
    }

    pub(crate) fn on_thread_focus_shown(&self, chat: ChatId) {
        if self.search_open.value() {
            self.on_close_search(chat);
        } else if self.discussion_target.is_some() {
            self.request_search(chat, ChatQuery::default());
        }
    }

    pub(crate) fn on_close_search(&self, chat: ChatId) {
        if self.search_open.value() {
            self.search_open.set(false);
            self.pending_tag.set(None);
            self.applied_search.set(ChatQuery::default());
            self.request_search(chat, ChatQuery::default());
        }
    }

    pub(crate) fn on_toggle_search(&self, chat: ChatId) {
        if self.search_open.value() {
            self.on_close_search(chat);
        } else {
            self.on_open_search(chat);
        }
    }

    pub(crate) fn applied_search(&self) -> StateFlow<ChatQuery> {
        self.applied_search.as_state_flow()
    }

    pub(crate) fn account_id(&self) -> Option<ChatId> {
        self.telegram
            .profile()
            .value()
            .map(|p| ChatId::User(p.user_id))
    }

    pub(crate) fn on_find_members(&self, chat: ChatId, query: String) {
        self.telegram
            .dispatch(ClientCommand::SearchMembers { chat, query });
    }

    pub(crate) fn on_more_members(&self, chat: ChatId, query: String) {
        self.telegram
            .dispatch(ClientCommand::MoreMembers { chat, query });
    }

    pub(crate) fn on_close_members(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::CloseMemberSearch(chat));
    }

    pub(crate) fn on_search_text(&self, chat: ChatId, text: String) {
        self.on_search_filters(chat, text, self.applied_search.value().filters);
    }

    pub(crate) fn on_search_filters(&self, chat: ChatId, text: String, filters: SearchFilters) {
        let query = ChatQuery { text, filters };
        if self.search_open.value() && query != self.applied_search.value() {
            self.applied_search.set(query.clone());
            self.request_search(chat, query);
        }
    }

    fn request_search(&self, chat: ChatId, query: ChatQuery) {
        self.telegram.dispatch(match self.discussion_target {
            Some(target) => ClientCommand::Discussion(target, DiscussionAction::Search(query)),
            None => ClientCommand::SearchChatMessages { chat, query },
        });
    }

    pub(crate) fn on_retry_search(&self, chat: ChatId) {
        if self.search_open.value() {
            self.request_search(chat, self.applied_search.value());
        }
    }

    pub(crate) fn on_load_older_search_matches(&self, chat: ChatId, text: String) {
        let query = ChatQuery {
            text,
            filters: self.applied_search.value().filters,
        };
        self.telegram.dispatch(match self.discussion_target {
            Some(target) => ClientCommand::Discussion(target, DiscussionAction::MoreMatches(query)),
            None => ClientCommand::LoadOlderSearchMatches { chat, query },
        });
    }

    pub(crate) fn on_saved(&self, action: crangram_client::SavedAction) {
        self.telegram.dispatch(ClientCommand::Saved(action));
    }

    pub(crate) fn on_open_quote(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenQuotedMessage { chat, message_id });
    }

    pub(crate) fn on_jump_to_message(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::JumpToMessage { chat, message_id });
    }

    pub(crate) fn on_jump_next_unread_alert(
        &self,
        chat: ChatId,
        kind: crangram_client::UnreadAlertKind,
    ) {
        self.telegram
            .dispatch(ClientCommand::JumpNextUnreadAlert { chat, kind });
    }

    pub(crate) fn on_read_all_unread_alerts(
        &self,
        chat: ChatId,
        kind: crangram_client::UnreadAlertKind,
    ) {
        self.telegram
            .dispatch(ClientCommand::ReadAllUnreadAlerts { chat, kind });
    }

    pub(crate) fn on_jump_handled(&self, chat: ChatId, message_id: i64) {
        self.on_highlight_message(message_id);
        self.telegram
            .dispatch(ClientCommand::AcknowledgeJump { chat, message_id });
    }

    pub(crate) fn on_download_photo(&self, chat: ChatId, message_id: i64, photo_id: i64) {
        self.telegram.dispatch(ClientCommand::DownloadPhoto {
            chat,
            message_id,
            photo_id,
        });
    }

    pub(crate) fn on_download_document(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::DownloadDocument { chat, message_id });
    }

    pub(crate) fn on_stop_download(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::PauseDownload { chat, message_id });
    }

    pub(crate) fn downloads(&self) -> StateFlow<Arc<[FileProgress]>> {
        self.telegram.downloads()
    }

    pub(crate) fn on_gallery_photo(
        &self,
        chat: ChatId,
        message_id: i64,
        original: &SharedBytes,
        destination: PhotoDestination,
    ) {
        let photo = GalleryPhoto {
            chat,
            message_id,
            discussion: self.discussion_target,
            original: original.clone(),
        };
        self.telegram
            .dispatch(ClientCommand::RequestGalleryPhoto(photo, destination));
    }

    pub(crate) fn on_export_media(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::RequestExportMedia { chat, message_id });
    }

    pub(crate) fn on_start_call(
        &self,
        user_id: i64,
        access_hash: i64,
        peer_name: String,
        media: CallMedia,
    ) {
        self.telegram.dispatch(ClientCommand::StartCall {
            user_id,
            access_hash,
            peer_name,
            media,
        });
    }

    pub(crate) fn on_accept_secret_chat(&self, chat_id: i32) {
        self.telegram
            .dispatch(ClientCommand::AcceptSecretChat { chat_id });
    }

    pub(crate) fn on_decline_secret_chat(&self, chat_id: i32) {
        self.telegram
            .dispatch(ClientCommand::DiscardSecretChat { chat_id });
    }

    pub(crate) fn on_open_secret_sheet(&self) {
        self.messages.send(AppEvent::OpenSecretSheet);
    }

    pub(crate) fn on_back(&self) {
        self.messages.send(AppEvent::CloseActiveChat);
    }

    pub(crate) fn call_audio(&self) -> StateFlow<bool> {
        self.telegram.call_audio()
    }

    pub(crate) fn ephemeral_viewer(&self) -> StateFlow<Option<EphemeralMediaViewer>> {
        self.telegram.ephemeral_viewer()
    }

    pub(crate) fn ephemeral_mode(&self) -> StateFlow<EphemeralMediaMode> {
        self.ephemeral_mode.as_state_flow()
    }

    pub(crate) fn on_set_photo_expiry(&self, mode: EphemeralMediaMode) {
        self.ephemeral_mode.set(mode);
    }

    pub(crate) fn voice_expiry(&self) -> StateFlow<EphemeralMediaMode> {
        self.voice_expiry.as_state_flow()
    }

    pub(crate) fn on_toggle_ephemeral_voice_mode(&self) {
        let next = if self.voice_expiry.value().is_ephemeral() {
            EphemeralMediaMode::Standard
        } else {
            EphemeralMediaMode::ViewOnce
        };
        self.voice_expiry.set(next);
    }

    pub(crate) fn on_open_ephemeral_media(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::OpenEphemeralMedia { chat, message_id });
    }

    pub(crate) fn on_close_ephemeral_media(&self, chat: ChatId, message_id: i64) {
        if self
            .ephemeral_viewer()
            .value()
            .is_some_and(|viewer| viewer.chat == chat && viewer.message_id == message_id)
        {
            self.telegram.dispatch(ClientCommand::CloseEphemeralMedia);
        }
    }

    pub(crate) fn on_finish_ephemeral_playback(&self, chat: ChatId, message_id: i64) {
        self.telegram
            .dispatch(ClientCommand::FinishEphemeralPlayback { chat, message_id });
    }

    pub(crate) fn effects_dice_emoji(&self) -> StateFlow<Arc<EffectsDiceEmojiState>> {
        self.telegram.effects_dice_emoji()
    }

    pub(crate) fn on_load_message_effects(&self) {
        self.telegram.dispatch(ClientCommand::LoadMessageEffects);
    }

    pub(crate) fn quick_replies(
        &self,
        scope: MainScope,
        chat: ChatId,
    ) -> super::QuickRepliesViewModel {
        super::QuickRepliesViewModel::new(scope, self.telegram.clone(), Some(chat))
    }

    pub(crate) fn effect_picker(&self, scope: MainScope) -> super::EffectPickerViewModel {
        super::EffectPickerViewModel::new(scope, self.telegram.clone(), super::EffectTarget::Text)
    }

    pub(crate) fn on_select_message_effect(&self, effect_id: Option<i64>) {
        self.telegram
            .dispatch(ClientCommand::SelectMessageEffect(effect_id));
    }

    pub(crate) fn on_effect_requested(&self, id: u64) {
        if self.finished_effect.get() == Some(id)
            || self.requested_effect.replace(Some(id)) == Some(id)
        {
            return;
        }
        self.telegram
            .dispatch(ClientCommand::LoadEffectAnimation(id));
    }

    pub(crate) fn on_effect_finished(&self, id: u64) {
        if self.finished_effect.replace(Some(id)) == Some(id) {
            return;
        }
        self.telegram
            .dispatch(ClientCommand::FinishMessageEffect(id));
    }

    pub(crate) fn on_replay_message_effect(&self, chat: ChatId, message_id: i64, effect_id: i64) {
        self.telegram.dispatch(ClientCommand::ReplayMessageEffect {
            chat,
            message_id,
            effect_id,
        });
    }

    pub(crate) fn on_send_dice(&self, chat: ChatId, emoticon: String, reply_to_id: Option<i64>) {
        self.telegram.dispatch(ClientCommand::SendDice {
            chat,
            emoticon,
            reply_to_id,
        });
    }

    pub(crate) fn on_inline_emoji_visible(&self, chat: ChatId, documents: Vec<i64>) {
        self.telegram
            .dispatch(ClientCommand::LoadInlineEmoji { chat, documents });
    }

    pub(crate) fn on_load_custom_emoji_packs(&self) {
        self.telegram.dispatch(ClientCommand::LoadCustomEmojiPacks);
    }

    pub(crate) fn on_search_custom_emoji_packs(&self, query: String) {
        self.telegram
            .dispatch(ClientCommand::SearchCustomEmojiPacks { query });
    }

    pub(crate) fn on_search_custom_emoji_by_emoticon(&self, emoticon: String) {
        self.telegram
            .dispatch(ClientCommand::SearchCustomEmojiByEmoticon { emoticon });
    }

    pub(crate) fn on_install_custom_emoji_pack(
        &self,
        set_id: i64,
        access_hash: i64,
        short_name: String,
    ) {
        self.telegram
            .dispatch(ClientCommand::InstallCustomEmojiPack {
                set_id,
                access_hash,
                short_name,
            });
    }

    pub(crate) fn on_uninstall_custom_emoji_pack(&self, set_id: i64, access_hash: i64) {
        self.telegram
            .dispatch(ClientCommand::UninstallCustomEmojiPack {
                set_id,
                access_hash,
            });
    }
}

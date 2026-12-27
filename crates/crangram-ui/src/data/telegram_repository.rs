// Reactive repository bridging TelegramClient ticks and commands into fine-grained coroflow streams.

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use coroflow::{MainScope, MutableSharedFlow, MutableStateFlow, SharedFlow, StateFlow};
use crangram_client::{
    Discussion, TelegramClient,
    model::{
        AccountProfile, AppSnapshot, AuthStage, ChatId, ChatMessage, ClientCommand,
        ConnectionStatus, ContactSummary, DialogSummary, FolderTab, SecretChatInfo, VoipCallView,
    },
};

const CLIENT_TICK_INTERVAL: Duration = Duration::from_millis(33);
const EXPORT_BUFFER: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportPayload {
    pub(crate) file_name: String,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AuthSlice {
    pub(crate) auth: AuthStage,
    pub(crate) saved_api_id: Option<i32>,
    pub(crate) auth_busy: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) active_dc_id: i16,
    pub(crate) active_layer: i32,
    pub(crate) dark_theme_override: Option<bool>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DialogsSlice {
    pub(crate) folders: Vec<FolderTab>,
    pub(crate) active_folder_id: i32,
    pub(crate) dialogs: Vec<DialogSummary>,
    pub(crate) search_results: Vec<DialogSummary>,
    pub(crate) contacts: Vec<ContactSummary>,
    pub(crate) contact_search_results: Vec<ContactSummary>,
    pub(crate) has_more_dialogs: bool,
    pub(crate) dialogs_loading: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessagesSlice {
    pub(crate) has_discussion: bool,
    pub(crate) active_messages: Vec<ChatMessage>,
    pub(crate) active_secret_info: Option<SecretChatInfo>,
    pub(crate) history_loading: bool,
    pub(crate) has_more_history: bool,
    pub(crate) first_unread_id: Option<i64>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct RecordingSlice {
    pub(crate) recording_voice: bool,
    pub(crate) recording_secs: u32,
    pub(crate) recording_level: f32,
}

struct SnapshotSlices {
    auth: AuthSlice,
    connection: ConnectionStatus,
    profile: Option<AccountProfile>,
    dialogs: DialogsSlice,
    active_chat: Option<ChatId>,
    discussion: Option<Arc<Discussion>>,
    messages: MessagesSlice,
    call: Option<VoipCallView>,
    recording: RecordingSlice,
    banner: Option<String>,
    pending_export: Option<(String, Vec<u8>)>,
}

fn split_snapshot(snap: AppSnapshot) -> SnapshotSlices {
    SnapshotSlices {
        auth: AuthSlice {
            auth: snap.auth,
            saved_api_id: snap.saved_api_id,
            auth_busy: snap.auth_busy,
            auth_error: snap.auth_error,
            active_dc_id: snap.active_dc_id,
            active_layer: snap.active_layer,
            dark_theme_override: snap.dark_theme_override,
        },
        connection: snap.connection,
        profile: snap.profile,
        dialogs: DialogsSlice {
            folders: snap.folders,
            active_folder_id: snap.active_folder_id,
            dialogs: snap.dialogs,
            search_results: snap.search_results,
            contacts: snap.contacts,
            contact_search_results: snap.contact_search_results,
            has_more_dialogs: snap.has_more_dialogs,
            dialogs_loading: snap.dialogs_loading,
        },
        active_chat: snap.active_chat,
        discussion: snap.discussion,
        messages: MessagesSlice {
            has_discussion: snap.has_discussion,
            active_messages: snap.active_messages,
            active_secret_info: snap.active_secret_info,
            history_loading: snap.history_loading,
            has_more_history: snap.has_more_history,
            first_unread_id: snap.first_unread_id,
        },
        call: snap.active_call,
        recording: RecordingSlice {
            recording_voice: snap.recording_voice,
            recording_secs: snap.recording_secs,
            recording_level: snap.recording_level,
        },
        banner: snap.status_banner,
        pending_export: snap.pending_export,
    }
}

struct TelegramRepositoryInner {
    client: RefCell<Option<TelegramClient>>,
    auth: MutableStateFlow<AuthSlice>,
    connection: MutableStateFlow<ConnectionStatus>,
    profile: MutableStateFlow<Option<AccountProfile>>,
    dialogs: MutableStateFlow<DialogsSlice>,
    active_chat: MutableStateFlow<Option<ChatId>>,
    discussion: MutableStateFlow<Option<Arc<Discussion>>>,
    messages: MutableStateFlow<MessagesSlice>,
    call: MutableStateFlow<Option<VoipCallView>>,
    recording: MutableStateFlow<RecordingSlice>,
    banner: MutableStateFlow<Option<String>>,
    exports: MutableSharedFlow<ExportPayload>,
}

#[derive(Clone)]
pub(crate) struct TelegramRepository {
    inner: Rc<TelegramRepositoryInner>,
    #[cfg(feature = "preview")]
    observer: crate::preview::PreviewCommands,
}

impl TelegramRepository {
    pub(crate) fn live() -> Self {
        let client = TelegramClient::new();
        let initial = client.snapshot();
        Self::from_parts(Some(client), initial)
    }

    #[cfg(feature = "preview")]
    pub(crate) fn from_snapshot(
        snapshot: AppSnapshot,
        observer: crate::preview::PreviewCommands,
    ) -> Self {
        Self {
            observer,
            ..Self::from_parts(None, snapshot)
        }
    }

    fn from_parts(client: Option<TelegramClient>, initial: AppSnapshot) -> Self {
        let slices = split_snapshot(initial);
        Self {
            #[cfg(feature = "preview")]
            observer: crate::preview::PreviewCommands::default(),
            inner: Rc::new(TelegramRepositoryInner {
                client: RefCell::new(client),
                auth: MutableStateFlow::new(slices.auth),
                connection: MutableStateFlow::new(slices.connection),
                profile: MutableStateFlow::new(slices.profile),
                dialogs: MutableStateFlow::new(slices.dialogs),
                active_chat: MutableStateFlow::new(slices.active_chat),
                discussion: MutableStateFlow::new(slices.discussion),
                messages: MutableStateFlow::new(slices.messages),
                call: MutableStateFlow::new(slices.call),
                recording: MutableStateFlow::new(slices.recording),
                banner: MutableStateFlow::new(slices.banner),
                exports: MutableSharedFlow::new(0, EXPORT_BUFFER),
            }),
        }
    }

    pub(crate) fn start(&self, scope: &MainScope) {
        if self.inner.client.borrow().is_none() {
            return;
        }
        let repo = self.clone();
        scope.launch(async move {
            loop {
                coroflow::delay(CLIENT_TICK_INTERVAL).await;
                repo.tick();
            }
        });
    }

    pub(crate) fn tick(&self) {
        let next = {
            let mut guard = self.inner.client.borrow_mut();
            let Some(client) = guard.as_mut() else {
                return;
            };
            client.tick();
            client.take_dirty().then(|| client.snapshot())
        };
        if let Some(snap) = next {
            self.publish(snap);
        }
    }

    pub(crate) fn dispatch(&self, cmd: ClientCommand) {
        let snap = {
            let mut guard = self.inner.client.borrow_mut();
            let Some(client) = guard.as_mut() else {
                #[cfg(feature = "preview")]
                {
                    drop(guard);
                    self.observer.record(cmd);
                }
                return;
            };
            client.dispatch(cmd);
            client.tick();
            let _ = client.take_dirty();
            client.snapshot()
        };
        self.publish(snap);
    }

    fn publish(&self, snap: AppSnapshot) {
        let pending_export = self.publish_slices(snap);
        if let Some((file_name, bytes)) = pending_export {
            let _ = self
                .inner
                .exports
                .try_emit(ExportPayload { file_name, bytes });
            let cleared = {
                let mut guard = self.inner.client.borrow_mut();
                guard.as_mut().map(|client| {
                    client.dispatch(ClientCommand::ClearPendingExport);
                    client.tick();
                    let _ = client.take_dirty();
                    client.snapshot()
                })
            };
            if let Some(snap) = cleared {
                let _ = self.publish_slices(snap);
            }
        }
    }

    fn publish_slices(&self, snap: AppSnapshot) -> Option<(String, Vec<u8>)> {
        let next = split_snapshot(snap);
        self.inner.auth.set(next.auth);
        self.inner.connection.set(next.connection);
        self.inner.profile.set(next.profile);
        self.inner.dialogs.set(next.dialogs);
        self.inner.active_chat.set(next.active_chat);
        self.inner.messages.set(next.messages);
        self.inner.discussion.set(next.discussion);
        self.inner.call.set(next.call);
        self.inner.recording.set(next.recording);
        self.inner.banner.set(next.banner);
        next.pending_export
    }

    pub(crate) fn auth(&self) -> StateFlow<AuthSlice> {
        self.inner.auth.as_state_flow()
    }

    pub(crate) fn connection(&self) -> StateFlow<ConnectionStatus> {
        self.inner.connection.as_state_flow()
    }

    pub(crate) fn profile(&self) -> StateFlow<Option<AccountProfile>> {
        self.inner.profile.as_state_flow()
    }

    pub(crate) fn dialogs(&self) -> StateFlow<DialogsSlice> {
        self.inner.dialogs.as_state_flow()
    }

    pub(crate) fn active_chat(&self) -> StateFlow<Option<ChatId>> {
        self.inner.active_chat.as_state_flow()
    }

    pub(crate) fn discussion(&self) -> StateFlow<Option<Arc<Discussion>>> {
        self.inner.discussion.as_state_flow()
    }

    pub(crate) fn messages(&self) -> StateFlow<MessagesSlice> {
        self.inner.messages.as_state_flow()
    }

    pub(crate) fn call(&self) -> StateFlow<Option<VoipCallView>> {
        self.inner.call.as_state_flow()
    }

    pub(crate) fn recording(&self) -> StateFlow<RecordingSlice> {
        self.inner.recording.as_state_flow()
    }

    pub(crate) fn banner(&self) -> StateFlow<Option<String>> {
        self.inner.banner.as_state_flow()
    }

    pub(crate) fn exports(&self) -> SharedFlow<ExportPayload> {
        self.inner.exports.as_shared_flow()
    }
}

//! Cooperative pure-Rust Telegram client wired exclusively to Cranpose unified services.

use core::net::SocketAddr;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crangram_crypto::{SrpParams, compute_srp_proof};
use crangram_mtproto::{ConnectionConfig, DcId, Environment, RpcErrorInfo};
use crangram_secret::{
    DhConfig as SecretDhConfig, DocumentDescriptor, EncryptedMediaMeta, IncomingSecretEvent,
    PhotoDimensions, RekeyOutcome, SecretChat, SecretChatId, SecretChatState, SecretMessage,
    build_document_media, build_photo_media, build_voice_note_attribute,
};
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
    secret::{
        enums::{
            DecryptedMessageMedia as SecretDecryptedMedia, DocumentAttribute as SecretDocAttr,
        },
        types::DocumentAttributeFilename as SecretFilenameAttr,
    },
};
use crangram_voip::{
    audio::{FRAME_SAMPLES_20MS, OPUS_SAMPLE_RATE, extract_waveform_bars},
    protocol::{
        CallAction, CallEndReason, CallMedia, CallState, DhParams, OutboundDatagram,
        VOIP_MAX_LAYER, VOIP_MIN_LAYER, VoipCallSession,
    },
};
use cranpose_services::{
    BackgroundWorkLease, InboxObserver, NotifyRequest, PushPlatform, UdpSocketHandle,
    acquire_background_work, default_notifier, fill_random, observe_push_payloads, push_token,
    request_push_registration, sockets, unix_time_ms, unix_time_secs,
};
use zeroize::Zeroize;

use crate::{
    audio_bridge::{AudioMode, CallAudioBridge},
    dc_link::{DcAuthState, DcEvent, DcLink, DcLinkConfig, LinkPurpose},
    media::{
        CompletedDownload, DownloadTarget, MediaQueue, NewUpload, ReadyUpload, UploadAck,
        UploadPayload, VoicePlayer, encode_ogg_voice,
    },
    model::{
        AppSnapshot, AuthStage, ChatId, ChatMessage, ClientCommand, ConnectionStatus,
        ContactSummary, DeliveryState, DialogSummary, FolderTab, MessageAttachment,
        MessageReaction, SecretChatInfo, VoipCallView,
    },
    storage::{
        SessionRecord, cached_blob_count, clear_media_cache, clear_secrets, clear_session,
        load_secrets, load_session, save_secrets, save_session,
    },
    updates::{
        ChatRecord, SyncState, UserRecord, base64url_encode, extract_account_profile,
        extract_call_endpoints, extract_chat_message, extract_chat_record, extract_contact_summary,
        extract_dialog_summary, extract_discard_reason, extract_folder_tab, extract_typing_label,
        extract_user_record, format_time_label, message_preview,
    },
};

const QR_REFRESH_MS: u64 = 20_000;
const TTL_TICK_MS: u64 = 500;
const TYPING_EXPIRY_MS: u64 = 6_000;
const CALL_AUDIO_TARGET_BUFFER: usize = FRAME_SAMPLES_20MS * 5;
const MAX_UDP_READS_PER_TICK: usize = 32;
const INITIAL_HISTORY_LIMIT: i32 = 40;
const DIALOGS_LIMIT: i32 = 60;
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

enum PendingRpc {
    SendCode {
        phone: String,
    },
    SignIn,
    GetPasswordForLogin,
    CheckPassword,
    ExportLoginToken,
    LogOut,
    GetState,
    GetDifference,
    GetDialogs,
    GetDialogFilters,
    GetContacts,
    GetHistory {
        chat: ChatId,
    },
    SearchGlobal,
    SendText {
        chat: ChatId,
        random_id: i64,
    },
    EditMessage {
        chat: ChatId,
        message_id: i64,
        text: String,
    },
    DeleteMessage {
        chat: ChatId,
        message_id: i64,
    },
    SendReaction {
        chat: ChatId,
        message_id: i64,
        emoji: String,
    },
    SendMedia {
        chat: ChatId,
        random_id: i64,
    },
    DownloadPart {
        job_id: u64,
    },
    UploadPart {
        job_id: u64,
    },
    GetDhConfig,
    RequestEncryption {
        private_a: Box<[u8; 256]>,
        user_id: i64,
        access_hash: i64,
        g_a: Vec<u8>,
    },
    AcceptEncryption {
        chat_id: i32,
    },
    DiscardEncryption {
        chat_id: i32,
    },
    SendEncrypted {
        chat_id: i32,
        random_id: i64,
    },
    SendEncryptedService,
    SendEncryptedFile {
        chat_id: i32,
        random_id: i64,
    },
    RequestCall,
    ReceivedCall,
    AcceptCall,
    ConfirmCall,
    DiscardCall,
    SendSignalingData,
    RegisterDevice {
        token: String,
    },
}

struct ActiveCall {
    session: VoipCallSession,
    peer_name: String,
    media: CallMedia,
    call_id: Option<i64>,
    access_hash: Option<i64>,
    udp: Option<UdpSocketHandle>,
    bg_lease: Option<BackgroundWorkLease>,
    end_reason: Option<CallEndReason>,
}

/// Pure-Rust cooperative Telegram client exposing an immutable [`AppSnapshot`] for Cranpose UI.
pub struct TelegramClient {
    session: SessionRecord,
    link: DcLink,
    media_link: Option<DcLink>,
    media: MediaQueue,
    audio: CallAudioBridge,
    voice_player: VoicePlayer,
    recording_pcm: Vec<f32>,
    recording_voice: bool,
    recording_started_ms: u64,
    sync: SyncState,
    auth_stage: AuthStage,
    connection: ConnectionStatus,
    pending_phone: Option<String>,
    pending_password: Option<String>,
    pending_qr_login: bool,
    qr_refresh_at_ms: u64,
    users: HashMap<i64, UserRecord>,
    chats: HashMap<i64, ChatRecord>,
    dialogs: HashMap<i64, DialogSummary>,
    messages: HashMap<i64, Vec<ChatMessage>>,
    contacts: Vec<ContactSummary>,
    folders: Vec<FolderTab>,
    active_folder_id: i32,
    active_chat: Option<ChatId>,
    search_results: Vec<DialogSummary>,
    last_search_query: String,
    secret_chats: Vec<SecretChat>,
    secret_messages: HashMap<i32, Vec<ChatMessage>>,
    secret_expiry_ms: HashMap<(i32, i64), u64>,
    dh_config: Option<(i32, Vec<u8>, u32)>,
    pending_secret_requests: Vec<(i64, i64)>,
    pending_secret_accepts: Vec<types::EncryptedChatRequested>,
    pending_call_request: Option<(i64, i64, String, CallMedia)>,
    pending_incoming_call: Option<types::PhoneCallRequested>,
    active_call: Option<ActiveCall>,
    pending_rpcs: HashMap<i64, PendingRpc>,
    media_pending_rpcs: HashMap<i64, u64>,
    typing_labels: HashMap<i64, (String, u64)>,
    registered_push_token: Option<String>,
    incoming_push_flag: Arc<AtomicBool>,
    _push_observer: InboxObserver,
    status_banner: Option<String>,
    dark_theme_override: Option<bool>,
    last_ttl_tick_ms: u64,
    notify_counter: u64,
    dirty: bool,
    cached_snapshot: AppSnapshot,
}

impl Default for TelegramClient {
    fn default() -> Self {
        Self::new()
    }
}

impl TelegramClient {
    /// Creates a client, restoring any saved session and Secret Chats from `blob_store()`.
    #[must_use]
    pub fn new() -> Self {
        let session = load_session().ok().flatten().unwrap_or_default();
        let secret_chats = load_secrets().unwrap_or_default();
        let sync = SyncState {
            pts: session.pts,
            qts: session.qts,
            seq: session.seq,
            date: session.date,
        };
        let saved_auth = session.auth_key.map(|auth_key| DcAuthState {
            auth_key,
            server_salt: session.server_salt,
            time_offset_secs: session.time_offset_secs,
        });
        let config = DcLinkConfig {
            env: session.env,
            dc_id: session.home_dc,
            purpose: LinkPurpose::Main,
            connection: build_connection_config(session.api_id),
        };
        let mut link = DcLink::new(config, saved_auth);
        let auth_stage = if !session.has_api_credentials() {
            AuthStage::NeedsApiCredentials { env: session.env }
        } else if session.user_id.is_some() && session.auth_key.is_some() {
            link.connect_now(unix_time_ms());
            AuthStage::Authorized
        } else {
            link.connect_now(unix_time_ms());
            AuthStage::EnterPhone { env: session.env }
        };

        let incoming_push_flag = Arc::new(AtomicBool::new(false));
        let flag_clone = Arc::clone(&incoming_push_flag);
        let push_observer = observe_push_payloads(move |_payload| {
            flag_clone.store(true, Ordering::Release);
        });
        request_push_registration();

        let connection = if link.is_connecting() {
            ConnectionStatus::Connecting
        } else {
            ConnectionStatus::Disconnected
        };
        let folders = vec![FolderTab {
            id: 0,
            title: "All Chats".to_owned(),
            unread_count: 0,
        }];
        let mut client = Self {
            session,
            link,
            media_link: None,
            media: MediaQueue::new(),
            audio: CallAudioBridge::new(),
            voice_player: VoicePlayer::new(),
            recording_pcm: Vec::new(),
            recording_voice: false,
            recording_started_ms: 0,
            sync,
            auth_stage,
            connection,
            pending_phone: None,
            pending_password: None,
            pending_qr_login: false,
            qr_refresh_at_ms: 0,
            users: HashMap::new(),
            chats: HashMap::new(),
            dialogs: HashMap::new(),
            messages: HashMap::new(),
            contacts: Vec::new(),
            folders,
            active_folder_id: 0,
            active_chat: None,
            search_results: Vec::new(),
            last_search_query: String::new(),
            secret_chats,
            secret_messages: HashMap::new(),
            secret_expiry_ms: HashMap::new(),
            dh_config: None,
            pending_secret_requests: Vec::new(),
            pending_secret_accepts: Vec::new(),
            pending_call_request: None,
            pending_incoming_call: None,
            active_call: None,
            pending_rpcs: HashMap::new(),
            media_pending_rpcs: HashMap::new(),
            typing_labels: HashMap::new(),
            registered_push_token: None,
            incoming_push_flag,
            _push_observer: push_observer,
            status_banner: None,
            dark_theme_override: None,
            last_ttl_tick_ms: 0,
            notify_counter: 0,
            dirty: true,
            cached_snapshot: empty_snapshot(),
        };
        client.seed_secret_dialogs();
        client.rebuild_snapshot();
        client
    }

    /// Dispatches a user command from `crangram-ui` without blocking.
    pub fn dispatch(&mut self, cmd: ClientCommand) {
        match cmd {
            ClientCommand::SetApiCredentials {
                api_id,
                api_hash,
                env,
            } => {
                self.handle_set_api_credentials(api_id, api_hash, env);
            }
            ClientCommand::SubmitPhone { phone } => self.handle_submit_phone(phone),
            ClientCommand::SubmitCode { code } => self.handle_submit_code(code),
            ClientCommand::SubmitPassword { password } => self.handle_submit_password(password),
            ClientCommand::StartQrLogin => self.request_qr_token(),
            ClientCommand::CancelQrLogin => {
                self.pending_qr_login = false;
                self.auth_stage = AuthStage::EnterPhone {
                    env: self.session.env,
                };
                self.qr_refresh_at_ms = 0;
                self.mark_dirty();
            }
            ClientCommand::LogOut => self.handle_log_out(),
            ClientCommand::SelectFolder(folder_id) => {
                self.active_folder_id = folder_id;
                self.mark_dirty();
            }
            ClientCommand::OpenChat(chat) => self.handle_open_chat(chat),
            ClientCommand::RefreshDialogs => self.request_initial_sync(),
            ClientCommand::LoadOlderHistory => self.handle_load_older_history(),
            ClientCommand::Search(query) => self.handle_search(query),
            ClientCommand::SendText {
                chat,
                text,
                reply_to_id,
            } => {
                self.handle_send_text(chat, text, reply_to_id);
            }
            ClientCommand::EditMessage {
                chat,
                message_id,
                text,
            } => {
                self.handle_edit_message(chat, message_id, text);
            }
            ClientCommand::DeleteMessage { chat, message_id } => {
                self.handle_delete_message(chat, message_id);
            }
            ClientCommand::ToggleReaction {
                chat,
                message_id,
                emoji,
            } => {
                self.handle_toggle_reaction(chat, message_id, emoji);
            }
            ClientCommand::SendAttachment {
                chat,
                file_name,
                mime_type,
                bytes,
                caption,
            } => {
                self.handle_send_attachment(chat, file_name, mime_type, bytes, caption);
            }
            ClientCommand::StartVoiceRecording => self.handle_start_voice_recording(),
            ClientCommand::StopAndSendVoiceRecording { chat } => {
                self.handle_stop_voice_recording(chat);
            }
            ClientCommand::CancelVoiceRecording => {
                self.audio.stop_capture();
                self.recording_voice = false;
                self.recording_pcm.clear();
                self.mark_dirty();
            }
            ClientCommand::ToggleVoicePlayback { chat, message_id } => {
                self.handle_toggle_voice_playback(chat, message_id);
            }
            ClientCommand::SendTyping(chat) => self.handle_send_typing(chat),
            ClientCommand::MarkRead { chat, max_id } => self.handle_mark_read(chat, max_id),
            ClientCommand::StartSecretChat {
                user_id,
                access_hash,
            } => {
                self.handle_start_secret_chat(user_id, access_hash);
            }
            ClientCommand::SetSecretTtl {
                chat_id,
                ttl_seconds,
            } => {
                self.handle_set_secret_ttl(chat_id, ttl_seconds);
            }
            ClientCommand::RekeySecretChat { chat_id } => self.handle_rekey_secret_chat(chat_id),
            ClientCommand::DiscardSecretChat { chat_id } => {
                self.handle_discard_secret_chat(chat_id);
            }
            ClientCommand::StartCall {
                user_id,
                access_hash,
                peer_name,
                media,
            } => {
                self.handle_start_call(user_id, access_hash, peer_name, media);
            }
            ClientCommand::AcceptCall => self.handle_accept_call(),
            ClientCommand::HangupCall => self.handle_hangup_call(),
            ClientCommand::ToggleCallMute => self.handle_toggle_call_mute(),
            ClientCommand::ToggleCallSpeaker => self.handle_toggle_call_speaker(),
            ClientCommand::ClearCache => {
                let _ = clear_media_cache();
                self.status_banner = Some("Media cache cleared".to_owned());
                self.mark_dirty();
            }
            ClientCommand::SetThemeOverride(override_dark) => {
                self.dark_theme_override = override_dark;
                self.mark_dirty();
            }
            ClientCommand::DismissBanner => {
                self.status_banner = None;
                self.mark_dirty();
            }
        }
    }

    /// Cooperative non-blocking single-step pump driven by the Cranpose frame loop.
    pub fn tick(&mut self) {
        let now_ms = unix_time_ms();

        if self.incoming_push_flag.swap(false, Ordering::AcqRel)
            && matches!(self.auth_stage, AuthStage::Authorized)
            && self.link.is_ready()
        {
            self.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
        }

        if self.session.has_api_credentials() && !self.link.is_ready() && !self.link.is_connecting()
        {
            self.link.connect_now(now_ms);
        }

        let events = self.link.tick(now_ms);
        for event in events {
            self.handle_dc_event(event, now_ms);
        }
        self.tick_media_link(now_ms);

        if self.link.is_ready() {
            self.pump_media_transfers();
            self.maybe_register_push();
            if matches!(self.auth_stage, AuthStage::QrLogin { .. })
                && self.qr_refresh_at_ms > 0
                && now_ms >= self.qr_refresh_at_ms
            {
                self.request_qr_token();
            }
        }

        self.drain_completed_downloads();
        self.drain_ready_uploads();

        if self.recording_voice {
            let before = self.recording_pcm.len();
            self.audio.drain_capture(&mut self.recording_pcm);
            if self.recording_pcm.len() != before {
                self.mark_dirty();
            }
        }

        if self.voice_player.pump(&mut self.audio) {
            self.mark_dirty();
        }

        self.tick_active_call(now_ms);

        if now_ms.saturating_sub(self.last_ttl_tick_ms) >= TTL_TICK_MS {
            self.last_ttl_tick_ms = now_ms;
            self.tick_secret_ttl(now_ms);
            self.prune_typing(now_ms);
        }

        if self.dirty {
            self.rebuild_snapshot();
        }
    }

    /// Returns a cloned immutable snapshot of the current UI state.
    #[must_use]
    pub fn snapshot(&self) -> AppSnapshot {
        self.cached_snapshot.clone()
    }

    /// Returns `true` and clears the dirty flag if the snapshot changed since the last call.
    pub const fn take_dirty(&mut self) -> bool {
        let was_dirty = self.dirty;
        self.dirty = false;
        was_dirty
    }

    fn handle_set_api_credentials(&mut self, api_id: i32, api_hash: String, env: Environment) {
        if api_id <= 0 || api_hash.trim().is_empty() {
            self.status_banner = Some("Enter a valid numeric api_id and api_hash".to_owned());
            self.mark_dirty();
            return;
        }
        self.session.api_id = api_id;
        api_hash.trim().clone_into(&mut self.session.api_hash);
        self.session.env = env;
        self.session.home_dc = DcId(2);
        self.session.clear_auth();
        self.link.set_api_id(api_id);
        self.link.switch_target(env, self.session.home_dc, None);
        self.link.connect_now(unix_time_ms());
        self.auth_stage = AuthStage::EnterPhone { env };
        self.connection = ConnectionStatus::Connecting;
        let _ = save_session(&self.session);
        self.mark_dirty();
    }

    fn handle_submit_phone(&mut self, phone: String) {
        let trimmed = phone.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        if !self.link.is_ready() {
            self.status_banner = Some("Connecting to Telegram… retry in a moment".to_owned());
            self.mark_dirty();
            return;
        }
        self.pending_phone = Some(trimmed.clone());
        let req = functions::auth::SendCode {
            phone_number: trimmed.clone(),
            api_id: self.session.api_id,
            api_hash: self.session.api_hash.clone(),
            settings: types::CodeSettings {
                allow_flashcall: false,
                current_number: false,
                allow_app_hash: false,
                allow_missed_call: false,
                allow_firebase: false,
                unknown_number: false,
                logout_tokens: None,
                token: None,
                app_sandbox: None,
            },
        };
        self.send_rpc_tracked(&req, PendingRpc::SendCode { phone: trimmed });
    }

    fn handle_submit_code(&mut self, code: String) {
        let AuthStage::EnterCode {
            ref phone,
            ref phone_code_hash,
        } = self.auth_stage
        else {
            return;
        };
        let req = functions::auth::SignIn {
            phone_number: phone.clone(),
            phone_code_hash: phone_code_hash.clone(),
            phone_code: Some(code.trim().to_owned()),
            email_verification: None,
        };
        self.send_rpc_tracked(&req, PendingRpc::SignIn);
    }

    fn handle_submit_password(&mut self, password: String) {
        self.pending_password = Some(password);
        self.send_rpc_tracked(
            &functions::account::GetPassword,
            PendingRpc::GetPasswordForLogin,
        );
    }

    fn request_qr_token(&mut self) {
        if !self.session.has_api_credentials() || !self.link.is_ready() {
            self.pending_qr_login = true;
            return;
        }
        self.pending_qr_login = false;
        let req = functions::auth::ExportLoginToken {
            api_id: self.session.api_id,
            api_hash: self.session.api_hash.clone(),
            except_ids: Vec::new(),
        };
        self.qr_refresh_at_ms = unix_time_ms().saturating_add(QR_REFRESH_MS);
        self.send_rpc_tracked(&req, PendingRpc::ExportLoginToken);
    }

    fn handle_log_out(&mut self) {
        if self.link.is_ready() {
            self.send_rpc_tracked(&functions::auth::LogOut, PendingRpc::LogOut);
        }
        self.clear_local_auth_state();
    }

    fn clear_local_auth_state(&mut self) {
        self.handle_hangup_call();
        self.voice_player.stop(&mut self.audio);
        self.audio.stop_capture();
        self.recording_voice = false;
        self.recording_pcm.clear();
        self.media.clear();
        self.media_link = None;
        self.media_pending_rpcs.clear();
        self.pending_rpcs.clear();
        self.session.clear_auth();
        self.sync = SyncState::default();
        self.users.clear();
        self.chats.clear();
        self.dialogs.clear();
        self.messages.clear();
        self.contacts.clear();
        self.search_results.clear();
        for chat in &mut self.secret_chats {
            chat.discard();
        }
        self.secret_chats.clear();
        self.secret_messages.clear();
        self.secret_expiry_ms.clear();
        self.registered_push_token = None;
        self.active_chat = None;
        let _ = clear_secrets();
        let _ = clear_session();
        self.link.reset_auth();
        self.auth_stage = if self.session.has_api_credentials() {
            AuthStage::EnterPhone {
                env: self.session.env,
            }
        } else {
            AuthStage::NeedsApiCredentials {
                env: self.session.env,
            }
        };
        self.connection = ConnectionStatus::Disconnected;
        self.mark_dirty();
    }

    fn handle_open_chat(&mut self, chat: Option<ChatId>) {
        self.active_chat = chat;
        if let Some(chat_id) = chat
            && !chat_id.is_secret()
            && self
                .messages
                .get(&chat_id.stable_key())
                .is_none_or(Vec::is_empty)
            && let Some(peer) = self.input_peer_for(chat_id)
        {
            let req = functions::messages::GetHistory {
                peer,
                offset_id: 0,
                offset_date: 0,
                add_offset: 0,
                limit: INITIAL_HISTORY_LIMIT,
                max_id: 0,
                min_id: 0,
                hash: 0,
            };
            self.send_rpc_tracked(&req, PendingRpc::GetHistory { chat: chat_id });
        }
        self.mark_dirty();
    }

    fn handle_load_older_history(&mut self) {
        let Some(chat) = self.active_chat else {
            return;
        };
        if chat.is_secret() {
            return;
        }
        let oldest_id = self
            .messages
            .get(&chat.stable_key())
            .and_then(|list| list.first())
            .map_or(0, |msg| msg.id as i32);
        let Some(peer) = self.input_peer_for(chat) else {
            return;
        };
        let req = functions::messages::GetHistory {
            peer,
            offset_id: oldest_id,
            offset_date: 0,
            add_offset: 0,
            limit: INITIAL_HISTORY_LIMIT,
            max_id: 0,
            min_id: 0,
            hash: 0,
        };
        self.send_rpc_tracked(&req, PendingRpc::GetHistory { chat });
    }

    fn handle_search(&mut self, query: String) {
        let trimmed = query.trim().to_owned();
        self.last_search_query.clone_from(&trimmed);
        if trimmed.is_empty() {
            self.search_results.clear();
            self.mark_dirty();
            return;
        }
        let lower = trimmed.to_lowercase();
        self.search_results = self
            .dialogs
            .values()
            .filter(|d| {
                d.title.to_lowercase().contains(&lower) || d.preview.to_lowercase().contains(&lower)
            })
            .cloned()
            .collect();
        if self.link.is_ready() && matches!(self.auth_stage, AuthStage::Authorized) {
            let req = functions::messages::SearchGlobal {
                broadcasts_only: false,
                groups_only: false,
                users_only: false,
                folder_id: None,
                community: None,
                q: trimmed,
                filter: enums::MessagesFilter::InputMessagesFilterEmpty(
                    types::InputMessagesFilterEmpty,
                ),
                min_date: 0,
                max_date: 0,
                offset_rate: 0,
                offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
                offset_id: 0,
                limit: 20,
            };
            self.send_rpc_tracked(&req, PendingRpc::SearchGlobal);
        }
        self.mark_dirty();
    }

    fn handle_send_text(&mut self, chat: ChatId, text: String, reply_to_id: Option<i64>) {
        let body = text.trim().to_owned();
        if body.is_empty() {
            return;
        }
        let random_id = random_i64();
        let now_secs = unix_time_secs() as i32;
        if let ChatId::Secret(secret_id) = chat {
            self.send_secret_text(secret_id, body, reply_to_id, random_id, now_secs);
            return;
        }
        let Some(peer) = self.input_peer_for(chat) else {
            return;
        };
        let local_msg = ChatMessage {
            id: random_id,
            sender_name: "You".to_owned(),
            outgoing: true,
            text: body.clone(),
            entities: Vec::new(),
            date: now_secs,
            time_label: format_time_label(now_secs, now_secs),
            edited: false,
            pinned: false,
            forwarded_from: None,
            reply_to_id,
            reply_preview: None,
            delivery: DeliveryState::Pending,
            reactions: Vec::new(),
            attachment: None,
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
        };
        self.append_message(chat, local_msg);
        let reply_to = reply_to_id.map(|id| {
            enums::InputReplyTo::Message(Box::new(types::InputReplyToMessage {
                reply_to_msg_id: id as i32,
                top_msg_id: None,
                reply_to_peer_id: None,
                quote_text: None,
                quote_entities: None,
                quote_offset: None,
                monoforum_peer_id: None,
                todo_item_id: None,
                poll_option: None,
                quote_rich: None,
            }))
        });
        let req = functions::messages::SendMessage {
            no_webpage: false,
            silent: false,
            background: false,
            clear_draft: true,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer,
            reply_to,
            message: body,
            random_id,
            reply_markup: None,
            entities: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
            suggested_post: None,
            rich_message: None,
        };
        self.send_rpc_tracked(&req, PendingRpc::SendText { chat, random_id });
    }

    fn handle_edit_message(&mut self, chat: ChatId, message_id: i64, text: String) {
        if chat.is_secret() {
            return;
        }
        let Some(peer) = self.input_peer_for(chat) else {
            return;
        };
        let req = functions::messages::EditMessage {
            no_webpage: false,
            invert_media: false,
            peer,
            id: message_id as i32,
            message: Some(text.clone()),
            media: None,
            reply_markup: None,
            entities: None,
            schedule_date: None,
            schedule_repeat_period: None,
            quick_reply_shortcut_id: None,
            rich_message: None,
        };
        self.send_rpc_tracked(
            &req,
            PendingRpc::EditMessage {
                chat,
                message_id,
                text,
            },
        );
    }

    fn handle_delete_message(&mut self, chat: ChatId, message_id: i64) {
        if let ChatId::Secret(secret_id) = chat {
            if let Some(list) = self.secret_messages.get_mut(&secret_id) {
                list.retain(|msg| msg.id != message_id);
            }
            self.secret_expiry_ms.remove(&(secret_id, message_id));
            self.mark_dirty();
            return;
        }
        match chat {
            ChatId::Channel(id) => {
                if let Some(rec) = self.chats.get(&id) {
                    let req = functions::channels::DeleteMessages {
                        channel: enums::InputChannel::InputChannel(types::InputChannel {
                            channel_id: id,
                            access_hash: rec.access_hash,
                        }),
                        id: vec![message_id as i32],
                    };
                    self.send_rpc_tracked(&req, PendingRpc::DeleteMessage { chat, message_id });
                }
            }
            ChatId::User(_) | ChatId::Group(_) => {
                let req = functions::messages::DeleteMessages {
                    revoke: true,
                    id: vec![message_id as i32],
                };
                self.send_rpc_tracked(&req, PendingRpc::DeleteMessage { chat, message_id });
            }
            ChatId::Secret(_) => {}
        }
    }

    fn handle_toggle_reaction(&mut self, chat: ChatId, message_id: i64, emoji: String) {
        if chat.is_secret() {
            return;
        }
        let Some(peer) = self.input_peer_for(chat) else {
            return;
        };
        let already_chosen = self
            .messages
            .get(&chat.stable_key())
            .and_then(|list| list.iter().find(|msg| msg.id == message_id))
            .is_some_and(|msg| msg.reactions.iter().any(|r| r.emoji == emoji && r.chosen));
        let reaction = if already_chosen {
            Some(Vec::new())
        } else {
            Some(vec![enums::Reaction::Emoji(types::ReactionEmoji {
                emoticon: emoji.clone(),
            })])
        };
        let req = functions::messages::SendReaction {
            big: false,
            add_to_recent: true,
            peer,
            msg_id: message_id as i32,
            reaction,
        };
        self.send_rpc_tracked(
            &req,
            PendingRpc::SendReaction {
                chat,
                message_id,
                emoji,
            },
        );
    }

    fn handle_send_attachment(
        &mut self,
        chat: ChatId,
        file_name: String,
        mime_type: String,
        bytes: Vec<u8>,
        caption: String,
    ) {
        let is_image = mime_type.starts_with("image/");
        let random_id = random_i64();
        let payload = match chat {
            ChatId::Secret(chat_id) if is_image => UploadPayload::SecretPhoto {
                chat_id,
                meta: empty_media_meta(),
                dims: (0, 0),
                caption,
                random_id,
            },
            ChatId::Secret(chat_id) => UploadPayload::SecretDocument {
                chat_id,
                meta: empty_media_meta(),
                file_name: file_name.clone(),
                mime_type,
                caption,
                random_id,
            },
            other if is_image => UploadPayload::CloudPhoto {
                chat: other,
                caption,
                reply_to_id: None,
                random_id,
            },
            other => UploadPayload::CloudDocument {
                chat: other,
                file_name: file_name.clone(),
                mime_type,
                caption,
                reply_to_id: None,
                random_id,
            },
        };
        if let Err(err) = self.media.enqueue_upload(NewUpload {
            file_name,
            bytes,
            payload,
        }) {
            self.status_banner = Some(err.to_string());
            self.mark_dirty();
        }
    }

    fn handle_start_voice_recording(&mut self) {
        if self.active_call.is_some() {
            self.status_banner = Some("Cannot record a voice note during a call".to_owned());
            self.mark_dirty();
            return;
        }
        self.voice_player.stop(&mut self.audio);
        self.recording_pcm.clear();
        match self.audio.start_capture(AudioMode::VoiceNote) {
            Ok(()) => {
                self.recording_voice = true;
                self.recording_started_ms = unix_time_ms();
                self.mark_dirty();
            }
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
            }
        }
    }

    fn handle_stop_voice_recording(&mut self, chat: ChatId) {
        if !self.recording_voice {
            return;
        }
        self.audio.drain_capture(&mut self.recording_pcm);
        self.audio.stop_capture();
        self.recording_voice = false;
        let pcm = core::mem::take(&mut self.recording_pcm);
        if pcm.is_empty() {
            self.mark_dirty();
            return;
        }
        let encoded = match encode_ogg_voice(&pcm, OPUS_SAMPLE_RATE as f32) {
            Ok(enc) => enc,
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
                return;
            }
        };
        let random_id = random_i64();
        let payload = match chat {
            ChatId::Secret(chat_id) => UploadPayload::SecretVoice {
                chat_id,
                meta: empty_media_meta(),
                duration_secs: encoded.duration_secs,
                waveform: encoded.waveform,
                random_id,
            },
            other => UploadPayload::CloudVoice {
                chat: other,
                duration_secs: encoded.duration_secs,
                waveform: encoded.waveform,
                random_id,
            },
        };
        if let Err(err) = self.media.enqueue_upload(NewUpload {
            file_name: "voice.ogg".to_owned(),
            bytes: encoded.ogg_bytes,
            payload,
        }) {
            self.status_banner = Some(err.to_string());
        }
        self.mark_dirty();
    }

    fn handle_toggle_voice_playback(&mut self, chat: ChatId, message_id: i64) {
        let ogg_opt = if let ChatId::Secret(secret_id) = chat {
            self.secret_messages
                .get(&secret_id)
                .and_then(|list| list.iter().find(|msg| msg.id == message_id))
        } else {
            self.messages
                .get(&chat.stable_key())
                .and_then(|list| list.iter().find(|msg| msg.id == message_id))
        }
        .and_then(|msg| match &msg.attachment {
            Some(MessageAttachment::VoiceNote { ogg_bytes, .. }) => ogg_bytes.clone(),
            _ => None,
        });
        let Some(ogg) = ogg_opt else {
            self.status_banner = Some("Voice note is still downloading".to_owned());
            self.mark_dirty();
            return;
        };
        if let Err(err) = self
            .voice_player
            .toggle(chat, message_id, &ogg, &mut self.audio)
        {
            self.status_banner = Some(err.to_string());
        }
        self.mark_dirty();
    }

    fn handle_send_typing(&mut self, chat: ChatId) {
        if chat.is_secret() {
            return;
        }
        let Some(peer) = self.input_peer_for(chat) else {
            return;
        };
        let req = functions::messages::SetTyping {
            peer,
            top_msg_id: None,
            action: enums::SendMessageAction::SendMessageTypingAction(
                types::SendMessageTypingAction,
            ),
        };
        let _ = self.link.send_rpc(&req);
    }

    fn handle_mark_read(&mut self, chat: ChatId, max_id: i64) {
        if let Some(dialog) = self.dialogs.get_mut(&chat.stable_key()) {
            dialog.unread_count = 0;
        }
        match chat {
            ChatId::Channel(id) => {
                if let Some(rec) = self.chats.get(&id) {
                    let req = functions::channels::ReadHistory {
                        channel: enums::InputChannel::InputChannel(types::InputChannel {
                            channel_id: id,
                            access_hash: rec.access_hash,
                        }),
                        max_id: max_id as i32,
                    };
                    let _ = self.link.send_rpc(&req);
                }
            }
            ChatId::User(_) | ChatId::Group(_) => {
                if let Some(peer) = self.input_peer_for(chat) {
                    let req = functions::messages::ReadHistory {
                        peer,
                        max_id: max_id as i32,
                    };
                    let _ = self.link.send_rpc(&req);
                }
            }
            ChatId::Secret(_) => {}
        }
        self.mark_dirty();
    }

    fn handle_start_secret_chat(&mut self, user_id: i64, access_hash: i64) {
        self.pending_secret_requests.push((user_id, access_hash));
        self.request_dh_config();
    }

    fn handle_set_secret_ttl(&mut self, chat_id: i32, ttl_seconds: i32) {
        let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == chat_id) else {
            return;
        };
        let random_id = random_i64();
        let mut entropy = [0u8; 64];
        if fill_random(&mut entropy).is_err() {
            return;
        }
        let now_secs = unix_time_secs() as i32;
        if let Ok(data) = chat.encrypt_set_ttl(ttl_seconds.max(0), random_id, &entropy, now_secs) {
            let access_hash = chat.access_hash();
            self.send_encrypted_service(chat_id, access_hash, random_id, data);
            let notice = if ttl_seconds > 0 {
                format!("Self-destruct timer set to {ttl_seconds}s")
            } else {
                "Self-destruct timer disabled".to_owned()
            };
            self.push_secret_service_notice(chat_id, notice, now_secs);
            let _ = save_secrets(&self.secret_chats);
            self.mark_dirty();
        }
    }

    fn handle_rekey_secret_chat(&mut self, chat_id: i32) {
        self.trigger_rekey(chat_id);
    }

    fn handle_discard_secret_chat(&mut self, chat_id: i32) {
        if let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == chat_id) {
            chat.discard();
        }
        let req = functions::messages::DiscardEncryption {
            delete_history: false,
            chat_id,
        };
        self.send_rpc_tracked(&req, PendingRpc::DiscardEncryption { chat_id });
        let _ = save_secrets(&self.secret_chats);
        self.seed_secret_dialogs();
        self.mark_dirty();
    }

    fn handle_start_call(
        &mut self,
        user_id: i64,
        access_hash: i64,
        peer_name: String,
        media: CallMedia,
    ) {
        if self.active_call.is_some() {
            return;
        }
        self.pending_call_request = Some((user_id, access_hash, peer_name, media));
        self.request_dh_config();
    }

    fn handle_accept_call(&mut self) {
        let Some(ref mut call) = self.active_call else {
            return;
        };
        match call.session.accept() {
            Ok(action) => self.dispatch_call_action(action),
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
            }
        }
    }

    fn handle_hangup_call(&mut self) {
        let now_ms = unix_time_ms();
        let discard_action = self
            .active_call
            .as_mut()
            .and_then(|call| call.session.hangup(now_ms));
        if let Some(action) = discard_action {
            self.dispatch_call_action(action);
        }
        self.teardown_call();
    }

    fn handle_toggle_call_mute(&mut self) {
        if let Some(ref mut call) = self.active_call {
            let muted = call.session.metrics(unix_time_ms()).muted;
            call.session.set_muted(!muted);
            self.mark_dirty();
        }
    }

    fn handle_toggle_call_speaker(&mut self) {
        if let Some(ref mut call) = self.active_call {
            let speaker = call.session.metrics(unix_time_ms()).speaker;
            call.session.set_speaker(!speaker);
            self.mark_dirty();
        }
    }

    fn handle_dc_event(&mut self, event: DcEvent, now_ms: u64) {
        match event {
            DcEvent::Ready {
                dc_id,
                auth_key,
                server_salt,
                time_offset_secs,
            } => {
                self.session.home_dc = dc_id;
                self.session.auth_key = Some(auth_key);
                self.session.server_salt = server_salt;
                self.session.time_offset_secs = time_offset_secs;
                let _ = save_session(&self.session);
                self.media.reset_downloads_for_dc(dc_id.bare_id());
                if matches!(self.auth_stage, AuthStage::Authorized) {
                    self.pending_qr_login = false;
                    self.connection = ConnectionStatus::Syncing;
                    self.request_initial_sync();
                } else {
                    self.connection = ConnectionStatus::Connected;
                    if self.pending_qr_login {
                        self.request_qr_token();
                    }
                }
                self.mark_dirty();
            }
            DcEvent::RpcResult { req_msg_id, body } => {
                if let Some(pending) = self.pending_rpcs.remove(&req_msg_id) {
                    self.handle_rpc_result(pending, &body, now_ms);
                }
            }
            DcEvent::RpcError { req_msg_id, error } => {
                if let Some(pending) = self.pending_rpcs.remove(&req_msg_id) {
                    self.handle_rpc_error(pending, error);
                }
            }
            DcEvent::Update(bytes) => self.handle_updates_bytes(&bytes, now_ms),
            DcEvent::AuthKeyInvalid { .. } => {
                self.clear_local_auth_state();
                self.status_banner = Some("Session expired; please sign in again".to_owned());
                self.mark_dirty();
            }
            DcEvent::Disconnected { reason, .. } => {
                self.connection = ConnectionStatus::Error(reason);
                self.pending_rpcs.clear();
                self.media
                    .reset_downloads_for_dc(self.session.home_dc.bare_id());
                self.mark_dirty();
            }
        }
    }

    fn handle_rpc_result(&mut self, pending: PendingRpc, body: &[u8], now_ms: u64) {
        match pending {
            PendingRpc::SendCode { phone } => self.on_send_code(phone, body),
            PendingRpc::SignIn => self.on_sign_in(body),
            PendingRpc::GetPasswordForLogin => self.on_get_password(body),
            PendingRpc::CheckPassword => self.on_sign_in(body),
            PendingRpc::ExportLoginToken => self.on_login_token(body),
            PendingRpc::LogOut => self.clear_local_auth_state(),
            PendingRpc::GetState => self.on_updates_state(body),
            PendingRpc::GetDifference => self.on_updates_difference(body, now_ms),
            PendingRpc::GetDialogs => self.on_dialogs(body),
            PendingRpc::GetDialogFilters => self.on_dialog_filters(body),
            PendingRpc::GetContacts => self.on_contacts(body),
            PendingRpc::GetHistory { chat } => self.on_history(chat, body),
            PendingRpc::SearchGlobal => self.on_search_global(body),
            PendingRpc::SendText { chat, random_id } => {
                self.on_sent_message(chat, random_id, body, now_ms);
            }
            PendingRpc::EditMessage {
                chat,
                message_id,
                text,
            } => {
                self.on_edited_message(chat, message_id, text);
            }
            PendingRpc::DeleteMessage { chat, message_id } => {
                self.remove_cloud_message(chat, message_id);
            }
            PendingRpc::SendReaction {
                chat,
                message_id,
                emoji,
            } => {
                self.apply_local_reaction(chat, message_id, emoji);
            }
            PendingRpc::SendMedia { chat, random_id } => {
                self.on_sent_message(chat, random_id, body, now_ms);
            }
            PendingRpc::DownloadPart { job_id } => {
                if let Ok(file) = enums::upload::File::from_bytes(body) {
                    self.media.on_download_result(job_id, file);
                }
            }
            PendingRpc::UploadPart { job_id } => {
                let ack = if bool::from_bytes(body).unwrap_or(false) {
                    UploadAck::Accepted
                } else {
                    UploadAck::Rejected
                };
                self.media.on_upload_result(job_id, ack);
            }
            PendingRpc::GetDhConfig => self.on_dh_config(body),
            PendingRpc::RequestEncryption {
                private_a,
                user_id,
                access_hash,
                g_a,
            } => {
                self.on_encryption_requested(private_a, user_id, access_hash, g_a, body);
            }
            PendingRpc::AcceptEncryption { chat_id } => self.on_encryption_accepted(chat_id, body),
            PendingRpc::DiscardEncryption { chat_id } => {
                self.secret_chats.retain(|c| c.id().0 != chat_id);
                let _ = save_secrets(&self.secret_chats);
                self.seed_secret_dialogs();
                self.mark_dirty();
            }
            PendingRpc::SendEncrypted { chat_id, random_id }
            | PendingRpc::SendEncryptedFile { chat_id, random_id } => {
                if let Some(list) = self.secret_messages.get_mut(&chat_id)
                    && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
                {
                    msg.delivery = DeliveryState::Sent;
                    self.mark_dirty();
                }
            }
            PendingRpc::SendEncryptedService => {}
            PendingRpc::RequestCall => self.on_phone_call_rpc(body, now_ms),
            PendingRpc::ReceivedCall
            | PendingRpc::AcceptCall
            | PendingRpc::ConfirmCall
            | PendingRpc::DiscardCall => self.on_phone_call_rpc(body, now_ms),
            PendingRpc::SendSignalingData => {}
            PendingRpc::RegisterDevice { token } => {
                if bool::from_bytes(body).unwrap_or(false) {
                    self.registered_push_token = Some(token);
                }
            }
        }
    }

    fn handle_rpc_error(&mut self, pending: PendingRpc, error: RpcErrorInfo) {
        if error.is_auth_key_invalid() {
            self.clear_local_auth_state();
            self.status_banner = Some(error.to_string());
            self.mark_dirty();
            return;
        }
        if let PendingRpc::DownloadPart { job_id } = pending {
            if let Some(target_dc) = self.media.on_download_error(job_id, &error) {
                self.ensure_media_link(target_dc);
            }
            return;
        }
        if let PendingRpc::UploadPart { job_id } = pending {
            self.media.on_upload_error(job_id);
            self.status_banner = Some(error.to_string());
            self.mark_dirty();
            return;
        }
        if error.is_password_needed() {
            self.send_rpc_tracked(
                &functions::account::GetPassword,
                PendingRpc::GetPasswordForLogin,
            );
            return;
        }
        if let Some(target_dc) = error.migrate_dc() {
            self.migrate_home_dc(target_dc);
            if matches!(pending, PendingRpc::ExportLoginToken) {
                self.qr_refresh_at_ms = unix_time_ms().saturating_add(1_500);
            }
            return;
        }
        if let PendingRpc::SendText { chat, random_id } = pending
            && let Some(list) = self.messages.get_mut(&chat.stable_key())
            && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
        {
            msg.delivery = DeliveryState::Failed;
        }
        self.status_banner = Some(error.to_string());
        self.mark_dirty();
    }

    fn migrate_home_dc(&mut self, target_dc: DcId) {
        let bare = DcId(target_dc.bare_id());
        if bare == self.session.home_dc {
            return;
        }
        self.session.home_dc = bare;
        self.session.auth_key = None;
        self.session.server_salt = 0;
        self.link.switch_target(self.session.env, bare, None);
        self.link.connect_now(unix_time_ms());
        self.pending_rpcs.clear();
        self.connection = ConnectionStatus::Connecting;
        let _ = save_session(&self.session);
        self.mark_dirty();
    }

    fn on_send_code(&mut self, phone: String, body: &[u8]) {
        match enums::auth::SentCode::from_bytes(body) {
            Ok(enums::auth::SentCode::SentCode(sent)) => {
                self.auth_stage = AuthStage::EnterCode {
                    phone,
                    phone_code_hash: sent.phone_code_hash,
                };
                self.mark_dirty();
            }
            Ok(enums::auth::SentCode::Success(success)) => {
                self.finish_authorization(success.authorization);
            }
            _ => {
                self.status_banner = Some("Unexpected sendCode response".to_owned());
                self.mark_dirty();
            }
        }
    }

    fn on_sign_in(&mut self, body: &[u8]) {
        match enums::auth::Authorization::from_bytes(body) {
            Ok(enums::auth::Authorization::Authorization(auth)) => {
                self.finish_authorization(enums::auth::Authorization::Authorization(auth));
            }
            Ok(enums::auth::Authorization::SignUpRequired(_)) => {
                self.status_banner =
                    Some("This phone number is not registered on Telegram yet".to_owned());
                self.mark_dirty();
            }
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
            }
        }
    }

    fn on_get_password(&mut self, body: &[u8]) {
        let Ok(pwd) = types::account::Password::from_bytes(body) else {
            return;
        };
        let hint = pwd.hint.unwrap_or_default();
        let Some(mut password) = self.pending_password.take() else {
            self.auth_stage = AuthStage::EnterPassword { hint };
            self.mark_dirty();
            return;
        };
        let Some(enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(algo)) =
            pwd.current_algo
        else {
            password.zeroize();
            self.status_banner = Some("Unsupported 2FA KDF algorithm".to_owned());
            self.mark_dirty();
            return;
        };
        let (Some(srp_b), Some(srp_id)) = (pwd.srp_b, pwd.srp_id) else {
            password.zeroize();
            self.status_banner = Some("Missing SRP challenge parameters".to_owned());
            self.mark_dirty();
            return;
        };
        let mut random_a = [0u8; 256];
        if fill_random(&mut random_a).is_err() {
            password.zeroize();
            return;
        }
        let params = SrpParams {
            salt1: algo.salt1,
            salt2: algo.salt2,
            g: algo.g,
            p: algo.p,
            srp_b,
            srp_id,
        };
        let proof_res = compute_srp_proof(&params, password.as_bytes(), &random_a);
        password.zeroize();
        random_a.zeroize();
        match proof_res {
            Ok(proof) => {
                let req = functions::auth::CheckPassword {
                    password: enums::InputCheckPasswordSrp::InputCheckPasswordSrp(
                        types::InputCheckPasswordSrp {
                            srp_id,
                            a: proof.a.to_vec(),
                            m1: proof.m1.to_vec(),
                        },
                    ),
                };
                self.send_rpc_tracked(&req, PendingRpc::CheckPassword);
            }
            Err(err) => {
                self.auth_stage = AuthStage::EnterPassword { hint };
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
            }
        }
    }

    fn on_login_token(&mut self, body: &[u8]) {
        match enums::auth::LoginToken::from_bytes(body) {
            Ok(enums::auth::LoginToken::LoginToken(tok)) => {
                let url = format!("tg://login?token={}", base64url_encode(&tok.token));
                self.auth_stage = AuthStage::QrLogin {
                    token_url: url,
                    expires_at: tok.expires,
                };
                self.qr_refresh_at_ms = unix_time_ms().saturating_add(QR_REFRESH_MS);
                self.mark_dirty();
            }
            Ok(enums::auth::LoginToken::MigrateTo(mig)) => {
                if let Some(dc) = DcId::new(mig.dc_id as i16) {
                    self.migrate_home_dc(dc);
                    self.qr_refresh_at_ms = unix_time_ms().saturating_add(1_500);
                }
            }
            Ok(enums::auth::LoginToken::Success(ok)) => {
                self.finish_authorization(ok.authorization);
            }
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
            }
        }
    }

    fn finish_authorization(&mut self, auth: enums::auth::Authorization) {
        if let enums::auth::Authorization::Authorization(inner) = auth
            && let Some(rec) = extract_user_record(&inner.user)
        {
            self.session.user_id = Some(rec.id);
            self.users.insert(rec.id, rec);
        }
        self.pending_phone = None;
        self.pending_password = None;
        self.auth_stage = AuthStage::Authorized;
        self.connection = ConnectionStatus::Syncing;
        let _ = save_session(&self.session);
        self.request_initial_sync();
        self.mark_dirty();
    }

    fn request_initial_sync(&mut self) {
        if !self.link.is_ready() || !matches!(self.auth_stage, AuthStage::Authorized) {
            return;
        }
        self.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
        let dialogs_req = functions::messages::GetDialogs {
            exclude_pinned: false,
            folder_id: None,
            offset_date: 0,
            offset_id: 0,
            offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
            limit: DIALOGS_LIMIT,
            hash: 0,
        };
        self.send_rpc_tracked(&dialogs_req, PendingRpc::GetDialogs);
        self.send_rpc_tracked(
            &functions::messages::GetDialogFilters,
            PendingRpc::GetDialogFilters,
        );
        self.send_rpc_tracked(
            &functions::contacts::GetContacts { hash: 0 },
            PendingRpc::GetContacts,
        );
    }

    fn on_updates_state(&mut self, body: &[u8]) {
        let Ok(state) = types::updates::State::from_bytes(body) else {
            return;
        };
        if self.sync.pts > 0 && state.pts > self.sync.pts {
            let diff_req = functions::updates::GetDifference {
                pts: self.sync.pts,
                pts_limit: None,
                pts_total_limit: None,
                date: self.sync.date.max(1),
                qts: self.sync.qts,
                qts_limit: None,
            };
            self.send_rpc_tracked(&diff_req, PendingRpc::GetDifference);
        } else {
            self.sync.pts = state.pts;
            self.sync.qts = state.qts;
            self.sync.seq = state.seq;
            self.sync.date = state.date;
            self.persist_sync();
        }
        self.connection = ConnectionStatus::Connected;
        self.mark_dirty();
    }

    fn on_updates_difference(&mut self, body: &[u8], now_ms: u64) {
        let Ok(diff) = enums::updates::Difference::from_bytes(body) else {
            return;
        };
        let now_secs = unix_time_secs() as i32;
        match diff {
            enums::updates::Difference::Difference(d) => {
                self.ingest_users_chats(&d.users, &d.chats);
                for msg in &d.new_messages {
                    self.ingest_message(msg, now_secs, true);
                }
                for enc in &d.new_encrypted_messages {
                    self.handle_incoming_encrypted_message(enc, now_ms);
                }
                for upd in &d.other_updates {
                    self.handle_single_update(upd, now_ms);
                }
                self.sync = SyncState {
                    pts: d.state.pts,
                    qts: d.state.qts,
                    seq: d.state.seq,
                    date: d.state.date,
                };
                self.persist_sync();
            }
            enums::updates::Difference::Slice(s) => {
                self.ingest_users_chats(&s.users, &s.chats);
                for msg in &s.new_messages {
                    self.ingest_message(msg, now_secs, true);
                }
                for enc in &s.new_encrypted_messages {
                    self.handle_incoming_encrypted_message(enc, now_ms);
                }
                for upd in &s.other_updates {
                    self.handle_single_update(upd, now_ms);
                }
                self.sync = SyncState {
                    pts: s.intermediate_state.pts,
                    qts: s.intermediate_state.qts,
                    seq: s.intermediate_state.seq,
                    date: s.intermediate_state.date,
                };
                self.persist_sync();
                let next = functions::updates::GetDifference {
                    pts: self.sync.pts,
                    pts_limit: None,
                    pts_total_limit: None,
                    date: self.sync.date.max(1),
                    qts: self.sync.qts,
                    qts_limit: None,
                };
                self.send_rpc_tracked(&next, PendingRpc::GetDifference);
            }
            enums::updates::Difference::TooLong(t) => {
                self.sync.pts = t.pts;
                self.persist_sync();
                self.request_initial_sync();
            }
            enums::updates::Difference::Empty(_) => {}
        }
        self.mark_dirty();
    }

    fn on_dialogs(&mut self, body: &[u8]) {
        let Ok(dialogs_enum) = enums::messages::Dialogs::from_bytes(body) else {
            return;
        };
        let (dialogs, messages, chats, users) = match dialogs_enum {
            enums::messages::Dialogs::Dialogs(d) => (d.dialogs, d.messages, d.chats, d.users),
            enums::messages::Dialogs::Slice(d) => (d.dialogs, d.messages, d.chats, d.users),
            enums::messages::Dialogs::NotModified(_) => return,
        };
        self.ingest_users_chats(&users, &chats);
        let now_secs = unix_time_secs() as i32;
        for msg in &messages {
            self.ingest_message(msg, now_secs, false);
        }
        for dialog in &dialogs {
            let enums::Dialog::Dialog(raw) = dialog else {
                continue;
            };
            let chat_id = crate::updates::peer_to_chat_id(&raw.peer);
            let top = self
                .messages
                .get(&chat_id.stable_key())
                .and_then(|list| list.iter().find(|m| m.id == i64::from(raw.top_message)));
            if let Some(summary) =
                extract_dialog_summary(dialog, top, &self.users, &self.chats, now_secs)
            {
                self.dialogs.insert(chat_id.stable_key(), summary);
            }
        }
        self.seed_secret_dialogs();
        self.connection = ConnectionStatus::Connected;
        self.mark_dirty();
    }

    fn on_dialog_filters(&mut self, body: &[u8]) {
        let Ok(resp) = types::messages::DialogFilters::from_bytes(body) else {
            return;
        };
        let mut tabs = vec![FolderTab {
            id: 0,
            title: "All Chats".to_owned(),
            unread_count: 0,
        }];
        for filter in &resp.filters {
            if let Some(tab) = extract_folder_tab(filter)
                && tab.id != 0
            {
                tabs.push(tab);
            }
        }
        self.folders = tabs;
        self.mark_dirty();
    }

    fn on_contacts(&mut self, body: &[u8]) {
        let Ok(enums::contacts::Contacts::Contacts(data)) =
            enums::contacts::Contacts::from_bytes(body)
        else {
            return;
        };
        self.ingest_users_chats(&data.users, &[]);
        self.contacts = data
            .contacts
            .iter()
            .filter_map(|entry| self.users.get(&entry.user_id).map(extract_contact_summary))
            .collect();
        self.mark_dirty();
    }

    fn on_history(&mut self, _chat: ChatId, body: &[u8]) {
        let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
            return;
        };
        let (messages, chats, users) = match resp {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return,
        };
        self.ingest_users_chats(&users, &chats);
        let now_secs = unix_time_secs() as i32;
        for msg in &messages {
            self.ingest_message(msg, now_secs, false);
        }
        self.mark_dirty();
    }

    fn on_search_global(&mut self, body: &[u8]) {
        let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
            return;
        };
        let (messages, chats, users) = match resp {
            enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
            enums::messages::Messages::NotModified(_) => return,
        };
        self.ingest_users_chats(&users, &chats);
        let now_secs = unix_time_secs() as i32;
        for msg in &messages {
            if let Some((chat_id, chat_msg, _dl)) =
                extract_chat_message(msg, &self.users, &self.chats, now_secs)
                && !self.search_results.iter().any(|d| d.id == chat_id)
            {
                let title = self
                    .dialogs
                    .get(&chat_id.stable_key())
                    .map_or_else(|| chat_msg.sender_name.clone(), |d| d.title.clone());
                self.search_results.push(DialogSummary {
                    id: chat_id,
                    title,
                    username: None,
                    preview: message_preview(&chat_msg),
                    time_label: chat_msg.time_label,
                    last_date: chat_msg.date,
                    unread_count: 0,
                    pinned: false,
                    muted: false,
                    online: false,
                    activity_label: None,
                    is_secret: false,
                    secret_status: None,
                    avatar_color: (chat_id.stable_key().unsigned_abs() % 8) as u8,
                    avatar_bytes: None,
                    folder_id: 0,
                    supports_calls: matches!(chat_id, ChatId::User(_)),
                    access_hash: self.access_hash_for(chat_id),
                });
            }
        }
        self.mark_dirty();
    }

    fn on_sent_message(&mut self, chat: ChatId, random_id: i64, body: &[u8], now_ms: u64) {
        if let Ok(updates) = enums::Updates::from_bytes(body) {
            match updates {
                enums::Updates::hortSentMessage(short) => {
                    if let Some(list) = self.messages.get_mut(&chat.stable_key())
                        && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
                    {
                        msg.id = i64::from(short.id);
                        msg.delivery = DeliveryState::Sent;
                        msg.date = short.date;
                    }
                    self.sync.apply_pts(short.pts);
                    self.persist_sync();
                }
                other => self.process_updates(other, now_ms),
            }
        }
        self.mark_dirty();
    }

    fn on_edited_message(&mut self, chat: ChatId, message_id: i64, text: String) {
        if let Some(list) = self.messages.get_mut(&chat.stable_key())
            && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
        {
            msg.text = text;
            msg.edited = true;
            self.mark_dirty();
        }
    }

    fn handle_updates_bytes(&mut self, bytes: &[u8], now_ms: u64) {
        if let Ok(updates) = enums::Updates::from_bytes(bytes) {
            self.process_updates(updates, now_ms);
        }
    }

    fn process_updates(&mut self, updates: enums::Updates, now_ms: u64) {
        let now_secs = unix_time_secs() as i32;
        match updates {
            enums::Updates::Updates(u) => {
                self.ingest_users_chats(&u.users, &u.chats);
                self.sync.apply_seq(u.seq);
                self.sync.apply_date(u.date);
                for upd in &u.updates {
                    self.handle_single_update(upd, now_ms);
                }
                self.persist_sync();
            }
            enums::Updates::Combined(u) => {
                self.ingest_users_chats(&u.users, &u.chats);
                self.sync.apply_seq(u.seq);
                self.sync.apply_date(u.date);
                for upd in &u.updates {
                    self.handle_single_update(upd, now_ms);
                }
                self.persist_sync();
            }
            enums::Updates::hort(s) => {
                self.sync.apply_date(s.date);
                self.handle_single_update(&s.update, now_ms);
                self.persist_sync();
            }
            enums::Updates::hortMessage(m) => {
                let chat = ChatId::User(m.user_id);
                let sender_name = self
                    .users
                    .get(&m.user_id)
                    .map_or_else(|| format!("User {}", m.user_id), UserRecord::display_name);
                let chat_msg = ChatMessage {
                    id: i64::from(m.id),
                    sender_name: sender_name.clone(),
                    outgoing: m.out,
                    text: m.message,
                    entities: Vec::new(),
                    date: m.date,
                    time_label: format_time_label(m.date, now_secs),
                    edited: false,
                    pinned: false,
                    forwarded_from: None,
                    reply_to_id: None,
                    reply_preview: None,
                    delivery: if m.out {
                        DeliveryState::Sent
                    } else {
                        DeliveryState::Read
                    },
                    reactions: Vec::new(),
                    attachment: None,
                    ttl_seconds: m.ttl_period.unwrap_or(0),
                    ttl_remaining_secs: None,
                    is_service: false,
                };
                if !m.out {
                    self.maybe_notify(&sender_name, &chat_msg.text, chat);
                }
                self.append_message(chat, chat_msg);
                self.sync.apply_pts(m.pts);
                self.persist_sync();
            }
            enums::Updates::hortChatMessage(m) => {
                let chat = ChatId::Group(m.chat_id);
                let sender_name = self
                    .users
                    .get(&m.from_id)
                    .map_or_else(|| format!("User {}", m.from_id), UserRecord::display_name);
                let chat_msg = ChatMessage {
                    id: i64::from(m.id),
                    sender_name: sender_name.clone(),
                    outgoing: m.out,
                    text: m.message,
                    entities: Vec::new(),
                    date: m.date,
                    time_label: format_time_label(m.date, now_secs),
                    edited: false,
                    pinned: false,
                    forwarded_from: None,
                    reply_to_id: None,
                    reply_preview: None,
                    delivery: if m.out {
                        DeliveryState::Sent
                    } else {
                        DeliveryState::Read
                    },
                    reactions: Vec::new(),
                    attachment: None,
                    ttl_seconds: m.ttl_period.unwrap_or(0),
                    ttl_remaining_secs: None,
                    is_service: false,
                };
                if !m.out {
                    self.maybe_notify(&sender_name, &chat_msg.text, chat);
                }
                self.append_message(chat, chat_msg);
                self.sync.apply_pts(m.pts);
                self.persist_sync();
            }
            enums::Updates::TooLong(_) => {
                self.send_rpc_tracked(&functions::updates::GetState, PendingRpc::GetState);
            }
            enums::Updates::hortSentMessage(_) => {}
        }
    }

    fn handle_single_update(&mut self, upd: &enums::Update, now_ms: u64) {
        let now_secs = unix_time_secs() as i32;
        match upd {
            enums::Update::NewMessage(u) => {
                self.ingest_message(&u.message, now_secs, true);
                self.sync.apply_pts(u.pts);
            }
            enums::Update::NewChannelMessage(u) => {
                self.ingest_message(&u.message, now_secs, true);
            }
            enums::Update::EditMessage(u) => {
                self.ingest_message(&u.message, now_secs, false);
                self.sync.apply_pts(u.pts);
            }
            enums::Update::EditChannelMessage(u) => {
                self.ingest_message(&u.message, now_secs, false);
            }
            enums::Update::DeleteMessages(u) => {
                for list in self.messages.values_mut() {
                    list.retain(|msg| !u.messages.contains(&(msg.id as i32)));
                }
                self.sync.apply_pts(u.pts);
                self.mark_dirty();
            }
            enums::Update::DeleteChannelMessages(u) => {
                let key = ChatId::Channel(u.channel_id).stable_key();
                if let Some(list) = self.messages.get_mut(&key) {
                    list.retain(|msg| !u.messages.contains(&(msg.id as i32)));
                }
                self.mark_dirty();
            }
            enums::Update::UserTyping(u) => {
                let key = ChatId::User(u.user_id).stable_key();
                self.update_typing(key, extract_typing_label(&u.action), now_ms);
            }
            enums::Update::ChatUserTyping(u) => {
                let key = ChatId::Group(u.chat_id).stable_key();
                self.update_typing(key, extract_typing_label(&u.action), now_ms);
            }
            enums::Update::UserStatus(u) => {
                let online = matches!(u.status, enums::UserStatus::Online(_));
                if let Some(user) = self.users.get_mut(&u.user_id) {
                    user.online = online;
                }
                if let Some(dialog) = self.dialogs.get_mut(&ChatId::User(u.user_id).stable_key()) {
                    dialog.online = online;
                }
                self.mark_dirty();
            }
            enums::Update::MessageReactions(u) => {
                let chat = crate::updates::peer_to_chat_id(&u.peer);
                if let Some(list) = self.messages.get_mut(&chat.stable_key())
                    && let Some(msg) = list.iter_mut().find(|m| m.id == i64::from(u.msg_id))
                {
                    msg.reactions = u
                        .reactions
                        .results
                        .iter()
                        .filter_map(|item| match &item.reaction {
                            enums::Reaction::Emoji(e) => Some(MessageReaction {
                                emoji: e.emoticon.clone(),
                                count: u32::try_from(item.count.max(0)).unwrap_or(0),
                                chosen: item.chosen_order.is_some(),
                            }),
                            _ => None,
                        })
                        .collect();
                    self.mark_dirty();
                }
            }
            enums::Update::Encryption(u) => self.handle_update_encryption(&u.chat),
            enums::Update::NewEncryptedMessage(u) => {
                self.handle_incoming_encrypted_message(&u.message, now_ms);
                self.sync.apply_qts(u.qts);
            }
            enums::Update::PhoneCall(u) => self.handle_phone_call(&u.phone_call, now_ms),
            enums::Update::PhoneCallSignalingData(u) => {
                if let Some(ref mut call) = self.active_call
                    && call.call_id == Some(u.phone_call_id)
                    && let Ok(packets) = call.session.on_signaling_data(&u.data, now_ms)
                {
                    send_udp_datagrams(&mut call.udp, &packets);
                }
            }
            _ => {}
        }
    }

    fn request_dh_config(&mut self) {
        if let Some((version, p, g)) = self.dh_config.clone() {
            self.process_ready_dh_config(version, &p, g);
            return;
        }
        let req = functions::messages::GetDhConfig {
            version: 0,
            random_length: 256,
        };
        self.send_rpc_tracked(&req, PendingRpc::GetDhConfig);
    }

    fn on_dh_config(&mut self, body: &[u8]) {
        if let Ok(enums::messages::DhConfig::DhConfig(cfg)) =
            enums::messages::DhConfig::from_bytes(body)
        {
            let Ok(g) = u32::try_from(cfg.g) else {
                return;
            };
            self.dh_config = Some((cfg.version, cfg.p.clone(), g));
            self.process_ready_dh_config(cfg.version, &cfg.p, g);
        }
    }

    fn process_ready_dh_config(&mut self, _version: i32, p: &[u8], g: u32) {
        let secret_reqs = core::mem::take(&mut self.pending_secret_requests);
        for (user_id, access_hash) in secret_reqs {
            let mut private_a = [0u8; 256];
            if fill_random(&mut private_a).is_err() {
                continue;
            }
            let Ok(g_a) = crangram_crypto::dh_compute_public(g, &private_a, p) else {
                private_a.zeroize();
                continue;
            };
            let random_id = random_i32();
            let req = functions::messages::RequestEncryption {
                user_id: enums::InputUser::InputUser(types::InputUser {
                    user_id,
                    access_hash,
                }),
                random_id,
                g_a: g_a.to_vec(),
            };
            self.send_rpc_tracked(
                &req,
                PendingRpc::RequestEncryption {
                    private_a: Box::new(private_a),
                    user_id,
                    access_hash,
                    g_a: g_a.to_vec(),
                },
            );
        }

        let accepts = core::mem::take(&mut self.pending_secret_accepts);
        let now_secs = unix_time_secs() as i32;
        for req in accepts {
            let mut private_b = [0u8; 256];
            if fill_random(&mut private_b).is_err() {
                continue;
            }
            let dh = SecretDhConfig { p, g };
            match SecretChat::accept_incoming(
                SecretChatId(req.id),
                req.access_hash,
                req.admin_id,
                dh,
                &req.g_a,
                &private_b,
                now_secs,
            ) {
                Ok((chat, g_b, key_fingerprint)) => {
                    self.upsert_secret_chat(chat);
                    let accept_rpc = functions::messages::AcceptEncryption {
                        peer: types::InputEncryptedChat {
                            chat_id: req.id,
                            access_hash: req.access_hash,
                        },
                        g_b,
                        key_fingerprint,
                    };
                    self.send_rpc_tracked(
                        &accept_rpc,
                        PendingRpc::AcceptEncryption { chat_id: req.id },
                    );
                }
                Err(err) => {
                    self.status_banner = Some(err.to_string());
                }
            }
            private_b.zeroize();
        }

        if let Some((user_id, access_hash, peer_name, media)) = self.pending_call_request.take() {
            self.begin_outgoing_call(user_id, access_hash, peer_name, media, p, g);
        }
        if let Some(req) = self.pending_incoming_call.take() {
            self.begin_incoming_call(req, p, g);
        }
        self.mark_dirty();
    }

    fn on_encryption_requested(
        &mut self,
        mut private_a: Box<[u8; 256]>,
        user_id: i64,
        _access_hash: i64,
        _g_a: Vec<u8>,
        body: &[u8],
    ) {
        let Ok(enums::EncryptedChat::Waiting(w)) = enums::EncryptedChat::from_bytes(body) else {
            private_a.zeroize();
            return;
        };
        let Some((_, ref p, g)) = self.dh_config else {
            private_a.zeroize();
            return;
        };
        let now_secs = unix_time_secs() as i32;
        let dh = SecretDhConfig { p, g };
        if let Ok((chat, _g_a_out)) = SecretChat::new_outgoing(
            SecretChatId(w.id),
            w.access_hash,
            user_id,
            dh,
            &private_a,
            now_secs,
        ) {
            self.upsert_secret_chat(chat);
            let _ = save_secrets(&self.secret_chats);
            self.seed_secret_dialogs();
            self.active_chat = Some(ChatId::Secret(w.id));
            self.mark_dirty();
        }
        private_a.zeroize();
    }

    fn on_encryption_accepted(&mut self, chat_id: i32, body: &[u8]) {
        if let Ok(enums::EncryptedChat::EncryptedChat(ec)) = enums::EncryptedChat::from_bytes(body)
        {
            self.send_notify_layer(ec.id, ec.access_hash);
            let _ = save_secrets(&self.secret_chats);
            self.seed_secret_dialogs();
            self.mark_dirty();
        } else {
            self.send_notify_layer(chat_id, 0);
        }
    }

    fn handle_update_encryption(&mut self, chat_enum: &enums::EncryptedChat) {
        let now_secs = unix_time_secs() as i32;
        match chat_enum {
            enums::EncryptedChat::Requested(req) => {
                self.pending_secret_accepts.push((**req).clone());
                self.request_dh_config();
            }
            enums::EncryptedChat::EncryptedChat(ec) => {
                let mut completed = false;
                if let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == ec.id)
                    && chat
                        .complete_outgoing(&ec.g_a_or_b, ec.key_fingerprint, now_secs)
                        .is_ok()
                {
                    completed = true;
                }
                if completed {
                    self.send_notify_layer(ec.id, ec.access_hash);
                }
                let _ = save_secrets(&self.secret_chats);
                self.seed_secret_dialogs();
                self.mark_dirty();
            }
            enums::EncryptedChat::Discarded(d) => {
                if let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == d.id) {
                    chat.discard();
                }
                let _ = save_secrets(&self.secret_chats);
                self.seed_secret_dialogs();
                self.mark_dirty();
            }
            enums::EncryptedChat::Empty(_) | enums::EncryptedChat::Waiting(_) => {}
        }
    }

    fn handle_incoming_encrypted_message(&mut self, enc: &enums::EncryptedMessage, now_ms: u64) {
        let (chat_id, random_id, date, bytes, enc_file) = match enc {
            enums::EncryptedMessage::EncryptedMessage(m) => (
                m.chat_id,
                m.random_id,
                m.date,
                m.bytes.as_slice(),
                Some(&m.file),
            ),
            enums::EncryptedMessage::Service(s) => {
                (s.chat_id, s.random_id, s.date, s.bytes.as_slice(), None)
            }
        };
        let now_secs = unix_time_secs() as i32;
        let Some(pos) = self.secret_chats.iter().position(|c| c.id().0 == chat_id) else {
            return;
        };
        let access_hash = self.secret_chats[pos].access_hash();
        let events = match self.secret_chats[pos].decrypt_payload(bytes, now_secs) {
            Ok(ev) => ev,
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
                return;
            }
        };
        let mut need_rekey = self.secret_chats[pos].needs_rekey(now_secs);
        for event in events {
            match event {
                IncomingSecretEvent::Message(msg) => {
                    self.ingest_decrypted_secret_message(
                        chat_id, random_id, date, msg, enc_file, now_ms,
                    );
                }
                IncomingSecretEvent::TtlChanged(ttl) => {
                    self.push_secret_service_notice(
                        chat_id,
                        format!("Self-destruct timer changed to {ttl}s"),
                        date,
                    );
                }
                IncomingSecretEvent::RekeyEvent(RekeyOutcome::SendAction(action)) => {
                    let act_id = random_i64();
                    let mut entropy = [0u8; 64];
                    if fill_random(&mut entropy).is_ok()
                        && let Ok(data) = self.secret_chats[pos]
                            .encrypt_action(action, act_id, &entropy, now_secs)
                    {
                        self.send_encrypted_service(chat_id, access_hash, act_id, data);
                    }
                    need_rekey = false;
                }
                IncomingSecretEvent::Action(
                    crangram_tl::secret::enums::DecryptedMessageAction::RequestKey(req_key),
                ) => {
                    let mut priv_b = [0u8; 256];
                    if fill_random(&mut priv_b).is_ok()
                        && let Ok(RekeyOutcome::SendAction(action)) = self.secret_chats[pos]
                            .accept_rekey(req_key.exchange_id, &req_key.g_a, &priv_b)
                    {
                        let act_id = random_i64();
                        let mut entropy = [0u8; 64];
                        if fill_random(&mut entropy).is_ok()
                            && let Ok(data) = self.secret_chats[pos]
                                .encrypt_action(action, act_id, &entropy, now_secs)
                        {
                            self.send_encrypted_service(chat_id, access_hash, act_id, data);
                        }
                    }
                    priv_b.zeroize();
                    need_rekey = false;
                }
                IncomingSecretEvent::DeleteMessages(ids) => {
                    if let Some(list) = self.secret_messages.get_mut(&chat_id) {
                        list.retain(|m| !ids.contains(&m.id));
                    }
                }
                IncomingSecretEvent::FlushHistory => {
                    self.secret_messages.remove(&chat_id);
                }
                IncomingSecretEvent::Typing(action) => {
                    let label = match action {
                        crangram_tl::secret::enums::SendMessageAction::SendMessageTypingAction(_) => {
                            Some("typing...".to_owned())
                        }
                        crangram_tl::secret::enums::SendMessageAction::SendMessageRecordAudioAction(_) => {
                            Some("recording voice...".to_owned())
                        }
                        crangram_tl::secret::enums::SendMessageAction::SendMessageUploadAudioAction(_) => {
                            Some("sending voice...".to_owned())
                        }
                        crangram_tl::secret::enums::SendMessageAction::SendMessageUploadPhotoAction(_) => {
                            Some("sending photo...".to_owned())
                        }
                        crangram_tl::secret::enums::SendMessageAction::SendMessageUploadDocumentAction(_) => {
                            Some("sending file...".to_owned())
                        }
                        _ => None,
                    };
                    self.update_typing(ChatId::Secret(chat_id).stable_key(), label, now_ms);
                }
                _ => {}
            }
        }
        let _ = save_secrets(&self.secret_chats);
        if need_rekey {
            self.trigger_rekey(chat_id);
        }
        self.seed_secret_dialogs();
        self.mark_dirty();
    }

    fn ingest_decrypted_secret_message(
        &mut self,
        chat_id: i32,
        random_id: i64,
        date: i32,
        msg: SecretMessage,
        enc_file: Option<&enums::EncryptedFile>,
        now_ms: u64,
    ) {
        let peer_name = self
            .secret_chats
            .iter()
            .find(|c| c.id().0 == chat_id)
            .and_then(|c| self.users.get(&c.peer_user_id()))
            .map_or_else(|| format!("Secret {chat_id}"), UserRecord::display_name);
        let (attachment, dl_target) = extract_secret_media(chat_id, random_id, &msg, enc_file);
        if let Some(target) = dl_target {
            let key = format!("sec_{chat_id}_{random_id}");
            self.media.enqueue_download(key, target);
        }
        let ttl = msg.ttl;
        let chat_msg = ChatMessage {
            id: random_id,
            sender_name: peer_name.clone(),
            outgoing: false,
            text: msg.text.clone(),
            entities: Vec::new(),
            date,
            time_label: format_time_label(date, unix_time_secs() as i32),
            edited: false,
            pinned: false,
            forwarded_from: None,
            reply_to_id: msg.reply_to_random_id,
            reply_preview: None,
            delivery: DeliveryState::Read,
            reactions: Vec::new(),
            attachment,
            ttl_seconds: ttl,
            ttl_remaining_secs: (ttl > 0).then_some(ttl as u32),
            is_service: false,
        };
        self.maybe_notify(&peer_name, "Encrypted message", ChatId::Secret(chat_id));
        self.secret_messages
            .entry(chat_id)
            .or_default()
            .push(chat_msg);
        if ttl > 0 {
            self.secret_expiry_ms.insert(
                (chat_id, random_id),
                now_ms.saturating_add(ttl as u64 * 1_000),
            );
        }
    }

    fn send_secret_text(
        &mut self,
        chat_id: i32,
        text: String,
        reply_to_id: Option<i64>,
        random_id: i64,
        now_secs: i32,
    ) {
        let Some(pos) = self.secret_chats.iter().position(|c| c.id().0 == chat_id) else {
            return;
        };
        let ttl = self.secret_chats[pos].ttl_seconds();
        let access_hash = self.secret_chats[pos].access_hash();
        let mut entropy = [0u8; 64];
        if fill_random(&mut entropy).is_err() {
            return;
        }
        let secret_msg = SecretMessage {
            random_id,
            ttl,
            text: text.clone(),
            media: None,
            entities: None,
            reply_to_random_id: reply_to_id,
            grouped_id: None,
            silent: false,
            no_webpage: false,
        };
        let data = match self.secret_chats[pos].encrypt_message(secret_msg, &entropy, now_secs) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
                return;
            }
        };
        let local = ChatMessage {
            id: random_id,
            sender_name: "You".to_owned(),
            outgoing: true,
            text,
            entities: Vec::new(),
            date: now_secs,
            time_label: format_time_label(now_secs, now_secs),
            edited: false,
            pinned: false,
            forwarded_from: None,
            reply_to_id,
            reply_preview: None,
            delivery: DeliveryState::Pending,
            reactions: Vec::new(),
            attachment: None,
            ttl_seconds: ttl,
            ttl_remaining_secs: (ttl > 0).then_some(ttl as u32),
            is_service: false,
        };
        self.secret_messages.entry(chat_id).or_default().push(local);
        if ttl > 0 {
            self.secret_expiry_ms.insert(
                (chat_id, random_id),
                unix_time_ms().saturating_add(ttl as u64 * 1_000),
            );
        }
        let req = functions::messages::SendEncrypted {
            silent: false,
            peer: types::InputEncryptedChat {
                chat_id,
                access_hash,
            },
            random_id,
            data,
        };
        self.send_rpc_tracked(&req, PendingRpc::SendEncrypted { chat_id, random_id });
        let _ = save_secrets(&self.secret_chats);
        if self.secret_chats[pos].needs_rekey(now_secs) {
            self.trigger_rekey(chat_id);
        }
        self.seed_secret_dialogs();
        self.mark_dirty();
    }

    fn send_notify_layer(&mut self, chat_id: i32, fallback_hash: i64) {
        let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == chat_id) else {
            return;
        };
        let access_hash = if chat.access_hash() != 0 {
            chat.access_hash()
        } else {
            fallback_hash
        };
        let random_id = random_i64();
        let mut entropy = [0u8; 64];
        if fill_random(&mut entropy).is_ok()
            && let Ok(data) =
                chat.encrypt_notify_layer(random_id, &entropy, unix_time_secs() as i32)
        {
            self.send_encrypted_service(chat_id, access_hash, random_id, data);
        }
    }

    fn trigger_rekey(&mut self, chat_id: i32) {
        let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == chat_id) else {
            return;
        };
        let mut priv_a = [0u8; 256];
        let mut entropy = [0u8; 64];
        if fill_random(&mut priv_a).is_err() || fill_random(&mut entropy).is_err() {
            return;
        }
        let exchange_id = random_i64();
        let action_res = chat.start_rekey(exchange_id, &priv_a);
        priv_a.zeroize();
        if let Ok(action) = action_res {
            let act_id = random_i64();
            if let Ok(data) = chat.encrypt_action(action, act_id, &entropy, unix_time_secs() as i32)
            {
                let access_hash = chat.access_hash();
                self.send_encrypted_service(chat_id, access_hash, act_id, data);
                let _ = save_secrets(&self.secret_chats);
            }
        }
    }

    fn send_encrypted_service(
        &mut self,
        chat_id: i32,
        access_hash: i64,
        random_id: i64,
        data: Vec<u8>,
    ) {
        let req = functions::messages::SendEncryptedService {
            peer: types::InputEncryptedChat {
                chat_id,
                access_hash,
            },
            random_id,
            data,
        };
        self.send_rpc_tracked(&req, PendingRpc::SendEncryptedService);
    }

    fn push_secret_service_notice(&mut self, chat_id: i32, text: String, date: i32) {
        let msg = ChatMessage {
            id: random_i64(),
            sender_name: String::new(),
            outgoing: false,
            text,
            entities: Vec::new(),
            date,
            time_label: format_time_label(date, unix_time_secs() as i32),
            edited: false,
            pinned: false,
            forwarded_from: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Read,
            reactions: Vec::new(),
            attachment: None,
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: true,
        };
        self.secret_messages.entry(chat_id).or_default().push(msg);
    }

    fn tick_secret_ttl(&mut self, now_ms: u64) {
        let mut expired = Vec::new();
        let mut changed = false;
        for (&(chat_id, msg_id), &deadline) in &self.secret_expiry_ms {
            let rem_secs = deadline.saturating_sub(now_ms).div_ceil(1_000) as u32;
            if rem_secs == 0 {
                expired.push((chat_id, msg_id));
            } else if let Some(list) = self.secret_messages.get_mut(&chat_id)
                && let Some(msg) = list.iter_mut().find(|m| m.id == msg_id)
                && msg.ttl_remaining_secs != Some(rem_secs)
            {
                msg.ttl_remaining_secs = Some(rem_secs);
                changed = true;
            }
        }
        for (chat_id, msg_id) in expired {
            self.secret_expiry_ms.remove(&(chat_id, msg_id));
            if let Some(list) = self.secret_messages.get_mut(&chat_id) {
                list.retain(|m| m.id != msg_id);
            }
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn begin_outgoing_call(
        &mut self,
        user_id: i64,
        access_hash: i64,
        peer_name: String,
        media: CallMedia,
        p: &[u8],
        g: u32,
    ) {
        let mut priv_a = [0u8; 256];
        if fill_random(&mut priv_a).is_err() {
            return;
        }
        let dh = DhParams { p, g };
        let res = VoipCallSession::new_outgoing(user_id, random_i32(), dh, &priv_a, media);
        priv_a.zeroize();
        let Ok((session, action)) = res else {
            return;
        };
        let _ = access_hash;
        self.active_call = Some(ActiveCall {
            session,
            peer_name,
            media,
            call_id: None,
            access_hash: None,
            udp: None,
            bg_lease: None,
            end_reason: None,
        });
        self.dispatch_call_action(action);
        self.mark_dirty();
    }

    fn begin_incoming_call(&mut self, req: types::PhoneCallRequested, p: &[u8], g: u32) {
        let mut g_a_hash = [0u8; 32];
        if req.g_a_hash.len() != 32 {
            return;
        }
        g_a_hash.copy_from_slice(&req.g_a_hash);
        let mut priv_b = [0u8; 256];
        if fill_random(&mut priv_b).is_err() {
            return;
        }
        let media = if req.video {
            CallMedia::Video
        } else {
            CallMedia::Audio
        };
        let dh = DhParams { p, g };
        let res = VoipCallSession::new_incoming(
            req.id,
            req.access_hash,
            req.admin_id,
            dh,
            g_a_hash,
            &priv_b,
            media,
        );
        priv_b.zeroize();
        let Ok((session, actions)) = res else {
            return;
        };
        let peer_name = self.users.get(&req.admin_id).map_or_else(
            || format!("User {}", req.admin_id),
            UserRecord::display_name,
        );
        self.maybe_notify(&peer_name, "Incoming call", ChatId::User(req.admin_id));
        self.active_call = Some(ActiveCall {
            session,
            peer_name,
            media,
            call_id: Some(req.id),
            access_hash: Some(req.access_hash),
            udp: None,
            bg_lease: None,
            end_reason: None,
        });
        for action in actions {
            self.dispatch_call_action(action);
        }
        self.mark_dirty();
    }

    fn on_phone_call_rpc(&mut self, body: &[u8], now_ms: u64) {
        if let Ok(resp) = types::phone::PhoneCall::from_bytes(body) {
            self.ingest_users_chats(&resp.users, &[]);
            self.handle_phone_call(&resp.phone_call, now_ms);
        }
    }

    fn handle_phone_call(&mut self, call_enum: &enums::PhoneCall, _now_ms: u64) {
        match call_enum {
            enums::PhoneCall::Requested(req) => {
                if self.active_call.is_none() {
                    self.pending_incoming_call = Some((**req).clone());
                    self.request_dh_config();
                }
            }
            enums::PhoneCall::Waiting(w) => {
                if let Some(ref mut call) = self.active_call {
                    call.call_id = Some(w.id);
                    call.access_hash = Some(w.access_hash);
                    call.session.set_call_handle(w.id, w.access_hash);
                    self.mark_dirty();
                }
            }
            enums::PhoneCall::Accepted(a) => {
                let action_opt = self.active_call.as_mut().and_then(|call| {
                    call.call_id = Some(a.id);
                    call.access_hash = Some(a.access_hash);
                    call.session
                        .on_call_accepted(&a.g_b, a.id, a.access_hash, Vec::new())
                        .ok()
                });
                if let Some(action) = action_opt {
                    self.dispatch_call_action(action);
                    self.mark_dirty();
                }
            }
            enums::PhoneCall::PhoneCall(pc) => {
                let endpoints = extract_call_endpoints(&pc.connections);
                let mut should_start_media = false;
                if let Some(ref mut call) = self.active_call {
                    call.call_id = Some(pc.id);
                    call.access_hash = Some(pc.access_hash);
                    if call.session.state() == CallState::Confirming
                        || call.session.state() == CallState::Accepting
                    {
                        if call
                            .session
                            .on_call_confirmed(&pc.g_a_or_b, pc.key_fingerprint, endpoints)
                            .is_ok()
                        {
                            should_start_media = true;
                        }
                    } else if call.session.state() == CallState::Connecting {
                        should_start_media = true;
                    }
                }
                if should_start_media {
                    self.start_call_media();
                }
                self.mark_dirty();
            }
            enums::PhoneCall::Discarded(d) => {
                let reason = extract_discard_reason(d.reason.as_ref());
                if let Some(ref mut call) = self.active_call {
                    call.end_reason = Some(reason);
                    call.session.on_call_discarded(reason);
                }
                self.teardown_call();
            }
            enums::PhoneCall::Empty(_) => {}
        }
    }

    fn dispatch_call_action(&mut self, action: CallAction) {
        let protocol = types::PhoneCallProtocol {
            udp_p2p: true,
            udp_reflector: true,
            min_layer: VOIP_MIN_LAYER,
            max_layer: VOIP_MAX_LAYER,
            library_versions: vec!["5.0.0".to_owned()],
        };
        match action {
            CallAction::RequestCall {
                user_id,
                random_id,
                g_a_hash,
                video,
                ..
            } => {
                let access_hash = self.access_hash_for(ChatId::User(user_id));
                let req = functions::phone::RequestCall {
                    video,
                    user_id: enums::InputUser::InputUser(types::InputUser {
                        user_id,
                        access_hash,
                    }),
                    random_id,
                    g_a_hash: g_a_hash.to_vec(),
                    protocol,
                };
                self.send_rpc_tracked(&req, PendingRpc::RequestCall);
            }
            CallAction::ReceivedCall {
                call_id,
                access_hash,
            } => {
                let req = functions::phone::ReceivedCall {
                    peer: types::InputPhoneCall {
                        id: call_id,
                        access_hash,
                    },
                };
                self.send_rpc_tracked(&req, PendingRpc::ReceivedCall);
            }
            CallAction::AcceptCall {
                call_id,
                access_hash,
                g_b,
            } => {
                let req = functions::phone::AcceptCall {
                    peer: types::InputPhoneCall {
                        id: call_id,
                        access_hash,
                    },
                    g_b,
                    protocol,
                };
                self.send_rpc_tracked(&req, PendingRpc::AcceptCall);
            }
            CallAction::ConfirmCall {
                call_id,
                access_hash,
                g_a,
                key_fingerprint,
            } => {
                let req = functions::phone::ConfirmCall {
                    peer: types::InputPhoneCall {
                        id: call_id,
                        access_hash,
                    },
                    g_a,
                    key_fingerprint,
                    protocol,
                };
                self.send_rpc_tracked(&req, PendingRpc::ConfirmCall);
            }
            CallAction::DiscardCall {
                call_id,
                access_hash,
                duration,
                reason,
                connection_id,
                video,
            } => {
                let tl_reason = match reason {
                    CallEndReason::Missed => {
                        enums::PhoneCallDiscardReason::Missed(types::PhoneCallDiscardReasonMissed)
                    }
                    CallEndReason::Busy => {
                        enums::PhoneCallDiscardReason::Busy(types::PhoneCallDiscardReasonBusy)
                    }
                    CallEndReason::Disconnect => enums::PhoneCallDiscardReason::Disconnect(
                        types::PhoneCallDiscardReasonDisconnect,
                    ),
                    CallEndReason::Hangup => {
                        enums::PhoneCallDiscardReason::Hangup(types::PhoneCallDiscardReasonHangup)
                    }
                };
                let req = functions::phone::DiscardCall {
                    video,
                    peer: types::InputPhoneCall {
                        id: call_id,
                        access_hash,
                    },
                    duration,
                    reason: tl_reason,
                    connection_id,
                };
                self.send_rpc_tracked(&req, PendingRpc::DiscardCall);
            }
            CallAction::SendSignalingData {
                call_id,
                access_hash,
                data,
            } => {
                let req = functions::phone::SendSignalingData {
                    peer: types::InputPhoneCall {
                        id: call_id,
                        access_hash,
                    },
                    data,
                };
                self.send_rpc_tracked(&req, PendingRpc::SendSignalingData);
            }
        }
    }

    fn start_call_media(&mut self) {
        self.voice_player.stop(&mut self.audio);
        let Some(ref mut call) = self.active_call else {
            return;
        };
        if call.udp.is_none() {
            let bind = SocketAddr::from(([0, 0, 0, 0], 0));
            if let Ok(sock) = sockets().bind_udp(bind) {
                call.udp = Some(sock);
            }
        }
        if call.bg_lease.is_none() {
            call.bg_lease = Some(acquire_background_work("Active Telegram call"));
        }
        let _ = self.audio.start_capture(AudioMode::Call);
        let _ = self.audio.start_playback();
    }

    fn teardown_call(&mut self) {
        self.audio.stop_capture();
        self.audio.stop_playback();
        self.active_call = None;
        self.mark_dirty();
    }

    fn tick_active_call(&mut self, now_ms: u64) {
        let Some(ref mut call) = self.active_call else {
            return;
        };
        if let Some(ref mut udp) = call.udp {
            let mut buf = [0u8; 2048];
            for _ in 0..MAX_UDP_READS_PER_TICK {
                match udp.try_recv_from(&mut buf) {
                    Ok((n, from)) => {
                        if let Ok(replies) = call.session.on_udp_datagram(from, &buf[..n], now_ms) {
                            send_udp_datagrams_on(udp, &replies);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        let mut frame = [0.0_f32; FRAME_SAMPLES_20MS];
        while self.audio.pop_capture_frame_20ms(&mut frame) {
            let mut entropy = [0u8; 32];
            if fill_random(&mut entropy).is_ok()
                && let Ok(Some(pkt)) = call.session.push_capture_pcm_20ms(&frame, now_ms, &entropy)
            {
                send_udp_datagrams(&mut call.udp, &[pkt]);
            }
        }
        while self.audio.playback_queued() < CALL_AUDIO_TARGET_BUFFER {
            let mut out = [0.0_f32; FRAME_SAMPLES_20MS];
            call.session.pull_playback_pcm_20ms(&mut out, now_ms);
            if self.audio.push_playback(&out) == 0 {
                break;
            }
        }
        let mut entropy = [0u8; 32];
        if fill_random(&mut entropy).is_ok() {
            let outbound = call.session.tick(now_ms, &entropy);
            send_udp_datagrams(&mut call.udp, &outbound);
        }
        self.mark_dirty();
    }

    fn pump_media_transfers(&mut self) {
        if let Some(dl) = self.media.next_download_part() {
            if dl.dc_id == self.session.home_dc.bare_id() {
                self.send_rpc_tracked(&dl.request, PendingRpc::DownloadPart { job_id: dl.job_id });
            } else {
                self.ensure_media_link(dl.dc_id);
                if let Some(ref mut mlink) = self.media_link
                    && mlink.is_ready()
                    && let Ok(req_id) = mlink.send_rpc(&dl.request)
                {
                    self.media_pending_rpcs.insert(req_id, dl.job_id);
                } else {
                    self.media.reset_downloads_for_dc(dl.dc_id);
                }
            }
        }
        if let Some(ul) = self.media.next_upload_part() {
            if let Ok(req_id) = self.link.send_rpc_raw(&ul.query) {
                self.pending_rpcs
                    .insert(req_id, PendingRpc::UploadPart { job_id: ul.job_id });
            } else {
                self.media.on_upload_error(ul.job_id);
            }
        }
    }

    fn ensure_media_link(&mut self, dc_id: i16) {
        let target = DcId(dc_id.max(1));
        if self
            .media_link
            .as_ref()
            .is_some_and(|link| link.dc_id() == target)
        {
            return;
        }
        let config = DcLinkConfig {
            env: self.session.env,
            dc_id: target,
            purpose: LinkPurpose::Media,
            connection: build_connection_config(self.session.api_id),
        };
        let mut link = DcLink::new(config, None);
        link.connect_now(unix_time_ms());
        self.media_link = Some(link);
    }

    fn tick_media_link(&mut self, now_ms: u64) {
        let Some(ref mut mlink) = self.media_link else {
            return;
        };
        let events = mlink.tick(now_ms);
        for event in events {
            match event {
                DcEvent::Ready { dc_id, .. } => {
                    self.media.reset_downloads_for_dc(dc_id.bare_id());
                }
                DcEvent::RpcResult { req_msg_id, body } => {
                    if let Some(job_id) = self.media_pending_rpcs.remove(&req_msg_id)
                        && let Ok(file) = enums::upload::File::from_bytes(&body)
                    {
                        self.media.on_download_result(job_id, file);
                    }
                }
                DcEvent::RpcError { req_msg_id, error } => {
                    if let Some(job_id) = self.media_pending_rpcs.remove(&req_msg_id)
                        && let Some(next_dc) = self.media.on_download_error(job_id, &error)
                    {
                        self.ensure_media_link(next_dc);
                    }
                }
                DcEvent::Disconnected { dc_id, .. } => {
                    self.media_pending_rpcs.clear();
                    self.media.reset_downloads_for_dc(dc_id.bare_id());
                }
                DcEvent::Update(_) | DcEvent::AuthKeyInvalid { .. } => {}
            }
        }
    }

    fn drain_completed_downloads(&mut self) {
        while let Some(done) = self.media.pop_completed_download() {
            self.apply_completed_download(done);
            self.mark_dirty();
        }
    }

    fn apply_completed_download(&mut self, done: CompletedDownload) {
        match done.target {
            DownloadTarget::CloudPhoto {
                chat, message_id, ..
            } => {
                if let Some(list) = self.messages.get_mut(&chat.stable_key())
                    && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
                    && let Some(MessageAttachment::Photo { ref mut bytes, .. }) = msg.attachment
                {
                    *bytes = Some(done.bytes);
                }
            }
            DownloadTarget::CloudDocument {
                chat,
                message_id,
                is_voice,
                ..
            } => {
                if let Some(list) = self.messages.get_mut(&chat.stable_key())
                    && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
                {
                    match (&mut msg.attachment, is_voice) {
                        (Some(MessageAttachment::VoiceNote { ogg_bytes, .. }), true) => {
                            *ogg_bytes = Some(done.bytes);
                        }
                        (Some(MessageAttachment::Document { downloaded, .. }), false) => {
                            *downloaded = true;
                        }
                        _ => {}
                    }
                }
            }
            DownloadTarget::SecretFile {
                chat_id,
                message_id,
                is_photo,
                is_voice,
                ..
            } => {
                if let Some(list) = self.secret_messages.get_mut(&chat_id)
                    && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
                {
                    match (&mut msg.attachment, is_photo, is_voice) {
                        (Some(MessageAttachment::Photo { bytes, .. }), true, _) => {
                            *bytes = Some(done.bytes);
                        }
                        (Some(MessageAttachment::VoiceNote { ogg_bytes, .. }), _, true) => {
                            *ogg_bytes = Some(done.bytes);
                        }
                        (Some(MessageAttachment::Document { downloaded, .. }), false, false) => {
                            *downloaded = true;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn drain_ready_uploads(&mut self) {
        while let Some(ready) = self.media.pop_ready_upload() {
            match ready {
                ReadyUpload::Cloud {
                    input_file,
                    payload,
                } => {
                    self.send_uploaded_cloud_media(input_file, payload);
                }
                ReadyUpload::Secret {
                    input_file,
                    payload,
                } => {
                    self.send_uploaded_secret_media(input_file, payload);
                }
            }
        }
    }

    fn send_uploaded_cloud_media(&mut self, input_file: enums::InputFile, payload: UploadPayload) {
        let (chat, media, caption, random_id) = match payload {
            UploadPayload::CloudPhoto {
                chat,
                caption,
                random_id,
                ..
            } => (
                chat,
                enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
                    spoiler: false,
                    live_photo: false,
                    file: input_file,
                    stickers: None,
                    ttl_seconds: None,
                    video: None,
                })),
                caption,
                random_id,
            ),
            UploadPayload::CloudDocument {
                chat,
                file_name,
                mime_type,
                caption,
                random_id,
                ..
            } => (
                chat,
                enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
                    nosound_video: false,
                    force_file: false,
                    spoiler: false,
                    file: input_file,
                    thumb: None,
                    mime_type,
                    attributes: vec![enums::DocumentAttribute::Filename(
                        types::DocumentAttributeFilename { file_name },
                    )],
                    stickers: None,
                    video_cover: None,
                    video_timestamp: None,
                    ttl_seconds: None,
                })),
                caption,
                random_id,
            ),
            UploadPayload::CloudVoice {
                chat,
                duration_secs,
                waveform,
                random_id,
            } => (
                chat,
                enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
                    nosound_video: false,
                    force_file: false,
                    spoiler: false,
                    file: input_file,
                    thumb: None,
                    mime_type: "audio/ogg".to_owned(),
                    attributes: vec![enums::DocumentAttribute::Audio(Box::new(
                        types::DocumentAttributeAudio {
                            voice: true,
                            duration: duration_secs,
                            title: None,
                            performer: None,
                            waveform: Some(waveform),
                        },
                    ))],
                    stickers: None,
                    video_cover: None,
                    video_timestamp: None,
                    ttl_seconds: None,
                })),
                String::new(),
                random_id,
            ),
            _ => return,
        };
        let Some(peer) = self.input_peer_for(chat) else {
            return;
        };
        let req = functions::messages::SendMedia {
            silent: false,
            background: false,
            clear_draft: true,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer,
            reply_to: None,
            media,
            message: caption,
            random_id,
            reply_markup: None,
            entities: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
            suggested_post: None,
        };
        self.send_rpc_tracked(&req, PendingRpc::SendMedia { chat, random_id });
    }

    fn send_uploaded_secret_media(
        &mut self,
        input_file: enums::InputEncryptedFile,
        payload: UploadPayload,
    ) {
        let now_secs = unix_time_secs() as i32;
        let (chat_id, random_id, caption, media_res) = match payload {
            UploadPayload::SecretPhoto {
                chat_id,
                meta,
                dims,
                caption,
                random_id,
            } => (
                chat_id,
                random_id,
                caption.clone(),
                build_photo_media(
                    &meta,
                    PhotoDimensions {
                        thumb: &[],
                        thumb_w: 0,
                        thumb_h: 0,
                        width: dims.0,
                        height: dims.1,
                    },
                    caption,
                ),
            ),
            UploadPayload::SecretDocument {
                chat_id,
                meta,
                file_name,
                mime_type,
                caption,
                random_id,
            } => (
                chat_id,
                random_id,
                caption.clone(),
                build_document_media(
                    &meta,
                    DocumentDescriptor {
                        thumb: &[],
                        thumb_w: 0,
                        thumb_h: 0,
                        mime_type,
                        attributes: vec![SecretDocAttr::Filename(SecretFilenameAttr { file_name })],
                        caption,
                    },
                ),
            ),
            UploadPayload::SecretVoice {
                chat_id,
                meta,
                duration_secs,
                waveform,
                random_id,
            } => (
                chat_id,
                random_id,
                String::new(),
                build_document_media(
                    &meta,
                    DocumentDescriptor {
                        thumb: &[],
                        thumb_w: 0,
                        thumb_h: 0,
                        mime_type: "audio/ogg".to_owned(),
                        attributes: vec![build_voice_note_attribute(
                            duration_secs,
                            Some(&waveform),
                        )],
                        caption: String::new(),
                    },
                ),
            ),
            _ => return,
        };
        let Ok(media) = media_res else {
            return;
        };
        let Some(chat) = self.secret_chats.iter_mut().find(|c| c.id().0 == chat_id) else {
            return;
        };
        let mut entropy = [0u8; 64];
        if fill_random(&mut entropy).is_err() {
            return;
        }
        let secret_msg = SecretMessage {
            random_id,
            ttl: chat.ttl_seconds(),
            text: caption,
            media: Some(media),
            entities: None,
            reply_to_random_id: None,
            grouped_id: None,
            silent: false,
            no_webpage: false,
        };
        if let Ok(data) = chat.encrypt_message(secret_msg, &entropy, now_secs) {
            let access_hash = chat.access_hash();
            let req = functions::messages::SendEncryptedFile {
                silent: false,
                peer: types::InputEncryptedChat {
                    chat_id,
                    access_hash,
                },
                random_id,
                data,
                file: input_file,
            };
            self.send_rpc_tracked(&req, PendingRpc::SendEncryptedFile { chat_id, random_id });
            let _ = save_secrets(&self.secret_chats);
        }
    }

    fn maybe_register_push(&mut self) {
        if !matches!(self.auth_stage, AuthStage::Authorized) || !self.link.is_ready() {
            return;
        }
        let Some(tok) = push_token() else {
            return;
        };
        if self.registered_push_token.as_deref() == Some(tok.token.as_str()) {
            return;
        }
        let token_type = match tok.platform {
            PushPlatform::Apns => 1,
            PushPlatform::Fcm => 2,
            PushPlatform::ApnsVoip => 9,
            PushPlatform::WebPush => 10,
            PushPlatform::LocalOnly => return,
        };
        let req = functions::account::RegisterDevice {
            no_muted: false,
            token_type,
            token: tok.token.clone(),
            app_sandbox: false,
            secret: Vec::new(),
            other_uids: Vec::new(),
        };
        self.send_rpc_tracked(&req, PendingRpc::RegisterDevice { token: tok.token });
    }

    fn maybe_notify(&mut self, title: &str, body: &str, chat: ChatId) {
        if self.active_chat == Some(chat) {
            return;
        }
        self.notify_counter = self.notify_counter.wrapping_add(1);
        let req = NotifyRequest::new(format!("cg_{}", self.notify_counter), title, body);
        default_notifier().notify(req);
    }

    fn ingest_users_chats(&mut self, users: &[enums::User], chats: &[enums::Chat]) {
        for user in users {
            if let Some(rec) = extract_user_record(user) {
                self.users.insert(rec.id, rec);
            }
        }
        for chat in chats {
            if let Some(rec) = extract_chat_record(chat) {
                self.chats.insert(rec.id, rec);
            }
        }
    }

    fn ingest_message(&mut self, msg: &enums::Message, now_secs: i32, notify: bool) {
        let Some((chat_id, chat_msg, download)) =
            extract_chat_message(msg, &self.users, &self.chats, now_secs)
        else {
            return;
        };
        if let Some(target) = download {
            let key = format!("cloud_{}_{}", chat_id.stable_key(), chat_msg.id);
            self.media.enqueue_download(key, target);
        }
        if notify && !chat_msg.outgoing {
            self.maybe_notify(&chat_msg.sender_name, &message_preview(&chat_msg), chat_id);
        }
        self.append_message(chat_id, chat_msg);
    }

    fn append_message(&mut self, chat: ChatId, msg: ChatMessage) {
        let key = chat.stable_key();
        let preview = message_preview(&msg);
        let date = msg.date;
        let time_label = msg.time_label.clone();
        let sender_name = msg.sender_name.clone();
        let list = self.messages.entry(key).or_default();
        if let Some(existing) = list.iter_mut().find(|m| m.id == msg.id) {
            *existing = msg;
        } else {
            list.push(msg);
            list.sort_by_key(|m| (m.date, m.id));
        }
        if let Some(dialog) = self.dialogs.get_mut(&key) {
            if date >= dialog.last_date {
                dialog.preview = preview;
                dialog.last_date = date;
                dialog.time_label = time_label;
            }
        } else if !chat.is_secret() {
            self.dialogs.insert(
                key,
                DialogSummary {
                    id: chat,
                    title: sender_name,
                    username: None,
                    preview,
                    time_label,
                    last_date: date,
                    unread_count: 0,
                    pinned: false,
                    muted: false,
                    online: false,
                    activity_label: None,
                    is_secret: false,
                    secret_status: None,
                    avatar_color: (key.unsigned_abs() % 8) as u8,
                    avatar_bytes: None,
                    folder_id: 0,
                    supports_calls: matches!(chat, ChatId::User(_)),
                    access_hash: self.access_hash_for(chat),
                },
            );
        }
        self.mark_dirty();
    }

    fn remove_cloud_message(&mut self, chat: ChatId, message_id: i64) {
        if let Some(list) = self.messages.get_mut(&chat.stable_key()) {
            list.retain(|m| m.id != message_id);
            self.mark_dirty();
        }
    }

    fn apply_local_reaction(&mut self, chat: ChatId, message_id: i64, emoji: String) {
        if let Some(list) = self.messages.get_mut(&chat.stable_key())
            && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
        {
            if let Some(pos) = msg.reactions.iter().position(|r| r.emoji == emoji) {
                if msg.reactions[pos].chosen {
                    msg.reactions[pos].chosen = false;
                    msg.reactions[pos].count = msg.reactions[pos].count.saturating_sub(1);
                    if msg.reactions[pos].count == 0 {
                        msg.reactions.remove(pos);
                    }
                } else {
                    msg.reactions[pos].chosen = true;
                    msg.reactions[pos].count += 1;
                }
            } else {
                msg.reactions.push(MessageReaction {
                    emoji,
                    count: 1,
                    chosen: true,
                });
            }
            self.mark_dirty();
        }
    }

    fn update_typing(&mut self, chat_key: i64, label: Option<String>, now_ms: u64) {
        if let Some(text) = label {
            self.typing_labels.insert(
                chat_key,
                (text.clone(), now_ms.saturating_add(TYPING_EXPIRY_MS)),
            );
            if let Some(d) = self.dialogs.get_mut(&chat_key) {
                d.activity_label = Some(text);
            }
        } else {
            self.typing_labels.remove(&chat_key);
            if let Some(d) = self.dialogs.get_mut(&chat_key) {
                d.activity_label = None;
            }
        }
        self.mark_dirty();
    }

    fn prune_typing(&mut self, now_ms: u64) {
        let mut expired = Vec::new();
        for (&key, (_, deadline)) in &self.typing_labels {
            if now_ms >= *deadline {
                expired.push(key);
            }
        }
        for key in expired {
            self.typing_labels.remove(&key);
            if let Some(d) = self.dialogs.get_mut(&key) {
                d.activity_label = None;
            }
            self.mark_dirty();
        }
    }

    fn upsert_secret_chat(&mut self, chat: SecretChat) {
        if let Some(existing) = self.secret_chats.iter_mut().find(|c| c.id() == chat.id()) {
            *existing = chat;
        } else {
            self.secret_chats.push(chat);
        }
    }

    fn seed_secret_dialogs(&mut self) {
        let now_secs = unix_time_secs() as i32;
        for chat in &self.secret_chats {
            let cid = ChatId::Secret(chat.id().0);
            let title = self.users.get(&chat.peer_user_id()).map_or_else(
                || format!("Secret #{}", chat.id().0),
                UserRecord::display_name,
            );
            let status = match chat.state() {
                SecretChatState::Active => "Active",
                SecretChatState::WaitingDhConfig
                | SecretChatState::Requested
                | SecretChatState::WaitingAccept => "Waiting for peer",
                SecretChatState::Discarded => "Discarded",
            };
            let last_msg = self
                .secret_messages
                .get(&chat.id().0)
                .and_then(|list| list.last());
            let (preview, last_date) = last_msg.map_or_else(
                || (status.to_owned(), chat.key_created_at()),
                |m| (message_preview(m), m.date),
            );
            self.dialogs.insert(
                cid.stable_key(),
                DialogSummary {
                    id: cid,
                    title,
                    username: None,
                    preview,
                    time_label: format_time_label(last_date, now_secs),
                    last_date,
                    unread_count: 0,
                    pinned: false,
                    muted: false,
                    online: false,
                    activity_label: None,
                    is_secret: true,
                    secret_status: Some(status.to_owned()),
                    avatar_color: (cid.stable_key().unsigned_abs() % 8) as u8,
                    avatar_bytes: None,
                    folder_id: 0,
                    supports_calls: false,
                    access_hash: chat.access_hash(),
                },
            );
        }
    }

    fn input_peer_for(&self, chat: ChatId) -> Option<enums::InputPeer> {
        match chat {
            ChatId::User(id) => Some(enums::InputPeer::User(types::InputPeerUser {
                user_id: id,
                access_hash: self.access_hash_for(chat),
            })),
            ChatId::Group(id) => Some(enums::InputPeer::Chat(types::InputPeerChat { chat_id: id })),
            ChatId::Channel(id) => Some(enums::InputPeer::Channel(types::InputPeerChannel {
                channel_id: id,
                access_hash: self.access_hash_for(chat),
            })),
            ChatId::Secret(_) => None,
        }
    }

    fn access_hash_for(&self, chat: ChatId) -> i64 {
        match chat {
            ChatId::User(id) => self.users.get(&id).map_or_else(
                || {
                    self.dialogs
                        .get(&chat.stable_key())
                        .map_or(0, |d| d.access_hash)
                },
                |u| u.access_hash,
            ),
            ChatId::Channel(id) => self.chats.get(&id).map_or_else(
                || {
                    self.dialogs
                        .get(&chat.stable_key())
                        .map_or(0, |d| d.access_hash)
                },
                |c| c.access_hash,
            ),
            ChatId::Group(_) | ChatId::Secret(_) => 0,
        }
    }

    fn send_rpc_tracked<F: TlFunction>(&mut self, func: &F, pending: PendingRpc) {
        if !self.link.is_ready() {
            return;
        }
        match self.link.send_rpc(func) {
            Ok(msg_id) => {
                self.pending_rpcs.insert(msg_id, pending);
            }
            Err(err) => {
                self.status_banner = Some(err.to_string());
                self.mark_dirty();
            }
        }
    }

    fn persist_sync(&mut self) {
        self.session.pts = self.sync.pts;
        self.session.qts = self.sync.qts;
        self.session.seq = self.sync.seq;
        self.session.date = self.sync.date;
        let _ = save_session(&self.session);
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    fn rebuild_snapshot(&mut self) {
        let mut dialogs: Vec<DialogSummary> = self.dialogs.values().cloned().collect();
        dialogs.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.last_date.cmp(&a.last_date))
        });

        let playing_state = self.voice_player.state();
        let mut active_messages = match self.active_chat {
            Some(ChatId::Secret(id)) => self.secret_messages.get(&id).cloned().unwrap_or_default(),
            Some(chat) => self
                .messages
                .get(&chat.stable_key())
                .cloned()
                .unwrap_or_default(),
            None => Vec::new(),
        };
        if let (Some(open_chat), Some((play_chat, play_msg, progress))) =
            (self.active_chat, playing_state)
            && open_chat == play_chat
        {
            for msg in &mut active_messages {
                if msg.id == play_msg
                    && let Some(MessageAttachment::VoiceNote {
                        ref mut playing,
                        progress: ref mut prog,
                        ..
                    }) = msg.attachment
                {
                    *playing = true;
                    *prog = progress;
                }
            }
        }

        let active_secret_info = match self.active_chat {
            Some(ChatId::Secret(id)) => self.build_secret_info(id),
            _ => None,
        };

        let now_ms = unix_time_ms();
        let active_call = self.active_call.as_ref().map(|call| {
            let m = call.session.metrics(now_ms);
            VoipCallView {
                peer_name: call.peer_name.clone(),
                peer_user_id: call.session.peer_id(),
                state: m.state,
                media: call.media,
                duration_secs: m.duration_secs,
                rtt_ms: m.rtt_ms,
                loss_rate: m.loss_rate,
                jitter_ms: m.jitter_ms,
                bitrate_bps: m.bitrate_bps,
                mic_level: self.audio.mic_level(),
                muted: m.muted,
                speaker: m.speaker,
                peer_muted: call.session.is_peer_muted(),
                emojis: m.emojis,
                active_endpoint: m.active_endpoint,
                end_reason: call.end_reason,
            }
        });

        let profile = self.session.user_id.map(|uid| {
            let push_status = match push_token() {
                Some(tok) => format!("{:?} registered", tok.platform),
                None => "Local only".to_owned(),
            };
            extract_account_profile(
                self.users.get(&uid),
                uid,
                self.session.home_dc,
                self.session.env,
                push_status,
                cached_blob_count(),
                self.secret_chats.len(),
            )
        });

        let recording_secs = if self.recording_voice {
            (now_ms.saturating_sub(self.recording_started_ms) / 1_000) as u32
        } else {
            0
        };

        self.cached_snapshot = AppSnapshot {
            connection: self.connection.clone(),
            auth: self.auth_stage.clone(),
            profile,
            folders: self.folders.clone(),
            active_folder_id: self.active_folder_id,
            dialogs,
            active_chat: self.active_chat,
            active_messages,
            active_secret_info,
            active_call,
            contacts: self.contacts.clone(),
            search_results: self.search_results.clone(),
            recording_voice: self.recording_voice,
            recording_secs,
            recording_level: if self.recording_voice {
                self.audio.mic_level()
            } else {
                0.0
            },
            status_banner: self.status_banner.clone(),
            saved_api_id: (self.session.api_id > 0).then_some(self.session.api_id),
            dark_theme_override: self.dark_theme_override,
        };
    }

    fn build_secret_info(&self, chat_id: i32) -> Option<SecretChatInfo> {
        let chat = self.secret_chats.iter().find(|c| c.id().0 == chat_id)?;
        let peer_name = self
            .users
            .get(&chat.peer_user_id())
            .map_or_else(|| format!("Secret #{chat_id}"), UserRecord::display_name);
        let state_label = match chat.state() {
            SecretChatState::Active => "Active",
            SecretChatState::WaitingDhConfig
            | SecretChatState::Requested
            | SecretChatState::WaitingAccept => "Waiting for peer",
            SecretChatState::Discarded => "Discarded",
        };
        Some(SecretChatInfo {
            chat_id,
            peer_name,
            state_label: state_label.to_owned(),
            layer: chat.layer(),
            peer_layer: chat.peer_layer(),
            ttl_seconds: chat.ttl_seconds(),
            messages_since_rekey: chat.messages_since_rekey(),
            hex_fingerprint: chat.hex_fingerprint().unwrap_or_default(),
            identicon: chat.identicon_grid(),
            is_active: chat.state() == SecretChatState::Active,
        })
    }
}

fn build_connection_config(api_id: i32) -> ConnectionConfig {
    ConnectionConfig {
        api_id,
        device_model: "Cranpose".to_owned(),
        system_version: "Cranpose".to_owned(),
        app_version: APP_VERSION.to_owned(),
        system_lang_code: "en".to_owned(),
        lang_pack: String::new(),
        lang_code: "en".to_owned(),
    }
}

fn empty_snapshot() -> AppSnapshot {
    AppSnapshot {
        connection: ConnectionStatus::Disconnected,
        auth: AuthStage::NeedsApiCredentials {
            env: Environment::Production,
        },
        profile: None,
        folders: Vec::new(),
        active_folder_id: 0,
        dialogs: Vec::new(),
        active_chat: None,
        active_messages: Vec::new(),
        active_secret_info: None,
        active_call: None,
        contacts: Vec::new(),
        search_results: Vec::new(),
        recording_voice: false,
        recording_secs: 0,
        recording_level: 0.0,
        status_banner: None,
        saved_api_id: None,
        dark_theme_override: None,
    }
}

fn empty_media_meta() -> EncryptedMediaMeta {
    EncryptedMediaMeta {
        key: [0u8; 32],
        iv: [0u8; 32],
        key_fingerprint: 0,
        original_size: 0,
    }
}

fn extract_secret_media(
    chat_id: i32,
    message_id: i64,
    msg: &SecretMessage,
    enc_file: Option<&enums::EncryptedFile>,
) -> (Option<MessageAttachment>, Option<DownloadTarget>) {
    let Some(ref media) = msg.media else {
        return (None, None);
    };
    let file_info = enc_file.and_then(|ef| match ef {
        enums::EncryptedFile::EncryptedFile(f) => Some((f.id, f.access_hash, f.dc_id as i16)),
        enums::EncryptedFile::Empty(_) => None,
    });
    match media {
        SecretDecryptedMedia::PhotoV45(p) => {
            let mut key = [0u8; 32];
            let mut iv = [0u8; 32];
            let target = if p.key.len() == 32 && p.iv.len() == 32 {
                key.copy_from_slice(&p.key);
                iv.copy_from_slice(&p.iv);
                file_info.map(|(file_id, access_hash, dc_id)| DownloadTarget::SecretFile {
                    chat_id,
                    message_id,
                    file_id,
                    access_hash,
                    dc_id,
                    meta: EncryptedMediaMeta {
                        key,
                        iv,
                        key_fingerprint: crangram_crypto::encrypted_file_key_fingerprint(&key, &iv),
                        original_size: p.size.max(0) as usize,
                    },
                    is_photo: true,
                    is_voice: false,
                })
            } else {
                None
            };
            let thumb = (!p.thumb.is_empty()).then(|| p.thumb.clone());
            (
                Some(MessageAttachment::Photo {
                    bytes: thumb,
                    width: p.w,
                    height: p.h,
                    caption: p.caption.clone(),
                }),
                target,
            )
        }
        SecretDecryptedMedia::DocumentV143(d) => {
            let mut file_name = "encrypted_file".to_owned();
            let mut voice_info: Option<(i32, Vec<f32>)> = None;
            for attr in &d.attributes {
                match attr {
                    SecretDocAttr::Filename(f) => file_name.clone_from(&f.file_name),
                    SecretDocAttr::AudioV46(a) if a.voice => {
                        let bars = a
                            .waveform
                            .as_deref()
                            .map_or_else(|| vec![0.2; 32], |raw| extract_waveform_bars(raw, 32));
                        voice_info = Some((a.duration, bars));
                    }
                    _ => {}
                }
            }
            let is_voice = voice_info.is_some();
            let target = if d.key.len() == 32 && d.iv.len() == 32 {
                let mut key = [0u8; 32];
                let mut iv = [0u8; 32];
                key.copy_from_slice(&d.key);
                iv.copy_from_slice(&d.iv);
                file_info.map(|(file_id, access_hash, dc_id)| DownloadTarget::SecretFile {
                    chat_id,
                    message_id,
                    file_id,
                    access_hash,
                    dc_id,
                    meta: EncryptedMediaMeta {
                        key,
                        iv,
                        key_fingerprint: crangram_crypto::encrypted_file_key_fingerprint(&key, &iv),
                        original_size: d.size.max(0) as usize,
                    },
                    is_photo: false,
                    is_voice,
                })
            } else {
                None
            };
            let attachment = if let Some((duration_secs, waveform)) = voice_info {
                MessageAttachment::VoiceNote {
                    duration_secs,
                    waveform,
                    playing: false,
                    progress: 0.0,
                    ogg_bytes: None,
                }
            } else {
                MessageAttachment::Document {
                    file_name,
                    mime_type: d.mime_type.clone(),
                    size_bytes: d.size,
                    downloaded: false,
                }
            };
            (Some(attachment), target)
        }
        SecretDecryptedMedia::GeoPoint(g) => (
            Some(MessageAttachment::GeoPoint {
                lat: g.lat,
                lon: g.long,
            }),
            None,
        ),
        _ => (None, None),
    }
}

fn send_udp_datagrams(slot: &mut Option<UdpSocketHandle>, packets: &[OutboundDatagram]) {
    if let Some(ref mut udp) = *slot {
        send_udp_datagrams_on(udp, packets);
    }
}

fn send_udp_datagrams_on(udp: &mut UdpSocketHandle, packets: &[OutboundDatagram]) {
    for pkt in packets {
        let _ = udp.try_send_to(&pkt.bytes, pkt.to);
    }
}

fn random_i64() -> i64 {
    let mut buf = [0u8; 8];
    let _ = fill_random(&mut buf);
    i64::from_le_bytes(buf)
}

fn random_i32() -> i32 {
    let mut buf = [0u8; 4];
    let _ = fill_random(&mut buf);
    i32::from_le_bytes(buf)
}

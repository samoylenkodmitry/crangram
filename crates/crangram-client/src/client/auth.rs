//! Authentication, QR login migration, DC redirection retry, and logout lifecycle.

mod verification;
use crangram_crypto::{SrpParams, compute_srp_proof};
use crangram_mtproto::{DcId, Environment, RpcErrorInfo};
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
};
use cranpose_services::{fill_random, unix_time_ms, unix_time_secs};
pub(super) use verification::{
    VerificationRpc, change_email, on_reset_error, on_verification, resend, reset_email,
    submit_email,
};
use zeroize::Zeroize;

use super::{PendingRpc, TelegramClient, accounts, sync, transfers};
use crate::{
    model::{AuthStage, CodeDelivery, ConnectionStatus, JoinNotification, RegistrationTerms},
    storage::{clear_all_secret_messages, clear_drafts, clear_secrets},
    updates::{SyncState, base64url_encode, extract_user_record, format_rpc_error},
};

// Keep the challenge out of UI snapshots. Only the client completes a verified login.
pub(super) struct PhoneChallenge {
    phone: String,
    hash: zeroize::Zeroizing<String>,
}

pub(crate) enum PendingAuthRetry {
    SendCode {
        phone: String,
    },
    SignIn {
        phone: String,
        phone_code_hash: String,
        code: String,
    },
    ExportLoginToken,
    InitPasskeyLogin,
    FinishPasskeyLogin {
        assertion: Box<crate::PasskeyLoginAssertion>,
    },
}

pub(crate) fn handle_set_api_credentials(
    c: &mut TelegramClient,
    api_id: i32,
    api_hash: String,
    env: Environment,
) {
    if api_id <= 0 || api_hash.trim().is_empty() {
        c.auth_error = Some("Enter a valid numeric api_id and api_hash".to_owned());
        c.mark_dirty();
        return;
    }
    if c.accounts.return_to_account.is_none() {
        super::downloads::restore::clear(c);
        super::search_history::clear(c);
    } else {
        c.file_downloads.clear();
        c.recent_searches = super::search_history::RecentSearches::default();
    }
    c.phone_challenge = None;
    c.session.api_id = api_id;
    api_hash.trim().clone_into(&mut c.session.api_hash);
    c.session.env = env;
    c.session.home_dc = DcId(2);
    c.session.clear_auth();
    c.session.apply_bundled_api_credentials();
    c.pending_auth_retry = None;
    c.pending_import_login_token = None;
    c.auth_busy = false;
    c.auth_error = None;
    transfers::clear_pool(c);
    c.link.set_api_id(api_id);
    c.link.switch_target(env, c.session.home_dc, None);
    c.link.connect_now(unix_time_ms());
    c.auth_stage = AuthStage::EnterPhone { env };
    c.connection = ConnectionStatus::Connecting;
    accounts::persist_active_session(c);
    c.mark_dirty();
}

pub(crate) fn handle_submit_phone(c: &mut TelegramClient, phone: String) {
    if c.auth_busy || !matches!(c.auth_stage, AuthStage::EnterPhone { .. }) {
        return;
    }
    let trimmed = phone.trim().to_owned();
    if trimmed.is_empty() {
        return;
    }
    c.auth_error = None;
    if !c.link.is_ready() {
        c.pending_auth_retry = Some(PendingAuthRetry::SendCode { phone: trimmed });
        c.auth_busy = true;
        c.mark_dirty();
        return;
    }
    send_code_rpc(c, trimmed);
}

fn send_code_rpc(c: &mut TelegramClient, phone: String) {
    c.auth_busy = true;
    c.auth_error = None;
    c.pending_auth_retry = Some(PendingAuthRetry::SendCode {
        phone: phone.clone(),
    });
    let req = functions::auth::SendCode {
        phone_number: phone.clone(),
        api_id: c.session.api_id,
        api_hash: c.session.api_hash.clone(),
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
    send_auth_rpc(c, &req, PendingRpc::SendCode { phone });
    c.mark_dirty();
}

pub(crate) fn handle_submit_code(c: &mut TelegramClient, code: String) {
    if c.auth_busy {
        return;
    }
    let (AuthStage::EnterCode { delivery, .. }, Some(challenge)) =
        (&c.auth_stage, &c.phone_challenge)
    else {
        return;
    };
    match delivery {
        CodeDelivery::SetUpEmail | CodeDelivery::Firebase => return,
        CodeDelivery::ConfirmEmail(..) => return verification::confirm_email(c, code),
        _ => {}
    }
    let phone = challenge.phone.clone();
    let phone_code_hash = challenge.hash.to_string();
    let code = code.trim().to_owned();
    if code.is_empty() {
        return;
    }
    c.auth_error = None;
    if !c.link.is_ready() {
        c.pending_auth_retry = Some(PendingAuthRetry::SignIn {
            phone,
            phone_code_hash,
            code,
        });
        c.auth_busy = true;
        c.mark_dirty();
        return;
    }
    send_sign_in_rpc(c, phone, phone_code_hash, code);
}

fn send_sign_in_rpc(c: &mut TelegramClient, phone: String, phone_code_hash: String, code: String) {
    c.auth_busy = true;
    c.auth_error = None;
    c.pending_auth_retry = Some(PendingAuthRetry::SignIn {
        phone: phone.clone(),
        phone_code_hash: phone_code_hash.clone(),
        code: code.clone(),
    });
    let (phone_code, email_verification) = if matches!(
        c.auth_stage,
        AuthStage::EnterCode {
            delivery: CodeDelivery::Email(..) | CodeDelivery::EmailWithReset { .. },
            ..
        }
    ) {
        (None, Some(verification::email_code(code.clone())))
    } else {
        (Some(code.clone()), None)
    };
    let req = functions::auth::SignIn {
        phone_number: phone.clone(),
        phone_code_hash: phone_code_hash.clone(),
        phone_code,
        email_verification,
    };
    send_auth_rpc(
        c,
        &req,
        PendingRpc::SignIn {
            phone,
            phone_code_hash,
            code,
        },
    );
    c.mark_dirty();
}

pub(crate) fn handle_submit_password(c: &mut TelegramClient, password: crate::SensitiveText) {
    c.pending_password = Some(password.as_str().to_owned());
    request_password_info(c);
}

pub(crate) fn request_password_info(c: &mut TelegramClient) {
    c.auth_busy = true;
    c.auth_error = None;
    send_auth_rpc(
        c,
        &functions::account::GetPassword,
        PendingRpc::GetPasswordForLogin,
    );
    c.mark_dirty();
}

pub(crate) fn request_qr_token(c: &mut TelegramClient) {
    if !matches!(
        c.auth_stage,
        AuthStage::EnterPhone { .. } | AuthStage::EnterCode { .. } | AuthStage::QrLogin { .. }
    ) || c.pending_rpcs.values().any(is_qr_request)
    {
        return;
    }
    if matches!(c.auth_stage, AuthStage::EnterCode { .. }) {
        cancel_active_phone_challenge(c);
        c.pending_rpcs.retain(|_, rpc| {
            !matches!(
                rpc,
                PendingRpc::Verification(_)
                    | PendingRpc::SendCode { .. }
                    | PendingRpc::SignIn { .. }
            )
        });
    }
    c.pending_auth_retry = Some(PendingAuthRetry::ExportLoginToken);
    c.auth_error = None;
    c.auth_busy = true;
    if !c.link.is_ready() {
        c.mark_dirty();
        return;
    }
    let req = functions::auth::ExportLoginToken {
        api_id: c.session.api_id,
        api_hash: c.session.api_hash.clone(),
        except_ids: Vec::new(),
    };
    send_auth_rpc(c, &req, PendingRpc::ExportLoginToken);
    c.mark_dirty();
}

fn cancel_active_phone_challenge(c: &mut TelegramClient) {
    let Some(challenge) = c.phone_challenge.take() else {
        return;
    };
    if !c.link.is_ready() {
        return;
    }
    let req = functions::auth::CancelCode {
        phone_number: challenge.phone,
        phone_code_hash: challenge.hash.to_string(),
    };
    send_auth_rpc(c, &req, PendingRpc::CancelAuthCode);
}

pub(crate) fn back_to_phone(c: &mut TelegramClient) {
    if matches!(c.auth_stage, AuthStage::Register { .. }) && c.auth_busy {
        return;
    }
    if !matches!(
        c.auth_stage,
        AuthStage::Register { .. }
            | AuthStage::EnterPhone { .. }
            | AuthStage::EnterCode { .. }
            | AuthStage::QrLogin { .. }
    ) {
        return;
    }
    cancel_active_phone_challenge(c);
    // Ignore results from the abandoned screen, including an in-flight refresh.
    c.pending_rpcs.retain(|_, rpc| {
        !is_qr_request(rpc)
            && !matches!(
                rpc,
                PendingRpc::GetPasswordForLogin
                    | PendingRpc::Verification(_)
                    | PendingRpc::SendCode { .. }
                    | PendingRpc::SignIn { .. }
                    | PendingRpc::InitPasskeyLogin
                    | PendingRpc::FinishPasskeyLogin { .. }
            )
    });
    c.passkeys.pending_login = None;
    c.passkeys.busy = false;
    c.passkeys.error = None;
    c.pending_import_login_token = None;
    c.pending_auth_retry = None;
    c.auth_busy = false;
    c.auth_error = None;
    c.auth_stage = AuthStage::EnterPhone { env: c.session.env };
    c.mark_dirty();
}

pub(crate) fn on_ready_auth(c: &mut TelegramClient) {
    if let Some(token) = c.pending_import_login_token.take() {
        c.auth_busy = true;
        let req = functions::auth::ImportLoginToken { token };
        send_auth_rpc(c, &req, PendingRpc::ImportLoginToken);
        return;
    }
    if let Some(retry) = c.pending_auth_retry.take() {
        match retry {
            PendingAuthRetry::SendCode { phone } => send_code_rpc(c, phone),
            PendingAuthRetry::SignIn {
                phone,
                phone_code_hash,
                code,
            } => send_sign_in_rpc(c, phone, phone_code_hash, code),
            PendingAuthRetry::ExportLoginToken => request_qr_token(c),
            PendingAuthRetry::InitPasskeyLogin => super::passkeys::send_init_login_rpc(c),
            PendingAuthRetry::FinishPasskeyLogin { assertion } => {
                super::passkeys::send_finish_login_rpc(c, *assertion);
            }
        }
    }
}

pub(crate) fn handle_update_login_token(c: &mut TelegramClient) {
    if matches!(c.auth_stage, AuthStage::QrLogin { .. }) && !c.auth_busy {
        request_qr_token(c);
    }
}

pub(crate) fn handle_log_out(c: &mut TelegramClient) {
    accounts::handle_sign_out_active(c);
}

pub(crate) fn reset_in_memory_session_state(c: &mut TelegramClient) {
    c.app_lock.revoke_access();
    c.file_downloads.clear();
    c.recent_searches = super::search_history::RecentSearches::default();
    c.phone_challenge = None;
    super::voip::handle_hangup_call(c);
    c.active_call = None;
    c.call_ended_at_ms = None;
    c.call_config_json = None;
    c.voice_player.stop(&mut c.audio);
    super::voice_recorder::clear_state(c);
    c.media.clear();
    super::ephemeral_media::clear_all(c);
    c.effects_dice_emoji.clear();
    transfers::clear_pool(c);
    c.pending_rpcs.clear();
    c.pending_auth_retry = None;
    c.pending_import_login_token = None;
    c.auth_busy = false;
    c.auth_error = None;
    c.pending_password.zeroize();
    c.sync = SyncState::default();
    c.users.clear();
    c.chats.clear();
    c.dialogs.clear();
    c.pending_notification = None;
    c.mutes = super::mutes::Mutes::default();
    super::deep_link_preview::clear_state(c);
    super::extended_profile::clear_state(c);
    c.instant_view.reset();
    c.dialog_read_inbox_max_id.clear();
    c.has_more_dialogs = false;
    c.dialogs_loading = false;
    c.dialogs_offset_date = 0;
    c.dialogs_offset_id = 0;
    c.dialogs_offset_peer = enums::InputPeer::Empty(types::InputPeerEmpty);
    c.has_more_archived_dialogs = false;
    c.archived_dialogs_loading = false;
    c.archived_dialogs_loaded = false;
    c.archived_offset_date = 0;
    c.archived_offset_id = 0;
    c.archived_offset_peer = enums::InputPeer::Empty(types::InputPeerEmpty);
    c.messages.clear();
    c.individually_protected_messages.clear();
    c.history_pages.clear();
    c.history_loading = None;
    c.history_error = None;
    c.first_unread_id = None;
    c.pinned_messages.clear();
    c.pinned_loaded.clear();
    super::history_cleanup::clear_state(c);
    super::mentions::clear_state(c);
    c.in_chat_search = None;
    c.saved_browser = None;
    super::admin_log::clear_state(c);
    c.chat_stats.clear();
    c.community_discovery.clear();
    c.channel_feed.clear();
    c.stories.clear();
    c.posted_alerts.clear();
    c.member_directory = None;
    c.calendar = None;
    c.jump_target_message_id = None;
    c.linked_playback = None;
    c.chat_info = None;
    c.channel_boost = None;
    c.gift_state = Default::default();
    c.report_flow = None;
    c.report_history.clear();
    c.inactivity = Default::default();
    c.account_lifecycle.clear();
    super::invite_links::clear_state(c);
    c.active_sessions.clear();
    c.websites = Default::default();
    c.blocked = Default::default();
    super::privacy::clear_state(c);
    c.sessions_loading = false;
    c.expression_picker = Default::default();
    c.message_read_by = None;
    c.unread_alerts.clear();
    super::folders::clear_state(c);
    super::reactions::reset_memory(c);
    c.star_reaction = Default::default();
    c.share_forum = None;
    c.forum_topics.clear();
    c.active_topic = None;
    c.channel_pts.clear();
    c.hidden_through.clear();
    c.slow_mode = Default::default();
    c.interrupted_edits.clear();
    c.schedule_offsets = Default::default();
    c.scheduled_edits.clear();
    c.pending_random_ids.clear();
    c.pending_webpages.clear();
    super::composer_card::clear(c);
    c.pending_photos.clear();
    c.pending_doc_downloads.clear();
    super::paid_album::cancel(c);
    c.message_media_ids.clear();
    c.paid_recovery = super::paid_recovery::PaidRecovery::default();
    c.queued_avatars.clear();
    c.avatar_cache.clear();
    c.drafts.clear();
    c.topic_drafts.clear();
    c.draft_preview_prefs.clear();
    c.draft_versions.clear();
    c.contacts.clear();
    c.contact_search_results.clear();
    c.device_locations = Default::default();
    super::contacts_manage::clear_state(c);
    c.dialog_filters.clear();
    super::top_peers::clear_state(c);
    c.search_results.clear();
    c.dialog_search = crate::GlobalSearch::default();
    c.contact_search = crate::DirectorySearch::default();
    c.pending_export = None;
    c.transcribe_translate.clear_session();
    for chat in &mut c.secret_chats {
        chat.discard();
    }
    c.secret_chats.clear();
    c.secret_messages.clear();
    c.secret_expiry_ms.clear();
    c.pending_secret_requests.clear();
    c.pending_secret_accepts.clear();
    c.accepted_secret_queue.clear();
    c.push.reset_account();
    super::discussion::close(c);
    super::scheduled::switch_chat(c, None);
    super::polls::clear_state(c);
    super::forum_manage::clear_state(c);
    super::dialog_batch::clear_state(c);
    super::chat_settings::clear_state(c);
    super::send_as::reset_memory(c);
    super::shared_folders::clear_state(c);
    super::notify_settings::clear_state(c);
    super::call_history::clear_state(c);
    super::group_calls::clear_state(c);
    super::two_step::clear_state(c);
    super::group_moderation::clear_state(c);
    super::profile_media::clear_state(c);
    super::archive_snooze::clear_state(c);
    super::member_actions::clear_state(c);
    super::bot_interactions::clear_state(c);
    super::bot_extensions::clear_state(c);
    super::emoji_suggestions::clear_state(c);
    super::data_usage::reset_memory(c);
    super::proxy_diagnostics::clear_session_diagnostics(c);
    super::data_portability::clear_state(c);
    super::stickers_gifs::clear_state(c);
    super::appearance_prefs::clear_on_auth_reset(c);
    super::mini_apps::clear_on_auth_reset(c);
    super::bot_management::clear_on_auth_reset(c);
    super::ai_assist::clear_on_auth_reset(c);
    super::passkeys::clear_state(c);
    super::passport::clear_state(c);
    super::rich_documents::clear_state(c);
    super::album_composer::clear_state(c);
    super::forward_payment::clear(c);
    super::media_editor::clear_state(c);
    super::channel_direct_messages::clear_state(c);
    super::group_ephemeral::clear_state(c);
    super::sponsored::leave(c);
    c.sponsored = super::sponsored::Offers::default();
    c.placements = Default::default();
    super::location_contact::clear_state(c);
    c.active_chat = None;
    c.peek_chat = None;
    c.peek_loading = false;
    c.peek_error = None;
}

pub(crate) fn clear_local_auth_state(c: &mut TelegramClient) {
    if let Some(account) = c.session.account_key() {
        super::ringtone_files::sign_out(c, account);
    }
    super::interrupted_edits::forget(c, |_, _, _| true);
    super::schedule_offsets::clear(c);
    super::scheduled_edits::forget(c, |_, _| true);
    super::outgoing::forget(c, |_, _| true);
    super::downloads::restore::clear(c);
    super::search_history::clear(c);
    super::send_as::clear_state(c);
    super::reactions::clear_state(c);
    c.star_reaction = Default::default();
    super::data_usage::clear_state(c);
    reset_in_memory_session_state(c);
    if let Err(err) = clear_secrets() {
        log::warn!("failed to clear secret chats: {err}");
    }
    if let Err(err) = clear_all_secret_messages() {
        log::warn!("failed to clear secret messages: {err}");
    }
    if let Err(err) = clear_drafts() {
        log::warn!("failed to clear drafts: {err}");
    }
    c.session.clear_auth();
    c.session.apply_bundled_api_credentials();
    // Preserve developer api_id/api_hash across logout so users do not re-enter them.
    accounts::persist_active_session(c);
    c.link.reset_auth();
    if c.session.has_api_credentials() {
        c.link.connect_now(unix_time_ms());
        c.auth_stage = AuthStage::EnterPhone { env: c.session.env };
        c.connection = ConnectionStatus::Connecting;
    } else {
        c.auth_stage = AuthStage::NeedsApiCredentials { env: c.session.env };
        c.connection = ConnectionStatus::Disconnected;
    }
    c.mark_dirty();
}

pub(crate) fn migrate_home_dc(c: &mut TelegramClient, target_dc: DcId) {
    let bare = DcId(target_dc.bare_id());
    if bare == c.session.home_dc {
        return;
    }
    c.session.home_dc = bare;
    c.session.auth_key = None;
    c.session.server_salt = 0;
    c.link.switch_target(c.session.env, bare, None);
    c.link.connect_now(unix_time_ms());
    super::scheduled::disconnected(c);
    super::outgoing::disconnected(c);
    super::chat_tools::disconnect_searches(c);
    super::expressions::disconnect_forums(c);
    super::dialog_mark::disconnected(c);
    super::devices::disconnected(c);
    super::websites::failed(c);
    super::blocked::disconnected(c);
    super::polls::on_disconnect(c);
    super::forum_manage::on_disconnect(c);
    super::deep_link_preview::on_disconnect(c);
    super::extended_profile::on_disconnect(c);
    c.media.reset_uploads();
    super::dialog_batch::on_disconnect(c);
    super::history_cleanup::on_disconnect(c);
    super::send_as::on_disconnect(c);
    super::transcribe_translate::on_disconnect(c);
    super::shared_folders::on_disconnect(c);
    super::two_step::on_disconnect(c);
    super::profile_media::on_disconnect(c);
    super::paid_album::cancel(c);
    super::paid_recovery::disconnect(c);
    super::contact_policy::disconnect(c);
    super::forward_payment::clear(c);
    super::bot_interactions::on_disconnect(c);
    super::bot_extensions::on_disconnect(c);
    super::emoji_suggestions::on_disconnect(c);
    super::data_usage::on_disconnect(c);
    super::proxy_diagnostics::on_disconnect(c);
    super::data_portability::on_disconnect(c);
    super::stickers_gifs::on_disconnect(c);
    super::chat_stats::on_disconnect(c);
    super::community_discovery::on_disconnect(c);
    super::account_lifecycle::on_disconnect(c);
    super::stories::on_disconnect(c);
    super::appearance_prefs::clear_on_disconnect(c);
    super::localization::clear_on_disconnect(c);
    super::mini_apps::clear_on_disconnect(c);
    super::bot_management::clear_on_disconnect(c);
    super::ai_assist::clear_on_disconnect(c);
    super::passkeys::on_disconnect(c);
    super::rich_documents::on_disconnect(c);
    super::album_composer::on_disconnect(c);
    super::channel_direct_messages::on_disconnect(c);
    super::group_ephemeral::on_disconnect(c);
    c.pending_rpcs.clear();
    c.connection = ConnectionStatus::Connecting;
    accounts::persist_active_session(c);
    c.mark_dirty();
}

pub(crate) fn handle_migration_error(
    c: &mut TelegramClient,
    pending: &PendingRpc,
    target_dc: DcId,
) {
    match pending {
        PendingRpc::SendCode { phone } => {
            c.pending_auth_retry = Some(PendingAuthRetry::SendCode {
                phone: phone.clone(),
            });
            c.auth_busy = true;
        }
        PendingRpc::SignIn {
            phone,
            phone_code_hash,
            code,
        } => {
            c.pending_auth_retry = Some(PendingAuthRetry::SignIn {
                phone: phone.clone(),
                phone_code_hash: phone_code_hash.clone(),
                code: code.clone(),
            });
            c.auth_busy = true;
        }
        PendingRpc::ExportLoginToken | PendingRpc::ImportLoginToken => {
            c.pending_auth_retry = Some(PendingAuthRetry::ExportLoginToken);
            c.auth_busy = true;
        }
        PendingRpc::InitPasskeyLogin => {
            c.pending_auth_retry = Some(PendingAuthRetry::InitPasskeyLogin);
            c.auth_busy = true;
            c.passkeys.busy = true;
        }
        PendingRpc::FinishPasskeyLogin { assertion } => {
            let mut migrated = (**assertion).clone();
            if migrated.migration_origin.is_none()
                && let Some(key_bytes) = c.session.auth_key
            {
                let key_id = crangram_crypto::AuthKey::from_bytes(key_bytes).id();
                migrated.migration_origin = Some((i32::from(c.session.home_dc.bare_id()), key_id));
            }
            c.pending_auth_retry = Some(PendingAuthRetry::FinishPasskeyLogin {
                assertion: Box::new(migrated),
            });
            c.auth_busy = true;
            c.passkeys.busy = true;
        }
        PendingRpc::Verification(_)
        | PendingRpc::SignUp
        | PendingRpc::GetPasswordForLogin
        | PendingRpc::CheckPassword => {
            disconnected(c);
        }
        _ => {}
    }
    migrate_home_dc(c, target_dc);
}

pub(crate) fn on_auth_error(c: &mut TelegramClient, error: &RpcErrorInfo) {
    if matches!(
        error.message.as_str(),
        "PHONE_CODE_EXPIRED" | "PHONE_CODE_HASH_EMPTY"
    ) {
        c.auth_busy = false;
        back_to_phone(c);
    }
    fail_request(c, format_rpc_error(error));
}

fn fail_request(c: &mut TelegramClient, message: String) {
    c.pending_password.zeroize();
    c.auth_busy = false;
    c.pending_auth_retry = None;
    c.auth_error = Some(message);
    c.mark_dirty();
}

fn is_qr_request(rpc: &PendingRpc) -> bool {
    matches!(
        rpc,
        PendingRpc::ExportLoginToken | PendingRpc::ImportLoginToken
    )
}

fn send_auth_rpc(c: &mut TelegramClient, rpc: &impl TlFunction, pending: PendingRpc) {
    if let Err(reason) = super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, rpc, pending) {
        fail_request(c, reason);
    }
}

pub(crate) fn disconnected(c: &mut TelegramClient) {
    // Phone, code and QR requests resume on Ready. Password checks require a new submission.
    if c.auth_busy && c.pending_auth_retry.is_none() && c.pending_import_login_token.is_none() {
        fail_request(
            c,
            "Connection lost. Please try again after reconnecting.".to_owned(),
        );
    }
}

pub(crate) fn on_send_code(c: &mut TelegramClient, phone: String, body: &[u8]) {
    c.auth_busy = false;
    c.pending_auth_retry = None;
    match enums::auth::SentCode::from_bytes(body) {
        Ok(sent) => verification::apply(c, phone, sent),
        Err(_) => fail_request(c, "Unexpected verification response".into()),
    }
}

pub(crate) fn on_sign_in(c: &mut TelegramClient, body: &[u8]) {
    c.auth_busy = false;
    c.pending_auth_retry = None;
    match enums::auth::Authorization::from_bytes(body) {
        Ok(auth) => finish_authorization(c, auth),
        Err(err) => {
            c.auth_error = Some(err.to_string());
            c.mark_dirty();
        }
    }
}

pub(crate) fn on_get_password(c: &mut TelegramClient, body: &[u8]) {
    let Ok(pwd) = types::account::Password::from_bytes(body) else {
        fail_request(
            c,
            "Telegram could not load two-step verification. Please try again.".to_owned(),
        );
        return;
    };
    let hint = pwd.hint.unwrap_or_default();
    let has_recovery = pwd.has_recovery;
    let Some(mut password) = c.pending_password.take() else {
        c.auth_busy = false;
        c.auth_error = None;
        c.phone_challenge = None;
        c.auth_stage = AuthStage::EnterPassword { hint, has_recovery };
        c.mark_dirty();
        return;
    };
    let Some(enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(algo)) =
        pwd.current_algo
    else {
        password.zeroize();
        c.auth_busy = false;
        c.auth_error = Some("Unsupported 2FA KDF algorithm".to_owned());
        c.mark_dirty();
        return;
    };
    let (Some(srp_b), Some(srp_id)) = (pwd.srp_b, pwd.srp_id) else {
        password.zeroize();
        c.auth_busy = false;
        c.auth_error = Some("Missing SRP challenge parameters".to_owned());
        c.mark_dirty();
        return;
    };
    let mut random_a = [0u8; 256];
    if fill_random(&mut random_a).is_err() {
        password.zeroize();
        c.auth_busy = false;
        c.mark_dirty();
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
            send_auth_rpc(c, &req, PendingRpc::CheckPassword);
        }
        Err(err) => {
            c.auth_busy = false;
            c.phone_challenge = None;
            c.auth_stage = AuthStage::EnterPassword { hint, has_recovery };
            c.auth_error = Some(err.to_string());
            c.mark_dirty();
        }
    }
}

pub(crate) fn on_login_token(c: &mut TelegramClient, body: &[u8]) {
    c.auth_busy = false;
    c.pending_auth_retry = None;
    match enums::auth::LoginToken::from_bytes(body) {
        Ok(enums::auth::LoginToken::LoginToken(tok)) => {
            let url = format!("tg://login?token={}", base64url_encode(&tok.token));
            c.auth_stage = AuthStage::QrLogin {
                token_url: url,
                expires_at: tok.expires,
            };
            c.mark_dirty();
        }
        Ok(enums::auth::LoginToken::MigrateTo(mig)) => {
            if let Ok(bare_id) = i16::try_from(mig.dc_id)
                && let Some(dc) = DcId::new(bare_id)
            {
                c.pending_import_login_token = Some(mig.token);
                c.auth_busy = true;
                if dc.bare_id() == c.session.home_dc.bare_id() && c.link.is_ready() {
                    let token = c.pending_import_login_token.take().unwrap_or_default();
                    send_auth_rpc(
                        c,
                        &functions::auth::ImportLoginToken { token },
                        PendingRpc::ImportLoginToken,
                    );
                } else {
                    migrate_home_dc(c, dc);
                }
            } else {
                fail_request(
                    c,
                    "Telegram returned an invalid server for QR sign-in.".to_owned(),
                );
            }
        }
        Ok(enums::auth::LoginToken::Success(ok)) => {
            finish_authorization(c, ok.authorization);
        }
        Err(err) => {
            c.auth_error = Some(err.to_string());
            c.mark_dirty();
        }
    }
}

fn request_registration(c: &mut TelegramClient, terms: Option<types::help::TermsOfService>) {
    if c.phone_challenge.is_none()
        || !matches!(
            c.auth_stage,
            AuthStage::EnterCode { .. } | AuthStage::Register { .. }
        )
    {
        fail_request(
            c,
            "Please verify your phone number before creating an account.".into(),
        );
        return;
    }
    let terms = terms.map(|terms| {
        std::sync::Arc::new(RegistrationTerms {
            id: terms.id.data,
            popup: terms.popup,
            entities: crate::updates::parse_entities(&terms.text, &terms.entities),
            text: terms.text,
            min_age: terms.min_age_confirm,
        })
    });
    c.auth_stage = AuthStage::Register { terms };
    c.auth_error = None;
    c.auth_busy = false;
    c.pending_auth_retry = None;
    c.mark_dirty();
}

pub(super) fn register(
    c: &mut TelegramClient,
    first_name: String,
    last_name: String,
    notify_contacts: JoinNotification,
    accepted: Option<&RegistrationTerms>,
) {
    let (AuthStage::Register { terms }, Some(verified)) = (&c.auth_stage, &c.phone_challenge)
    else {
        return;
    };
    if c.auth_busy {
        return;
    }
    if terms.as_deref() != accepted {
        fail_request(
            c,
            "Review the current terms before creating your account.".into(),
        );
        return;
    }
    if first_name.trim().is_empty() {
        fail_request(c, "Enter your first name.".into());
        return;
    }
    if !c.link.is_ready() {
        fail_request(c, "Reconnect before creating your account.".into());
        return;
    }
    let req = functions::auth::SignUp {
        phone_number: verified.phone.clone(),
        phone_code_hash: verified.hash.to_string(),
        first_name: first_name.trim().to_owned(),
        last_name: last_name.trim().to_owned(),
        no_joined_notifications: notify_contacts == JoinNotification::Silent,
    };
    c.auth_busy = true;
    c.auth_error = None;
    send_auth_rpc(c, &req, PendingRpc::SignUp);
    c.mark_dirty();
}

pub(crate) fn finish_recovered_authorization(
    c: &mut TelegramClient,
    auth: enums::auth::Authorization,
) {
    finish_authorization(c, auth);
}

fn finish_authorization(c: &mut TelegramClient, auth: enums::auth::Authorization) {
    let inner = match auth {
        enums::auth::Authorization::Authorization(inner) => inner,
        enums::auth::Authorization::SignUpRequired(required) => {
            return request_registration(c, required.terms_of_service);
        }
    };
    let Some(rec) = extract_user_record(&inner.user, unix_time_secs() as i32) else {
        fail_request(c, "Telegram returned no account details.".into());
        return;
    };
    c.session.user_id = Some(rec.id);
    c.phone_challenge = None;
    c.pending_password.zeroize();
    c.pending_auth_retry = None;
    c.pending_import_login_token = None;
    c.auth_busy = false;
    c.auth_error = None;
    c.auth_stage = AuthStage::Authorized;
    c.connection = ConnectionStatus::Syncing;
    accounts::on_authorized(c, &rec);
    c.users.insert(rec.id, rec);
    sync::request_initial_sync(c);
    c.mark_dirty();
}

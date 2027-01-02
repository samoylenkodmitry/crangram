//! Telegram Layer 237 poll and quiz RPC handlers: creation, closing, results refresh,
//! and paginated public voter inspection.

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{DispatchFeedback, messaging, random_i64, sync, tracked_rpc};
use crate::{
    client::{PendingRpc, TelegramClient},
    media::{NewUpload, UploadPayload},
    model::{ChatId, DirtySlices, MessageAttachment, PollOptionView},
    polls::{
        PollDraft, PollMediaSlot, PollMediaUploadSpec, PollVoterEntry, PollVotersState,
        ValidatedPollDraft,
    },
    rich_text::{encode_entities, parse_markdown},
    updates::{format_rpc_error, format_time_label, peer_to_chat_id},
};

const VOTERS_PAGE_LIMIT: i32 = 50;

struct InFlightPoll {
    draft: ValidatedPollDraft,
    expected_uploads: usize,
    resolved_media: HashMap<PollMediaSlot, enums::InputMedia>,
}

#[derive(Default)]
pub(crate) struct PollUploadStore {
    next_batch_id: u64,
    in_flight: HashMap<u64, InFlightPoll>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VoterLoadMode {
    Replace,
    Append,
}

#[derive(Clone)]
struct PollSnapshot {
    poll_id: i64,
    question: String,
    question_entities: Vec<crate::model::TextSpan>,
    options: Vec<PollOptionView>,
    closed: bool,
    public_voters: bool,
    quiz: bool,
    multiple_choice: bool,
    revoting_disabled: bool,
    hide_results_until_close: bool,
    open_answers: bool,
    creator: bool,
    poll_hash: i64,
    outgoing: bool,
}

pub(crate) fn handle_create_poll(c: &mut TelegramClient, draft: PollDraft) -> DispatchFeedback {
    if !c.app_lock.admits_content() {
        return DispatchFeedback::KeepDraft;
    }
    let validated = match draft.validated() {
        Ok(v) => v,
        Err(err) => return DispatchFeedback::rejected(c, err.to_string()),
    };
    if super::slow_mode::reject(c, validated.chat) {
        return DispatchFeedback::KeepDraft;
    }
    if let ChatId::Channel(cid) = validated.chat
        && let Some(rec) = c.chats.get(&cid)
        && !rec.can_post
    {
        return DispatchFeedback::rejected(
            c,
            "You do not have permission to post polls in this channel".into(),
        );
    }
    let Some(peer) = c.input_peer_for(validated.chat) else {
        return DispatchFeedback::rejected(c, "Unable to resolve chat for poll".into());
    };
    if !c.link.is_ready() {
        return DispatchFeedback::rejected(c, "Reconnect to send this poll.".into());
    }

    let pending_uploads: Vec<_> = std::iter::once(PollMediaSlot::Question)
        .chain((0..validated.options.len()).map(PollMediaSlot::Option))
        .chain(std::iter::once(PollMediaSlot::Solution))
        .filter(|slot| validated.attachment(*slot).is_some())
        .collect();
    if pending_uploads.is_empty() {
        return dispatch_poll_send_media(c, peer, validated, &HashMap::new());
    }

    c.poll_uploads.next_batch_id = c.poll_uploads.next_batch_id.wrapping_add(1).max(1);
    let batch_id = c.poll_uploads.next_batch_id;
    c.poll_uploads.in_flight.insert(
        batch_id,
        InFlightPoll {
            draft: validated,
            expected_uploads: pending_uploads.len(),
            resolved_media: HashMap::with_capacity(pending_uploads.len()),
        },
    );

    for slot in pending_uploads {
        if !queue_attachment(c, batch_id, slot) {
            return DispatchFeedback::KeepDraft;
        }
    }
    c.mark_dirty();
    DispatchFeedback::Handled
}

pub(super) fn queue_attachment(c: &mut TelegramClient, batch_id: u64, slot: PollMediaSlot) -> bool {
    let Some(batch) = c.poll_uploads.in_flight.get(&batch_id) else {
        return false;
    };
    let Some(media) = batch.draft.attachment(slot) else {
        return false;
    };
    let spec = PollMediaUploadSpec {
        batch_id,
        chat: batch.draft.chat,
        slot,
        file_name: media.file_name.clone(),
        mime_type: media.mime_type.clone(),
        is_photo: media.is_photo(),
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: media.file_name.clone(),
        bytes: media.bytes.as_slice().to_vec(),
        payload: UploadPayload::PollMedia(Box::new(spec)),
    }) {
        fail_poll_upload(c, batch_id, &format!("Failed to queue poll media: {err}"));
        return false;
    }
    true
}

pub(crate) fn on_file_uploaded(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    spec: PollMediaUploadSpec,
) {
    let Some(batch) = c.poll_uploads.in_flight.get(&spec.batch_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(batch.draft.chat) else {
        fail_poll_upload(
            c,
            spec.batch_id,
            "Unable to resolve chat for poll media upload",
        );
        return;
    };
    let media = if spec.is_photo {
        enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: false,
            live_photo: false,
            file: input_file,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }))
    } else {
        let mut attributes = vec![enums::DocumentAttribute::Filename(
            types::DocumentAttributeFilename {
                file_name: spec.file_name,
            },
        )];
        if spec.mime_type.starts_with("video/")
            && let Some(media) = batch.draft.attachment(spec.slot)
            && let Some(probe) = crate::probe_video_mp4(media.bytes.as_slice())
        {
            attributes.push(enums::DocumentAttribute::Video(Box::new(
                types::DocumentAttributeVideo {
                    round_message: false,
                    supports_streaming: true,
                    nosound: !probe.has_audio,
                    duration: f64::from(probe.duration_ms) / 1000.0,
                    w: probe.width as i32,
                    h: probe.height as i32,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                },
            )));
        }
        enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
            nosound_video: false,
            force_file: false,
            spoiler: false,
            file: input_file,
            thumb: None,
            mime_type: spec.mime_type,
            attributes,
            stickers: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        }))
    };
    let req = functions::messages::UploadMedia {
        business_connection_id: None,
        peer,
        media,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UploadPollMedia {
            batch_id: spec.batch_id,
            slot: spec.slot,
        },
    ) {
        fail_poll_upload(c, spec.batch_id, &reason);
    }
}

pub(crate) fn on_upload_media_result(
    c: &mut TelegramClient,
    batch_id: u64,
    slot: PollMediaSlot,
    body: &[u8],
) {
    if !c.poll_uploads.in_flight.contains_key(&batch_id) {
        return;
    }
    let resolved = match enums::MessageMedia::from_bytes(body) {
        Ok(enums::MessageMedia::Photo(p)) => match p.photo {
            Some(enums::Photo::Photo(photo)) => enums::InputMedia::Photo(types::InputMediaPhoto {
                spoiler: false,
                live_photo: false,
                id: enums::InputPhoto::InputPhoto(types::InputPhoto {
                    id: photo.id,
                    access_hash: photo.access_hash,
                    file_reference: photo.file_reference,
                }),
                ttl_seconds: None,
                video: None,
            }),
            _ => {
                fail_poll_upload(
                    c,
                    batch_id,
                    "Telegram returned an empty photo for poll media",
                );
                return;
            }
        },
        Ok(enums::MessageMedia::Document(d)) => match d.document {
            Some(enums::Document::Document(doc)) => {
                enums::InputMedia::Document(Box::new(types::InputMediaDocument {
                    spoiler: false,
                    id: enums::InputDocument::InputDocument(types::InputDocument {
                        id: doc.id,
                        access_hash: doc.access_hash,
                        file_reference: doc.file_reference,
                    }),
                    video_cover: None,
                    video_timestamp: None,
                    ttl_seconds: None,
                    query: None,
                }))
            }
            _ => {
                fail_poll_upload(
                    c,
                    batch_id,
                    "Telegram returned an empty document for poll media",
                );
                return;
            }
        },
        _ => {
            fail_poll_upload(
                c,
                batch_id,
                "Unexpected uploadMedia response for poll media",
            );
            return;
        }
    };
    let ready = if let Some(batch) = c.poll_uploads.in_flight.get_mut(&batch_id) {
        batch.resolved_media.insert(slot, resolved);
        batch.resolved_media.len() >= batch.expected_uploads
    } else {
        false
    };
    if ready && let Some(batch) = c.poll_uploads.in_flight.remove(&batch_id) {
        let Some(peer) = c.input_peer_for(batch.draft.chat) else {
            c.status_banner = Some("Unable to resolve chat for poll".into());
            c.mark_dirty();
            return;
        };
        dispatch_poll_send_media(c, peer, batch.draft, &batch.resolved_media);
    }
}

pub(crate) fn on_upload_failed(c: &mut TelegramClient, batch_id: u64) {
    fail_poll_upload(c, batch_id, "Failed to upload poll media attachment");
}

pub(crate) fn on_upload_rpc_error(c: &mut TelegramClient, batch_id: u64, error: &RpcErrorInfo) {
    let msg = format!("Poll media upload failed: {}", format_rpc_error(error));
    fail_poll_upload(c, batch_id, &msg);
}

fn fail_poll_upload(c: &mut TelegramClient, batch_id: u64, message: &str) {
    if c.poll_uploads.in_flight.remove(&batch_id).is_some() {
        c.media.discard_poll_uploads(batch_id);
        c.status_banner = Some(message.to_owned());
        c.mark_dirty();
    }
}

fn dispatch_poll_send_media(
    c: &mut TelegramClient,
    peer: enums::InputPeer,
    validated: ValidatedPollDraft,
    resolved_media: &HashMap<PollMediaSlot, enums::InputMedia>,
) -> DispatchFeedback {
    let parsed_question = parse_markdown(&validated.question);
    let question_entities = encode_entities(&parsed_question.text, &parsed_question.entities);
    let answers = validated
        .options
        .iter()
        .enumerate()
        .map(|(idx, raw)| {
            let parsed = parse_markdown(raw);
            let entities = encode_entities(&parsed.text, &parsed.entities);
            enums::PollAnswer::InputPollAnswer(types::InputPollAnswer {
                text: types::TextWithEntities {
                    text: parsed.text,
                    entities,
                },
                media: resolved_media.get(&PollMediaSlot::Option(idx)).cloned(),
            })
        })
        .collect();

    let (solution, solution_entities) = match validated.solution {
        Some(raw) => {
            let parsed = parse_markdown(&raw);
            let entities = encode_entities(&parsed.text, &parsed.entities);
            (Some(parsed.text), Some(entities))
        }
        None => (None, None),
    };

    let (description_text, description_entities) = match validated.description {
        Some(raw) => {
            let parsed = parse_markdown(&raw);
            let entities = encode_entities(&parsed.text, &parsed.entities);
            let entities = (!entities.is_empty()).then_some(entities);
            (parsed.text, entities)
        }
        None => (String::new(), None),
    };

    let poll = types::Poll {
        id: 0,
        closed: false,
        public_voters: validated.public_voters,
        multiple_choice: validated.multiple_choice,
        quiz: validated.quiz,
        open_answers: validated.open_answers,
        revoting_disabled: validated.revoting_disabled,
        shuffle_answers: validated.shuffle_answers,
        hide_results_until_close: validated.hide_results_until_close,
        creator: true,
        subscribers_only: false,
        question: types::TextWithEntities {
            text: parsed_question.text,
            entities: question_entities,
        },
        answers,
        close_period: validated.close_period_secs,
        close_date: None,
        countries_iso2: None,
        hash: 0,
    };

    let correct_answers = (!validated.correct_options.is_empty()).then(|| {
        validated
            .correct_options
            .iter()
            .map(|&idx| idx as i32)
            .collect()
    });
    let media = enums::InputMedia::Poll(Box::new(types::InputMediaPoll {
        poll,
        correct_answers,
        attached_media: resolved_media
            .get(&PollMediaSlot::Question)
            .cloned()
            .map(Box::new),
        solution,
        solution_entities,
        solution_media: resolved_media
            .get(&PollMediaSlot::Solution)
            .cloned()
            .map(Box::new),
    }));

    let reply_to = validated.topic_id.filter(|&id| id > 0).map(|top_id| {
        enums::InputReplyTo::Message(Box::new(types::InputReplyToMessage {
            reply_to_msg_id: top_id,
            top_msg_id: Some(top_id),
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

    let random_id = random_i64();
    let req = functions::messages::SendMedia {
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to,
        media,
        message: description_text,
        random_id,
        reply_markup: None,
        entities: description_entities,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
    };
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendMedia {
            chat: validated.chat,
            random_id,
        },
    ) {
        Ok(_) => DispatchFeedback::Handled,
        Err(reason) => DispatchFeedback::rejected(c, reason),
    }
}

pub(crate) fn handle_close_poll(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if chat.is_secret() {
        return;
    }
    let Some(poll_info) = find_poll(c, chat, message_id) else {
        return;
    };
    if poll_info.closed {
        return;
    }
    let can_close = poll_info.outgoing
        || poll_info.creator
        || matches!(chat, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.can_post));
    if !can_close {
        c.status_banner = Some("You do not have permission to close this poll".into());
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };

    let question_entities = encode_entities(&poll_info.question, &poll_info.question_entities);
    let answers = poll_info
        .options
        .iter()
        .map(|opt| {
            let entities = encode_entities(&opt.text, &opt.entities);
            enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                text: types::TextWithEntities {
                    text: opt.text.clone(),
                    entities,
                },
                option: opt.option.clone(),
                media: None,
                added_by: None,
                date: None,
            }))
        })
        .collect();

    let poll = types::Poll {
        id: poll_info.poll_id,
        closed: true,
        public_voters: poll_info.public_voters,
        multiple_choice: poll_info.multiple_choice,
        quiz: poll_info.quiz,
        open_answers: poll_info.open_answers,
        revoting_disabled: poll_info.revoting_disabled,
        shuffle_answers: false,
        hide_results_until_close: poll_info.hide_results_until_close,
        creator: poll_info.creator,
        subscribers_only: false,
        question: types::TextWithEntities {
            text: poll_info.question,
            entities: question_entities,
        },
        answers,
        close_period: None,
        close_date: None,
        countries_iso2: None,
        hash: poll_info.poll_hash,
    };

    let req = functions::messages::EditMessage {
        no_webpage: false,
        invert_media: false,
        peer,
        id: message_id as i32,
        message: None,
        media: Some(enums::InputMedia::Poll(Box::new(types::InputMediaPoll {
            poll,
            correct_answers: None,
            attached_media: None,
            solution: None,
            solution_entities: None,
            solution_media: None,
        }))),
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        quick_reply_shortcut_id: None,
        rich_message: None,
    };
    c.send_rpc_tracked(&req, PendingRpc::ClosePoll);
}

pub(crate) fn handle_add_poll_answer(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    text: String,
) {
    if chat.is_secret() {
        c.status_banner = Some("Polls are not supported in secret chats".into());
        c.mark_dirty();
        return;
    }
    let Some(poll_info) = find_poll(c, chat, message_id) else {
        return;
    };
    if poll_info.closed {
        c.status_banner = Some("This poll is already closed".into());
        c.mark_dirty();
        return;
    }
    if poll_info.quiz || !poll_info.open_answers {
        c.status_banner = Some("This poll does not allow adding new choices".into());
        c.mark_dirty();
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        c.status_banner = Some("Enter an answer choice first".into());
        c.mark_dirty();
        return;
    }
    let parsed = parse_markdown(trimmed);
    if parsed.text.trim().is_empty() || parsed.text.chars().count() > crate::MAX_POLL_OPTION_CHARS {
        c.status_banner = Some(format!(
            "Poll options must be 1..={} characters",
            crate::MAX_POLL_OPTION_CHARS
        ));
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let entities = encode_entities(&parsed.text, &parsed.entities);
    let req = functions::messages::AddPollAnswer {
        peer,
        msg_id: message_id as i32,
        answer: enums::PollAnswer::InputPollAnswer(types::InputPollAnswer {
            text: types::TextWithEntities {
                text: parsed.text,
                entities,
            },
            media: None,
        }),
    };
    c.send_rpc_tracked(&req, PendingRpc::AddPollAnswer);
}

pub(crate) fn handle_refresh_poll_results(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if chat.is_secret() {
        return;
    }
    let Some(poll_info) = find_poll(c, chat, message_id) else {
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::GetPollResults {
        peer,
        msg_id: message_id as i32,
        poll_hash: poll_info.poll_hash,
    };
    c.send_rpc_tracked(&req, PendingRpc::GetPollResults);
}

pub(crate) fn handle_open_poll_voters(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    option: Option<Vec<u8>>,
) {
    if chat.is_secret() {
        return;
    }
    let Some(poll_info) = find_poll(c, chat, message_id) else {
        return;
    };
    if !poll_info.public_voters {
        c.status_banner = Some("Anonymous polls do not show individual voters".into());
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    c.poll_voters_request_seq = c.poll_voters_request_seq.wrapping_add(1);
    let request_id = c.poll_voters_request_seq;
    c.poll_voters = Some(PollVotersState {
        chat,
        message_id,
        poll_id: poll_info.poll_id,
        question: poll_info.question,
        options: poll_info.options,
        selected_option: option.clone(),
        total_count: 0,
        voters: Vec::new(),
        next_offset: None,
        loading: true,
        error: None,
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);

    let req = functions::messages::GetPollVotes {
        peer,
        id: message_id as i32,
        option,
        offset: None,
        limit: VOTERS_PAGE_LIMIT,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetPollVotes {
            request_id,
            mode: VoterLoadMode::Replace,
        },
    );
}

pub(crate) fn handle_load_more_poll_voters(c: &mut TelegramClient) {
    let Some(state) = c.poll_voters.as_mut() else {
        return;
    };
    if state.loading {
        return;
    }
    let Some(offset) = state.next_offset.clone() else {
        return;
    };
    let chat = state.chat;
    let message_id = state.message_id;
    let option = state.selected_option.clone();
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    if let Some(st) = c.poll_voters.as_mut() {
        st.loading = true;
        st.error = None;
    }
    c.poll_voters_request_seq = c.poll_voters_request_seq.wrapping_add(1);
    let request_id = c.poll_voters_request_seq;
    c.mark_dirty_slices(DirtySlices::MESSAGES);

    let req = functions::messages::GetPollVotes {
        peer,
        id: message_id as i32,
        option,
        offset: Some(offset),
        limit: VOTERS_PAGE_LIMIT,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::GetPollVotes {
            request_id,
            mode: VoterLoadMode::Append,
        },
    );
}

pub(crate) fn handle_close_poll_voters(c: &mut TelegramClient) {
    if c.poll_voters.take().is_some() {
        c.poll_voters_request_seq = c.poll_voters_request_seq.wrapping_add(1);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_poll_votes(
    c: &mut TelegramClient,
    request_id: u64,
    mode: VoterLoadMode,
    body: &[u8],
) {
    if request_id != c.poll_voters_request_seq {
        return;
    }
    let Ok(list) = types::messages::VotesList::from_bytes(body) else {
        on_poll_votes_error(c, request_id, "Failed to decode voter list");
        return;
    };
    sync::ingest_users_chats(c, &list.users, &list.chats);

    let Some(options) = c.poll_voters.as_ref().map(|s| s.options.clone()) else {
        return;
    };
    let now_secs = unix_time_secs() as i32;
    let mut entries = Vec::with_capacity(list.votes.len());
    for vote in &list.votes {
        let (peer, chosen_options, date) = match vote {
            enums::MessagePeerVote::MessagePeerVote(v) => {
                (&v.peer, vec![v.option.as_slice()], v.date)
            }
            enums::MessagePeerVote::Multiple(v) => (
                &v.peer,
                v.options.iter().map(Vec::as_slice).collect(),
                v.date,
            ),
            enums::MessagePeerVote::InputOption(v) => (&v.peer, Vec::new(), v.date),
        };
        let voter_chat = peer_to_chat_id(peer);
        let name = messaging::dialog_title_for(c, voter_chat);
        let username = match voter_chat {
            ChatId::User(uid) => c.users.get(&uid).and_then(|u| u.username.clone()),
            ChatId::Channel(cid) | ChatId::Group(cid) => {
                c.chats.get(&cid).and_then(|ch| ch.username.clone())
            }
            ChatId::Secret(_) => None,
        };
        let option_labels = chosen_options
            .into_iter()
            .filter_map(|raw| {
                options
                    .iter()
                    .find(|opt| opt.option.as_slice() == raw)
                    .map(|opt| opt.text.clone())
            })
            .collect();
        entries.push(PollVoterEntry {
            chat: voter_chat,
            name,
            username,
            option_labels,
            date_label: format_time_label(date, now_secs),
            avatar_color: (voter_chat.stable_key().unsigned_abs() % 8) as u8,
            avatar_bytes: c.avatar_cache.get(&voter_chat.stable_key()).cloned(),
        });
    }

    let Some(state) = c.poll_voters.as_mut() else {
        return;
    };
    state.total_count = list.count;
    state.next_offset = list.next_offset.filter(|s| !s.is_empty());
    state.loading = false;
    state.error = None;
    match mode {
        VoterLoadMode::Replace => state.voters = entries,
        VoterLoadMode::Append => {
            for entry in entries {
                if !state
                    .voters
                    .iter()
                    .any(|existing| existing.chat == entry.chat)
                {
                    state.voters.push(entry);
                }
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_poll_votes_rpc_error(c: &mut TelegramClient, request_id: u64, err: &RpcErrorInfo) {
    on_poll_votes_error(c, request_id, &err.message);
}

fn on_poll_votes_error(c: &mut TelegramClient, request_id: u64, message: &str) {
    if request_id != c.poll_voters_request_seq {
        return;
    }
    if let Some(state) = c.poll_voters.as_mut() {
        state.loading = false;
        state.error = Some(message.to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_poll_updates(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    sync::handle_updates_bytes(c, body, now_ms);
}

pub(crate) fn on_poll_action_error(c: &mut TelegramClient, action: &str, err: &RpcErrorInfo) {
    c.status_banner = Some(format!("{action} failed: {}", err.message));
    c.mark_dirty();
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    // The media queue resumes unfinished file parts itself. Only files already
    // handed to messages.uploadMedia lose their slot when pending RPCs clear.
    let interrupted: Vec<_> = c
        .pending_rpcs
        .values()
        .filter_map(|rpc| match rpc {
            PendingRpc::UploadPollMedia { batch_id, slot } => Some((*batch_id, *slot)),
            _ => None,
        })
        .collect();
    for (batch, slot) in interrupted {
        queue_attachment(c, batch, slot);
    }
    if let Some(state) = c.poll_voters.as_mut()
        && state.loading
    {
        state.loading = false;
        state.error = Some("Disconnected from Telegram".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.poll_uploads.in_flight.clear();
    c.poll_voters = None;
    c.poll_voters_request_seq = c.poll_voters_request_seq.wrapping_add(1);
}

fn find_poll(c: &TelegramClient, chat: ChatId, message_id: i64) -> Option<PollSnapshot> {
    if let Some(list) = c.messages.get(&chat.stable_key())
        && let Some(msg) = list.iter().find(|m| m.id == message_id)
        && let Some(snapshot) = poll_from_message(msg)
    {
        return Some(snapshot);
    }
    super::discussion::find_message(c, chat, message_id).and_then(poll_from_message)
}

fn poll_from_message(msg: &crate::model::ChatMessage) -> Option<PollSnapshot> {
    let Some(MessageAttachment::Poll {
        poll_id,
        question,
        question_entities,
        options,
        closed,
        public_voters,
        quiz,
        multiple_choice,
        revoting_disabled,
        hide_results_until_close,
        open_answers,
        creator,
        poll_hash,
        ..
    }) = &msg.attachment
    else {
        return None;
    };
    Some(PollSnapshot {
        poll_id: *poll_id,
        question: question.clone(),
        question_entities: question_entities.clone(),
        options: options.clone(),
        closed: *closed,
        public_voters: *public_voters,
        quiz: *quiz,
        multiple_choice: *multiple_choice,
        revoting_disabled: *revoting_disabled,
        hide_results_until_close: *hide_results_until_close,
        open_answers: *open_answers,
        creator: *creator,
        poll_hash: *poll_hash,
        outgoing: msg.outgoing,
    })
}

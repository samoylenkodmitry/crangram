//! Store-scoped ViewModel for group calls, scheduled rooms, raise hand, host moderation (`C01`),
//! and live broadcasts with viewer mode, screen sharing, recording indicators, and stream replay (`C02`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChatId, ClientCommand, GroupCallCommentModeration, GroupCallInviteScope, GroupCallJoinMode,
    GroupCallKind, GroupCallParticipantAction, GroupCallRecordAction, GroupCallRef,
    GroupCallScreenShareAction, GroupCallSettingsAction, GroupCallState, RtmpKeyVisibility,
    RtmpUrlAction, ScheduledReminderAction,
};

use crate::data::TelegramRepository;

pub(crate) struct GroupCallViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl GroupCallViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        #[cfg(feature = "video")]
        {
            use coroflow::FlowExt;
            let requests = telegram.group_call();
            let target = telegram.clone();
            scope.launch(async move {
                requests
                    .map(|state| state.broadcast.and_then(|p| p.retry))
                    .distinct_until_changed()
                    .collect_latest(async move |retry| {
                        if let Some(retry) = retry {
                            coroflow::delay(crangram_client::BroadcastRetry::DELAY).await;
                            target.dispatch(ClientCommand::RetryBroadcastPart(retry.request_id));
                        }
                    })
                    .await;
            });
        }
        Self {
            telegram,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<GroupCallState> {
        self.telegram.group_call()
    }

    pub(crate) fn self_user_id(&self) -> Option<ChatId> {
        self.telegram
            .profile()
            .value()
            .map(|p| ChatId::User(p.user_id))
    }

    pub(crate) fn on_close_sheet(&self) {
        self.telegram.dispatch(ClientCommand::CloseGroupCallSheet);
    }

    pub(crate) fn on_create_room(
        &self,
        chat: ChatId,
        title: String,
        schedule_date: Option<i32>,
        kind: GroupCallKind,
    ) {
        self.telegram.dispatch(ClientCommand::CreateGroupCall {
            chat,
            title,
            schedule_date,
            kind,
        });
    }

    pub(crate) fn on_reload_room(&self, chat: Option<ChatId>, call_ref: GroupCallRef) {
        self.telegram
            .dispatch(ClientCommand::LoadGroupCall { chat, call_ref });
    }

    pub(crate) fn on_join(&self, mode: GroupCallJoinMode, invite_hash: Option<String>) {
        self.telegram
            .dispatch(ClientCommand::JoinGroupCall { mode, invite_hash });
    }

    pub(crate) fn on_join_conference_audio(&self) {
        self.telegram.dispatch(ClientCommand::JoinConferenceAudio);
    }

    pub(crate) fn on_watch_conference(
        &self,
        visit: u64,
        source: Option<crangram_client::ConferenceSource>,
    ) {
        self.telegram
            .dispatch(ClientCommand::WatchConferenceVideo { visit, source });
    }

    pub(crate) fn on_unwatch_conference(
        &self,
        visit: u64,
        source: crangram_client::ConferenceSource,
    ) {
        self.telegram
            .dispatch(ClientCommand::UnwatchConferenceVideo { visit, source });
    }

    pub(crate) fn on_conference_camera(
        &self,
        visit: u64,
        action: crangram_client::ConferenceCameraAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetConferenceCamera { visit, action });
    }

    pub(crate) fn on_toggle_microphone(&self, state: crangram_client::GroupAudioState) {
        let visit = state.visit;
        let enabled = !state.microphone;
        self.telegram
            .dispatch(ClientCommand::SetRoomMicrophone { visit, enabled });
    }

    pub(crate) fn on_join_conference_chat(&self) {
        self.telegram.dispatch(ClientCommand::JoinConferenceChat);
    }

    pub(crate) fn on_send_conference_text(&self, visit: u64, text: String) {
        self.telegram
            .dispatch(ClientCommand::SendConferenceText { visit, text });
    }

    pub(crate) fn reactions(&self) -> StateFlow<crate::data::ReactionsSlice> {
        self.telegram.reactions()
    }

    pub(crate) fn emoji_media(
        &self,
    ) -> StateFlow<std::sync::Arc<crangram_client::EffectsDiceEmojiState>> {
        self.telegram.effects_dice_emoji()
    }

    pub(crate) fn on_reload_reactions(&self) {
        self.telegram.dispatch(ClientCommand::LoadReactionCatalog);
    }

    pub(crate) fn on_react(&self, visit: u64, reaction: crangram_client::ReactionKind) {
        self.telegram
            .dispatch(ClientCommand::SendConferenceReaction { visit, reaction });
    }

    pub(crate) fn on_leave(&self) {
        self.telegram.dispatch(ClientCommand::LeaveGroupCall);
    }

    pub(crate) fn on_discard(&self) {
        self.telegram.dispatch(ClientCommand::DiscardGroupCall);
    }

    pub(crate) fn on_join_story(&self, story: crangram_client::StoryBroadcast) {
        self.telegram
            .dispatch(ClientCommand::JoinStoryBroadcast(story));
    }

    pub(crate) fn on_load_more_participants(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadMoreGroupCallParticipants);
    }

    pub(crate) fn on_edit_participant(&self, peer: ChatId, action: GroupCallParticipantAction) {
        self.telegram
            .dispatch(ClientCommand::EditGroupCallParticipant { peer, action });
    }

    pub(crate) fn on_toggle_record(
        &self,
        call: GroupCallRef,
        expected_start: Option<i32>,
        action: GroupCallRecordAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::ToggleGroupCallRecord {
                call,
                expected_start,
                action,
            });
    }

    pub(crate) fn on_open_recordings(&self, call: GroupCallRef) {
        let state = self.telegram.group_call().value();
        if state.recording_stopped != Some(call)
            || state
                .room
                .as_ref()
                .is_none_or(|room| room.call_ref != call || room.record_start_date.is_some())
        {
            return;
        }
        if let Some(chat) = self.self_user_id() {
            if state.room.as_ref().is_some_and(|room| room.joined) {
                self.on_leave();
            }
            self.on_close_sheet();
            self.telegram.dispatch(ClientCommand::OpenChat(Some(chat)));
        }
    }

    pub(crate) fn on_toggle_screen_share(&self, visit: u64, action: GroupCallScreenShareAction) {
        self.telegram
            .dispatch(ClientCommand::ToggleGroupCallScreenShare { visit, action });
    }

    pub(crate) fn on_export_invite(&self, scope: GroupCallInviteScope) {
        self.telegram
            .dispatch(ClientCommand::ExportGroupCallInvite(scope));
    }

    pub(crate) fn on_update_settings(&self, action: GroupCallSettingsAction) {
        self.telegram
            .dispatch(ClientCommand::UpdateGroupCallSettings(action));
    }

    pub(crate) fn on_start_scheduled(&self) {
        self.telegram
            .dispatch(ClientCommand::StartScheduledGroupCall);
    }

    pub(crate) fn on_toggle_reminder(&self, action: ScheduledReminderAction) {
        self.telegram
            .dispatch(ClientCommand::ToggleScheduledGroupCallReminder(action));
    }

    pub(crate) fn on_load_stream_channels(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadGroupCallStreamChannels);
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_watch(&self, call: GroupCallRef) {
        self.telegram.dispatch(ClientCommand::WatchBroadcast(call));
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_broadcast_intent(
        &self,
        generation: u64,
        intent: crangram_client::BroadcastIntent,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetBroadcastIntent { generation, intent });
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_broadcast_quality(
        &self,
        generation: u64,
        quality: crangram_client::BroadcastQuality,
    ) {
        self.telegram
            .dispatch(ClientCommand::SelectBroadcastQuality {
                generation,
                quality,
            });
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_broadcast_source(
        &self,
        generation: u64,
        source: crangram_client::BroadcastSource,
    ) {
        self.telegram
            .dispatch(ClientCommand::SelectBroadcastSource { generation, source });
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_toggle_publisher(&self, generation: u64, peer: ChatId) {
        self.telegram
            .dispatch(ClientCommand::ToggleBroadcastPublisher { generation, peer });
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_part_ended(&self, id: u64) {
        self.telegram
            .dispatch(ClientCommand::BroadcastPartEnded(id));
    }

    #[cfg(feature = "video")]
    pub(crate) fn on_stop_broadcast(&self, generation: u64) {
        self.telegram
            .dispatch(ClientCommand::StopBroadcast(generation));
    }

    pub(crate) fn on_seek_replay(&self, timestamp_ms: Option<i64>) {
        self.telegram
            .dispatch(ClientCommand::SeekGroupCallReplay(timestamp_ms));
    }

    pub(crate) fn on_send_comment(&self, call: GroupCallRef, text: String) {
        self.telegram
            .dispatch(ClientCommand::SendGroupCallComment { call, text });
    }

    pub(crate) fn on_delete_comment(
        &self,
        call: GroupCallRef,
        id: i32,
        moderation: GroupCallCommentModeration,
    ) {
        self.telegram
            .dispatch(ClientCommand::DeleteGroupCallComments {
                call,
                message_ids: vec![id],
                moderation,
            });
    }

    pub(crate) fn on_moderate_comment(&self, review: crangram_client::LiveCommentRemoval) {
        self.telegram
            .dispatch(ClientCommand::ModerateLiveComment(review));
    }

    pub(crate) fn rtmp_value(
        &self,
        target: crangram_client::RtmpTarget,
        field: crangram_client::RtmpField,
    ) -> Option<String> {
        self.telegram.rtmp_value(target, field)
    }

    pub(crate) fn on_load_rtmp_url(
        &self,
        target: crangram_client::RtmpTarget,
        action: RtmpUrlAction,
    ) {
        self.telegram
            .dispatch(ClientCommand::LoadGroupCallRtmpUrl { target, action });
    }

    pub(crate) fn on_set_rtmp_key_visibility(
        &self,
        target: crangram_client::RtmpTarget,
        visibility: RtmpKeyVisibility,
    ) {
        self.telegram
            .dispatch(ClientCommand::SetGroupCallRtmpKeyVisibility { target, visibility });
    }
}
